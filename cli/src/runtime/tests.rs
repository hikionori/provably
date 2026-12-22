use super::*;

const Z3: Components = Components::Verify { antt: false };
const ANTT: Components = Components::Verify { antt: true };

/// Populate a tiny versioned bundle without invoking the external tools.
fn bundle(parent: &Path, pins: &str, extra: &str) -> Result<PathBuf> {
    let stage = parent.join("stage");
    let mut contents = String::new();
    for name in REQUIRED {
        let path = stage.join(name);
        let data = if *name == "compiler-pins" {
            pins
        } else {
            *name
        };
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(&path, data)?;
        contents.push_str(&format!(
            "{:x}  ./{name}\n",
            Sha256::digest(data.as_bytes())
        ));
    }
    contents.push_str(extra);
    fs::write(stage.join(MANIFEST), &contents)?;
    let root = parent.join(format!("{:x}", Sha256::digest(contents.as_bytes())));
    fs::rename(stage, &root)?;
    Ok(root)
}

#[test]
fn a_changed_proof_library_blocks_antt_and_doctor() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = bundle(dir.path(), PINS, "")?;
    for mode in [Z3, ANTT, Components::All, Components::Recheck] {
        verify(&root, mode)?;
    }
    fs::write(
        root.join("tools/antt/lib/reals/src/Rational.antt"),
        "edited",
    )?;
    verify(&root, Z3)?;
    for mode in [ANTT, Components::All, Components::Recheck] {
        assert!(
            verify(&root, mode)
                .unwrap_err()
                .to_string()
                .contains("installed file changed")
        );
    }
    Ok(())
}

#[test]
fn recheck_needs_the_proof_tools_but_no_solver() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = bundle(dir.path(), PINS, "")?;
    fs::remove_file(root.join("tools/z3/bin/z3"))?;
    verify(&root, Components::Recheck)?;
    for mode in [Z3, ANTT, Components::All] {
        assert!(
            verify(&root, mode)
                .unwrap_err()
                .to_string()
                .contains("missing installed file")
        );
    }
    Ok(())
}

#[test]
fn doctor_checks_extras_and_omitted_marker_files() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = bundle(dir.path(), PINS, "")?;
    let extra = root.join("tools/antt/lib/unlisted.antt");
    fs::write(&extra, "extra")?;
    assert!(verify(&root, Components::All).is_err());
    assert!(verify(&root, ANTT).is_err());
    fs::remove_file(extra)?;
    fs::remove_file(root.join("provably/src/lib.rs"))?;
    assert!(verify(&root, Components::All).is_err());
    verify(&root, Z3)?;
    Ok(())
}

#[test]
fn manifest_and_installed_pins_must_match() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = bundle(dir.path(), PINS, "")?;
    fs::write(root.join(MANIFEST), "")?;
    assert!(
        verify(&root, Z3)
            .unwrap_err()
            .to_string()
            .contains("manifest changed")
    );
    let other = bundle(dir.path(), "toolchain=other", "")?;
    assert!(
        verify(&other, Components::All)
            .unwrap_err()
            .to_string()
            .contains("incompatible installed compiler")
    );
    let digest = "0".repeat(64);
    for entry in ["../tool", "/bin/sh", "bin/cargo-provably", "INSTALL.sha256"] {
        let root = bundle(dir.path(), PINS, &format!("{digest}  ./{entry}\n"))?;
        assert!(verify(&root, Components::All).is_err(), "{entry}");
    }
    Ok(())
}

#[test]
#[cfg(unix)]
fn reject_symlinks_even_if_the_target_bytes_match() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = bundle(dir.path(), PINS, "")?;
    let bin = root.join("bin/provably-driver");
    let elsewhere = dir.path().join("driver");
    fs::rename(&bin, &elsewhere)?;
    std::os::unix::fs::symlink(&elsewhere, &bin)?;
    assert!(verify(&root, Z3).is_err());
    Ok(())
}

#[test]
fn only_exact_verified_executable_digests_are_available_for_this_run() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = bundle(dir.path(), PINS, "")?;
    let files = verify(&root, Z3)?;
    for name in ["bin/cargo-provably", "tools/z3/bin/z3"] {
        let digest: [u8; 32] = Sha256::digest(name.as_bytes()).into();
        assert_eq!(files.digest(&root.join(name)), Some(digest));
        assert!(files.digest(&dir.path().join(name)).is_none());
    }
    assert!(
        files
            .digest(&root.join("tools/antt/target/release/antt"))
            .is_none()
    );
    Ok(())
}
