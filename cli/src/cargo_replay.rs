//! Opt-in replay against the actual Cargo library. A check-mode candidate
//! cannot be confirmed by calling a similarly named function from a different
//! target. Use a fresh, matched codegen capture before linking the harness.
use crate::{
    mir_data::{Body, Crate, Term},
    process,
    project::{self, Options, Target},
};
use anyhow::{Context, Result, ensure};
use std::{collections::BTreeSet, ffi::OsString, fs, path::Path, process::Command};

fn library<'a>(targets: &'a [Target], c: &Crate) -> Result<&'a Target> {
    let source = Path::new(&c.source).canonicalize()?;
    let mut selected = None;
    for target in targets {
        if target.name.replace('-', "_") == c.name && target.src.canonicalize()? == source {
            ensure!(selected.is_none(), "ambiguous Cargo replay target");
            selected = Some(target);
        }
    }
    let t = selected.context("missing Cargo replay target")?;
    ensure!(t.is_rlib(), "Cargo replay requires an rlib target");
    Ok(t)
}

fn callable(name: &str) -> Result<String> {
    let path = syn::parse_str::<syn::Path>(name).context("expected a free function path")?;
    let parts = path
        .segments
        .iter()
        .map(|p| p.ident.to_string())
        .collect::<Vec<_>>();
    ensure!(
        !parts.is_empty()
            && parts.join("::") == name
            && parts
                .iter()
                .all(|part| !matches!(part.as_str(), "self" | "super" | "crate" | "Self")),
        "unsupported Cargo replay path"
    );
    Ok(format!("::provably_subject::{name}"))
}

/// A separate codegen build has a distinct crate hash and metadata path.
/// Before ignoring those two forms of evidence, rule out any transitive
/// dependency on an imported summary. The replay build checks one rlib.
fn closed_calls(c: &Crate, root: &Body) -> Result<()> {
    let mut pending = vec![root];
    let mut visited = BTreeSet::new();
    let local = c
        .bodies
        .iter()
        .map(|b| (b.name.as_str(), b))
        .collect::<std::collections::BTreeMap<_, _>>();
    while let Some(body) = pending.pop() {
        if !visited.insert(body.name.as_str()) {
            continue;
        }
        for block in &body.blocks {
            if let Term::Call(name, ..) = &block.term
                && name != crate::execute::PANIC
            {
                pending.push(
                    local
                        .get(name.as_str())
                        .context("Cargo replay cannot confirm cross-crate calls")?,
                );
            }
        }
    }
    Ok(())
}

pub fn link(
    options: &Options,
    checked: &Crate,
    body: &Body,
    rustc: &mut Command,
    dir: &Path,
    timeout_ms: u64,
) -> Result<String> {
    ensure!(
        checked.host_target && checked.target == "x86_64-unknown-linux-gnu",
        "Cargo replay requires the host target"
    );
    closed_calls(checked, body)?;
    let call = callable(&body.name)?;
    let project = project::discover(options)?;
    let target = library(&project.targets, checked)?;
    let opts = Options {
        workspace: false,
        package: Some(target.package.clone()),
        lib: true,
        bin: None,
        features: target.features.clone(),
        all_features: false,
        no_default_features: true,
        locked: true,
        ..options.clone()
    };
    let dir = dir.canonicalize()?;
    let capture = dir.join("capture");
    fs::create_dir(&capture)?;
    let build = dir.join("build");
    let mut cmd = project::capture_command(
        &opts,
        std::slice::from_ref(target),
        &capture,
        Some(&body.name),
    )?;
    // Cargo can place dependencies in a separately configured build-dir
    // even when --target-dir is set. Keep the entire linked build private.
    cmd.env("CARGO_BUILD_BUILD_DIR", &build)
        .arg("--target-dir")
        .arg(&build)
        .arg("--offline");
    let process_time = crate::timing::start("cargo");
    let output = process::run(&mut cmd, timeout_ms)?;
    drop(process_time);
    ensure!(
        output.status.success(),
        "could not build Cargo replay library: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let artifacts = project::artifacts(&output.stdout)?;
    let mut linked = target.capture(&capture, &artifacts)?;
    // Crate metadata used to match separate check units necessarily
    // differs during linking. All MIR and contract fields still must match.
    linked.linkage.clone_from(&checked.linkage);
    ensure!(
        linked == *checked,
        "Cargo replay build differs from checked program"
    );
    let mut archive = None;
    let mut dirs = BTreeSet::new();
    for a in &artifacts {
        for file in &a.filenames {
            let file = file.canonicalize()?;
            ensure!(
                file.starts_with(&build),
                "Cargo replay artifact outside private build"
            );
            if target.matches(a) && file.extension().is_some_and(|ext| ext == "rlib") {
                ensure!(archive.is_none(), "multiple matching Cargo libraries");
                archive = Some(file.clone());
            }
            dirs.insert(
                file.parent()
                    .context("missing artifact directory")?
                    .to_owned(),
            );
        }
    }
    let mut arg = OsString::from("provably_subject=");
    arg.push(archive.context("Cargo replay requires an rlib")?);
    rustc.arg("--extern").arg(arg);
    for dep in dirs {
        let mut path = OsString::from("dependency=");
        path.push(dep);
        rustc.arg("-L").arg(path);
    }
    Ok(call)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn callable_only_accepts_normal_module_paths() {
        assert_eq!(
            callable("bank::withdraw").unwrap(),
            "::provably_subject::bank::withdraw"
        );
        for name in [
            "",
            "::dependency::f",
            "crate::f",
            "self::f",
            "a::<T>::f",
            "<T>::call",
            "f()",
            "x/**/::f",
        ] {
            assert!(callable(name).is_err(), "{name}");
        }
    }
}
