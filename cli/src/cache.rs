//! A user-private memo of successful Z3 queries, never a proof certificate.
//!
//! The caller must regenerate and validate all obligations, check dependencies,
//! and only call store after the entire Z3 run succeeds, including feasibility.
//! No part of the checkout or its target directory is a trusted cache location.
use crate::{ir::Problem, runtime::Verified};
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    env,
    fs::{self, File, Metadata},
    io::{self, ErrorKind, Read, Write},
    path::{Component, Path, PathBuf},
};

#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, MetadataExt};

const VERSION: &str = "provably-z3-v1";

fn user_base() -> Result<PathBuf> {
    if let Some(root) = env::var_os("XDG_CACHE_HOME").filter(|p| !p.is_empty()) {
        return Ok(root.into());
    }
    let home = env::var_os("HOME")
        .filter(|p| !p.is_empty())
        .context("no user cache directory")?;
    Ok(PathBuf::from(home).join(".cache"))
}

struct Location {
    base: PathBuf,
    namespace: PathBuf,
}

impl Location {
    fn new(base: PathBuf, workspace: &Path) -> Result<Self> {
        ensure!(
            base.is_absolute()
                && base
                    .components()
                    .all(|c| matches!(c, Component::RootDir | Component::Normal(_))),
            "expected an absolute user cache directory without parent traversal"
        );
        let root = workspace.canonicalize()?;
        let parent = base.join(VERSION);
        ensure!(
            !parent.starts_with(&root) && !root.starts_with(&parent),
            "refusing to cache verification results inside a workspace"
        );
        let digest = Sha256::digest(root.as_os_str().as_encoded_bytes());
        Ok(Self {
            base,
            namespace: parent.join(format!("{digest:x}")),
        })
    }

    // Reject symlinks at every level, not just the leaf. Directory integrity
    // is part of the trust model. A program running as this user is trusted.
    #[cfg(unix)]
    fn check(&self, create: bool) -> Result<bool> {
        let user = rustix::process::geteuid().as_raw();
        let root_owner = fs::metadata("/")?.uid();
        let parents = self.namespace.ancestors().collect::<Vec<_>>();
        for path in parents.into_iter().rev() {
            let meta = match fs::symlink_metadata(path) {
                Ok(meta) => meta,
                Err(e) if e.kind() == ErrorKind::NotFound => {
                    if !create {
                        return Ok(false);
                    }
                    if let Err(e) = fs::DirBuilder::new().mode(0o700).create(path)
                        && e.kind() != ErrorKind::AlreadyExists
                    {
                        return Err(e.into());
                    }
                    fs::symlink_metadata(path)?
                }
                Err(e) => return Err(e.into()),
            };
            let mode = meta.mode();
            let safe = if path == self.base {
                meta.uid() == user && mode & 0o022 == 0
            } else if path.starts_with(&self.base) {
                meta.uid() == user && mode & 0o777 == 0o700
            } else {
                // A sticky, system-owned /tmp is a possible ancestor.
                (meta.uid() == user || meta.uid() == root_owner || meta.uid() == 0)
                    && (mode & 0o022 == 0 || mode & 0o1000 != 0)
            };
            ensure!(
                meta.is_dir() && safe,
                "unsafe cache directory {}",
                path.display()
            );
        }
        Ok(true)
    }

    #[cfg(not(unix))]
    fn check(&self, _: bool) -> Result<bool> {
        anyhow::bail!("private cache permissions require Unix")
    }

    /// Serialize the short metadata check and rename (or removal) across
    /// cooperating writers, including separate CLI processes. On Linux a
    /// concurrent replacement can yield nlink=0 for the outgoing inode.
    /// Never relax the single-link check, even for that transient case.
    fn write_lock(&self) -> Result<File> {
        let dir = File::open(&self.namespace)?;
        dir.lock()?;
        Ok(dir)
    }

    fn clean(&self) -> Result<()> {
        if !self.check(false)? {
            return Ok(());
        }
        let _guard = self.write_lock()?;
        for item in fs::read_dir(&self.namespace)? {
            let entry = item?;
            let name = entry.file_name();
            let Some(key) = name.to_str().and_then(|s| s.strip_suffix(".z3")) else {
                continue;
            };
            if key.len() == 64
                && key
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
                && private_file(&fs::symlink_metadata(entry.path())?)
            {
                fs::remove_file(entry.path())?;
            }
        }
        Ok(())
    }
}

#[cfg(unix)]
fn private_file(meta: &Metadata) -> bool {
    meta.is_file()
        && meta.uid() == rustix::process::geteuid().as_raw()
        && meta.nlink() == 1
        && meta.mode() & 0o777 == 0o600
}

#[cfg(not(unix))]
fn private_file(_: &Metadata) -> bool {
    false
}

fn executable(path: &Path, verified: &Verified) -> Result<[u8; 32]> {
    if let Some(digest) = verified.digest(path) {
        return Ok(digest);
    }
    ensure!(
        path.is_absolute() && path.is_file(),
        "expected absolute executable path"
    );
    let mut hash = Sha256::new();
    io::copy(&mut File::open(path)?, &mut hash)?;
    Ok(hash.finalize().into())
}

pub struct Cache {
    location: Location,
    seed: Sha256,
}

impl Cache {
    pub fn new(workspace: &Path, z3: &Path, verified: &Verified) -> Result<Self> {
        let _timer = crate::timing::start("cache_open");
        Self::open(
            Location::new(user_base()?, workspace)?,
            &env::current_exe()?,
            z3,
            verified,
        )
    }

    fn open(location: Location, verifier: &Path, z3: &Path, verified: &Verified) -> Result<Self> {
        location.check(true)?;
        let mut seed = Sha256::new();
        seed.update(VERSION);
        seed.update(location.namespace.as_os_str().as_encoded_bytes());
        seed.update(executable(verifier, verified)?);
        seed.update(executable(z3, verified)?);
        Ok(Self { location, seed })
    }

    fn entry(&self, p: &Problem) -> Result<(PathBuf, [u8; 32])> {
        p.validate()?;
        let mut key = self.seed.clone();
        serde_json::to_writer(&mut key, p)?;
        let digest = key.finalize();
        Ok((
            self.location.namespace.join(format!("{digest:x}.z3")),
            digest.into(),
        ))
    }

    pub fn hit(&self, p: &Problem) -> Result<bool> {
        let _timer = crate::timing::start("cache_lookup");
        let (path, key) = self.entry(p)?;
        if !self.location.check(false)? {
            return Ok(false);
        }
        let metadata = match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
            other => other?,
        };
        if !private_file(&metadata) || metadata.len() != key.len() as u64 {
            return Ok(false);
        }
        let mut stored = Vec::new();
        File::open(path)?.take(33).read_to_end(&mut stored)?;
        Ok(stored == key)
    }

    /// Call only after SAT preconditions and UNSAT for every negated goal.
    pub fn store(&self, p: &Problem) -> Result<()> {
        let _timer = crate::timing::start("cache_write");
        let (path, key) = self.entry(p)?;
        self.location.check(true)?;
        let _guard = self.location.write_lock()?;
        match fs::symlink_metadata(&path) {
            Ok(meta) => ensure!(
                private_file(&meta),
                "refusing to overwrite an insecure cache entry"
            ),
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        let mut temp = tempfile::NamedTempFile::new_in(&self.location.namespace)?;
        temp.write_all(&key)?;
        temp.persist(path)?;
        Ok(())
    }
}

/// Only remove private memo files for this workspace. Never recursively
/// delete a directory specified by the project, environment or user.
pub fn clean(workspace: &Path) -> Result<()> {
    let Ok(base) = user_base() else {
        return Ok(());
    };
    Location::new(base, workspace)?.clean()
}

#[cfg(all(test, unix))]
mod tests;
