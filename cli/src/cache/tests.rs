use super::*;
use crate::{
    ir::{Expr, Goal, Op, Sort},
    mir_data::Span,
};
use std::os::unix::fs::{PermissionsExt, symlink};

fn problem() -> Problem {
    let mut p = Problem::default();
    let x = p.fresh("x", Sort::Int);
    let limit = Expr::Int(u64::MAX.into());
    p.preconditions
        .push(x.clone().binary(Op::Le, limit.clone()));
    p.goals.push(Goal {
        kind: "ensures".into(),
        facts: p.preconditions.clone(),
        claim: x.binary(Op::Le, limit),
        span: Span {
            file: "src/lib.rs".into(),
            line: 2,
            column: 1,
            end_line: 2,
            end_column: 7,
        },
    });
    p
}

struct Fixture {
    _dir: tempfile::TempDir,
    base: PathBuf,
    workspace: PathBuf,
    verifier: PathBuf,
    z3: PathBuf,
}

impl Fixture {
    fn new() -> Result<Self> {
        let dir = tempfile::tempdir()?;
        let base = dir.path().join("private");
        let workspace = dir.path().join("project");
        let verifier = dir.path().join("verifier");
        let z3 = dir.path().join("z3");
        fs::create_dir(&workspace)?;
        fs::write(&verifier, b"version one")?;
        fs::write(&z3, b"solver one")?;
        Ok(Self {
            _dir: dir,
            base,
            workspace,
            verifier,
            z3,
        })
    }
    fn open(&self) -> Result<Cache> {
        Cache::open(
            Location::new(self.base.clone(), &self.workspace)?,
            &self.verifier,
            &self.z3,
            &Verified::default(),
        )
    }
}

#[test]
fn every_query_input_and_tool_change_invalidate_reuse() -> Result<()> {
    let f = Fixture::new()?;
    let cache = f.open()?;
    let original = problem();
    assert!(!cache.hit(&original)?);
    cache.store(&original)?;
    assert!(f.open()?.hit(&original)?);
    let mut changed = original.clone();
    changed.preconditions = vec![Expr::Bool(false)];
    assert!(!cache.hit(&changed)?);
    let mut changed = original.clone();
    changed.goals[0].facts.clear();
    assert!(!cache.hit(&changed)?);
    let mut changed = original.clone();
    changed.goals[0].claim = Expr::Bool(false);
    assert!(!cache.hit(&changed)?);
    let mut changed = original.clone();
    changed.goals.push(changed.goals[0].clone());
    assert!(!cache.hit(&changed)?);
    let mut changed = original.clone();
    changed.vars[0].1 = Sort::Bool;
    assert!(cache.hit(&changed).is_err());
    assert!(cache.store(&Problem::default()).is_err());
    fs::write(&f.z3, b"solver two")?;
    assert!(!f.open()?.hit(&original)?);
    fs::write(&f.z3, b"solver one")?;
    fs::write(&f.verifier, b"version two")?;
    assert!(!f.open()?.hit(&original)?);
    Ok(())
}

#[test]
fn corruption_cannot_produce_a_success() -> Result<()> {
    let f = Fixture::new()?;
    let cache = f.open()?;
    let p = problem();
    cache.store(&p)?;
    let (path, key) = cache.entry(&p)?;
    fs::write(&path, &key[..31])?;
    assert!(!cache.hit(&p)?);
    fs::write(&path, [0u8; 32])?;
    assert!(!cache.hit(&p)?);
    fs::write(&path, [key.to_vec(), vec![0]].concat())?;
    assert!(!cache.hit(&p)?);
    cache.store(&p)?;
    assert!(cache.hit(&p)?);
    Ok(())
}

#[test]
fn cache_writes_and_clean_cannot_follow_links() -> Result<()> {
    let f = Fixture::new()?;
    let cache = f.open()?;
    let p = problem();
    let (path, key) = cache.entry(&p)?;
    let src = f.workspace.join("source");
    fs::write(&src, key)?;
    fs::set_permissions(&src, fs::Permissions::from_mode(0o600))?;
    symlink(&src, &path)?;
    assert!(!cache.hit(&p)?);
    assert!(cache.store(&p).is_err());
    cache.location.clean()?;
    assert!(path.is_symlink());
    fs::remove_file(&path)?;
    fs::hard_link(&src, &path)?;
    assert!(!cache.hit(&p)?);
    assert!(cache.store(&p).is_err());
    cache.location.clean()?;
    assert!(path.exists());
    assert_eq!(fs::read(src)?, key);
    Ok(())
}

#[test]
fn private_permissions_required_for_entries_and_parents() -> Result<()> {
    let f = Fixture::new()?;
    let cache = f.open()?;
    let p = problem();
    cache.store(&p)?;
    fs::set_permissions(cache.entry(&p)?.0, fs::Permissions::from_mode(0o644))?;
    assert!(!cache.hit(&p)?);
    fs::set_permissions(&cache.location.namespace, fs::Permissions::from_mode(0o777))?;
    assert!(f.open().is_err());
    assert!(cache.hit(&p).is_err());
    assert!(cache.location.clean().is_err());
    Ok(())
}

#[test]
fn project_cannot_supply_user_cache() -> Result<()> {
    let mut f = Fixture::new()?;
    assert!(Location::new(f.workspace.join("target"), &f.workspace).is_err());
    assert!(Location::new(PathBuf::from("relative"), &f.workspace).is_err());
    assert!(Location::new(f.base.join("../project"), &f.workspace).is_err());
    symlink(&f.workspace, &f.base)?;
    assert!(f.open().is_err());
    f.base.push("subdir");
    assert!(f.open().is_err());
    assert!(!f.workspace.join("subdir").exists());
    Ok(())
}

#[test]
fn cleanup_is_non_recursive_and_scoped_to_one_workspace() -> Result<()> {
    let mut f = Fixture::new()?;
    let first = f.open()?;
    first.store(&problem())?;
    let user_data = first.location.namespace.join("notes.z3");
    fs::write(&user_data, "unrelated")?;
    f.workspace = f.workspace.with_file_name("other");
    fs::create_dir(&f.workspace)?;
    let second = f.open()?;
    assert!(!second.hit(&problem())?);
    second.store(&problem())?;
    first.location.clean()?;
    first.location.clean()?;
    assert!(!first.hit(&problem())?);
    assert_eq!(fs::read_to_string(user_data)?, "unrelated");
    assert!(second.hit(&problem())?);
    Ok(())
}

#[test]
fn parallel_writes_leave_a_complete_entry() -> Result<()> {
    let f = Fixture::new()?;
    let cache = f.open()?;
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| cache.store(&problem()).unwrap());
        }
    });
    assert!(cache.hit(&problem())?);
    assert_eq!(fs::read_dir(cache.location.namespace)?.count(), 1);
    Ok(())
}

#[test]
fn independent_handles_serialize_cleanup_and_replacement() -> Result<()> {
    let f = Fixture::new()?;
    let cache = f.open()?;
    let sync = std::sync::Barrier::new(6);
    std::thread::scope(|scope| {
        for i in 0..6 {
            let handle = f.open().unwrap();
            let sync = &sync;
            scope.spawn(move || {
                sync.wait();
                for _ in 0..24 {
                    if i % 3 == 0 {
                        handle.location.clean().unwrap();
                    }
                    handle.store(&problem()).unwrap();
                }
            });
        }
    });
    assert!(cache.hit(&problem())?);
    assert_eq!(fs::read_dir(&cache.location.namespace)?.count(), 1);
    let path = cache.entry(&problem())?.0;
    fs::hard_link(&path, f.workspace.join("duplicate"))?;
    assert!(!cache.hit(&problem())?);
    assert!(cache.store(&problem()).is_err());
    cache.location.clean()?;
    assert!(path.exists());
    Ok(())
}
