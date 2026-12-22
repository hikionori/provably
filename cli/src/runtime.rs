//! Check the locally installed bundle before using its tools. This detects
//! corruption and mixed installations. It cannot authenticate a hostile local
//! installer, account, executable, environment or dynamic loader.
use crate::{driver, process};
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    env, fs, io,
    path::{Component, Path, PathBuf},
    process::Command,
};

const PINS: &str = include_str!("../../scripts/compiler-pins");
const MANIFEST: &str = "INSTALL.sha256";
const REQUIRED: &[&str] = &[
    "compiler-pins",
    "bin/cargo-provably",
    "bin/provably-driver",
    "tools/z3/bin/z3",
    "tools/antt/target/release/antt",
    "tools/antt/target/release/antt-core",
    "tools/antt/lib/reals/src/Rational.antt",
    "tools/antt/lib/solver/examples/src/Rational.antt",
    "provably/src/lib.rs",
    "provably/macros/src/lib.rs",
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Components {
    All,
    Verify { antt: bool },
    Recheck,
}

impl Components {
    fn includes(self, path: &Path) -> bool {
        self == Self::All
            || path == Path::new("compiler-pins")
            || path == Path::new("bin/cargo-provably")
            || (matches!(self, Self::Verify { .. })
                && (path == Path::new("bin/provably-driver") || path.starts_with("tools/z3")))
            || (self != Self::Verify { antt: false } && path.starts_with("tools/antt"))
    }
}

/// Only computed from matching bytes opened by the verifier in this process.
/// Let the Z3 cache reuse this work for the same absolute executable paths.
#[derive(Debug, Default)]
pub struct Verified(BTreeMap<PathBuf, [u8; 32]>);

impl Verified {
    pub fn digest(&self, path: &Path) -> Option<[u8; 32]> {
        self.0.get(path).copied()
    }
}

/// Walk the actual tree before opening files. Refuse links, special files
/// and unlisted modules that might change proof search or name resolution.
fn inspect(
    root: &Path,
    items: &mut BTreeMap<PathBuf, &str>,
    scope: Components,
) -> Result<Verified> {
    let mut verified = Verified::default();
    let mut pending = vec![root.to_owned()];
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            let rel = path.strip_prefix(root)?;
            let kind = entry.file_type()?;
            if kind.is_dir() {
                if scope.includes(rel) || children_needed(rel, scope) {
                    pending.push(path);
                }
                continue;
            }
            if rel == Path::new(MANIFEST) || !scope.includes(rel) {
                continue;
            }
            ensure!(kind.is_file(), "expected ordinary file {}", path.display());
            let expected = items
                .remove(rel)
                .with_context(|| format!("unlisted installed file {}", path.display()))?;
            let mut digest = Sha256::new();
            io::copy(&mut fs::File::open(&path)?, &mut digest)?;
            let digest = digest.finalize();
            ensure!(
                format!("{digest:x}") == expected,
                "installed file changed: {}",
                path.display()
            );
            if rel == Path::new("bin/cargo-provably") || rel == Path::new("tools/z3/bin/z3") {
                verified.0.insert(path, digest.into());
            }
        }
    }
    if let Some(path) = items.keys().next() {
        anyhow::bail!("missing installed file {}", path.display());
    }
    Ok(verified)
}

fn children_needed(path: &Path, scope: Components) -> bool {
    REQUIRED
        .iter()
        .map(Path::new)
        .any(|p| scope.includes(p) && p.starts_with(path))
}

fn verify(root: &Path, scope: Components) -> Result<Verified> {
    let manifest = root.join(MANIFEST);
    let meta = fs::symlink_metadata(&manifest)?;
    ensure!(
        meta.is_file() && meta.len() < 8 * 1024 * 1024,
        "invalid installed manifest"
    );
    let contents = fs::read_to_string(&manifest)?;
    let hash = format!("{:x}", Sha256::digest(contents.as_bytes()));
    ensure!(
        root.file_name().is_some_and(|name| name == hash.as_str()),
        "installed manifest changed"
    );
    let mut files = BTreeMap::new();
    for line in contents.lines() {
        let (digest, name) = line
            .split_once("  ./")
            .context("invalid installed manifest entry")?;
        let path = Path::new(name);
        ensure!(
            digest.len() == 64
                && digest.bytes().all(|b| b.is_ascii_hexdigit())
                && !name.is_empty()
                && name != MANIFEST
                && path
                    .components()
                    .all(|part| matches!(part, Component::Normal(_))),
            "invalid installed file listing"
        );
        if scope.includes(path) {
            ensure!(
                files.insert(path.to_owned(), digest).is_none(),
                "duplicate installed file {name}"
            );
        }
    }
    for file in REQUIRED
        .iter()
        .map(Path::new)
        .filter(|name| scope.includes(name))
    {
        ensure!(
            files.contains_key(file),
            "manifest omitted {}",
            file.display()
        );
    }
    let verified = inspect(root, &mut files, scope)?;
    ensure!(
        fs::read_to_string(root.join("compiler-pins"))? == PINS,
        "incompatible installed compiler pins"
    );
    Ok(verified)
}

pub fn check(scope: Components) -> Result<Verified> {
    let exe = env::current_exe()?;
    let Some(root) = exe.parent().and_then(Path::parent) else {
        return Ok(Verified::default());
    };
    // A removed manifest inside the installer's versions directory must
    // never cause a fallback to the original development checkout.
    if root.join(MANIFEST).try_exists()?
        || root
            .parent()
            .is_some_and(|p| p.ends_with("provably/versions"))
    {
        return verify(root, scope).with_context(|| {
            format!(
                "invalid Provably installation in {}. Reinstall from a trusted checkout",
                root.display()
            )
        });
    }
    Ok(Verified::default())
}

pub fn doctor() -> Result<Verified> {
    let verified = check(Components::All)?;
    let pin = |key: &str| {
        PINS.lines()
            .filter_map(|l| l.split_once('='))
            .find_map(|(k, v)| (k == key).then_some(v))
            .context("missing compiler pin")
    };
    ensure!(
        pin("toolchain")? == driver::TOOLCHAIN,
        "inconsistent toolchain pins"
    );
    for tool in ["rustc", "cargo"] {
        let out = process::run(
            Command::new("rustup").args(["run", driver::TOOLCHAIN, tool, "-vV"]),
            15_000,
        )?;
        let text = std::str::from_utf8(&out.stdout)?;
        let commit = pin(&format!("{tool}_commit"))?;
        ensure!(
            out.status.success()
                && text
                    .lines()
                    .any(|l| l.strip_prefix("commit-hash: ") == Some(commit)),
            "expected {tool} {commit}. Run bash scripts/bootstrap-driver.sh"
        );
        println!("{tool} {commit}");
    }
    for name in ["PROVABLY_DRIVER", "Z3", "ANTT"] {
        if env::var_os(name).is_some() {
            println!("Explicit {name} override. You are trusting that tool independently.");
        }
    }
    if let Some(root) = driver::bundle() {
        println!("Checked installed files in {}", root.display());
    }
    Ok(verified)
}

#[cfg(test)]
mod tests;
