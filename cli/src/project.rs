//! Cargo target selection and capture of compiler-checked programs.
//!
//! Let the pinned Cargo resolve the workspace, feature graph and active targets.
//! Invoking rustc separately for each source file would silently change module
//! resolution and cfg. Even one Cargo invocation per package can change features
//! when two members share dependencies.
use crate::{driver, mir_data::Crate};
use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Clone, Debug, Default)]
pub struct Options {
    pub manifest_path: Option<PathBuf>,
    pub package: Option<String>,
    pub workspace: bool,
    pub features: Vec<String>,
    pub all_features: bool,
    pub no_default_features: bool,
    pub lib: bool,
    pub bin: Option<String>,
    pub target: Option<String>,
    pub locked: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct Config {
    #[serde(alias = "timeout_ms")]
    pub timeout_ms: Option<u64>,
    #[serde(alias = "max_steps")]
    pub max_steps: Option<usize>,
    pub jobs: Option<usize>,
}

impl Config {
    fn read(metadata: &Value) -> Result<Self> {
        let Some(value) = metadata.get("provably") else {
            return Ok(Self::default());
        };
        let cfg = serde_json::from_value::<Self>(value.clone())
            .context("invalid metadata.provably settings")?;
        ensure!(
            cfg.timeout_ms != Some(0) && cfg.max_steps != Some(0) && cfg.jobs != Some(0),
            "metadata.provably limits must be positive"
        );
        Ok(cfg)
    }

    fn with_package(self, package: Self) -> Self {
        Self {
            timeout_ms: package.timeout_ms.or(self.timeout_ms),
            max_steps: package.max_steps.or(self.max_steps),
            jobs: package.jobs.or(self.jobs),
        }
    }
}

#[derive(Debug)]
pub struct Project {
    pub root: PathBuf,
    pub config: Config,
    pub targets: Vec<Target>,
}

#[derive(Debug)]
pub struct Target {
    pub package: String,
    pub name: String,
    pub kind: String,
    pub src: PathBuf,
    pub manifest: PathBuf,
    pub features: Vec<String>,
    package_id: String,
    kinds: Vec<String>,
    requested_target: Option<String>,
}

#[derive(Deserialize)]
struct Metadata {
    workspace_root: PathBuf,
    packages: Vec<Package>,
    metadata: Value,
}

#[derive(Deserialize)]
struct Package {
    id: String,
    name: String,
    manifest_path: PathBuf,
    metadata: Value,
}

#[derive(Deserialize)]
struct Graph {
    version: u32,
    roots: Vec<usize>,
    units: Vec<Unit>,
}

#[derive(Deserialize)]
struct Unit {
    pkg_id: String,
    mode: String,
    target: CargoTarget,
    features: Vec<String>,
}

#[derive(Deserialize)]
struct CargoTarget {
    name: String,
    src_path: PathBuf,
    kind: Vec<String>,
}

fn cargo(options: &Options, subcommand: &str) -> Command {
    let mut cmd = Command::new("rustup");
    cmd.args(["run", driver::TOOLCHAIN, "cargo", subcommand])
        .env_remove("CARGO_PRIMARY_PACKAGE")
        .env_remove("CARGO_BIN_NAME");
    if let Some(path) = &options.manifest_path {
        cmd.arg("--manifest-path").arg(path);
    }
    if options.locked {
        cmd.arg("--locked");
    }
    cmd
}

fn run(cmd: &mut Command) -> Result<Vec<u8>> {
    let _timer = crate::timing::start(if cmd.get_args().nth(2).is_some_and(|s| s == "rustc") {
        "rustc"
    } else {
        "cargo"
    });
    let out = crate::process::run(cmd, 900_000).context("cannot run pinned Cargo via rustup")?;
    ensure!(
        out.status.success(),
        "Cargo failed ({})\n{}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    Ok(out.stdout)
}

fn metadata(options: &Options) -> Result<Metadata> {
    let mut cmd = cargo(options, "metadata");
    cmd.args(["--format-version", "1", "--no-deps"]);
    serde_json::from_slice(&run(&mut cmd)?).context("invalid cargo metadata response")
}

pub fn workspace_root(options: &Options) -> Result<PathBuf> {
    Ok(metadata(options)?.workspace_root)
}

fn selected_command(options: &Options, action: &str) -> Command {
    let mut cmd = cargo(options, action);
    if options.workspace {
        cmd.arg("--workspace");
    }
    if let Some(name) = &options.package {
        cmd.arg("--package").arg(name);
    }
    if options.lib {
        cmd.arg("--lib");
    }
    if let Some(name) = &options.bin {
        cmd.arg("--bin").arg(name);
    }
    if let Some(target) = &options.target {
        cmd.arg("--target").arg(target);
    }
    for features in &options.features {
        cmd.arg("--features").arg(features);
    }
    if options.all_features {
        cmd.arg("--all-features");
    }
    if options.no_default_features {
        cmd.arg("--no-default-features");
    }
    cmd
}

pub fn discover(options: &Options) -> Result<Project> {
    ensure!(
        !options.workspace || options.package.is_none(),
        "choose either --workspace or --package"
    );
    ensure!(
        !options.lib || options.bin.is_none(),
        "choose either --lib or --bin"
    );
    if let Some(target) = &options.target {
        let targets = run(Command::new("rustup").args([
            "run",
            driver::TOOLCHAIN,
            "rustc",
            "--print",
            "target-list",
        ]))?;
        ensure!(
            std::str::from_utf8(&targets)?
                .lines()
                .any(|name| name == target),
            "unsupported --target {target:?}. Select a built-in target of the pinned compiler"
        );
    }
    let meta = metadata(options)?;
    if let Some(name) = &options.package {
        ensure!(
            meta.packages.iter().any(|p| p.name == *name),
            "no workspace package named {name:?}"
        );
    }
    let graph: Graph = serde_json::from_slice(&run(
        selected_command(options, "check").args(["-Zunstable-options", "--unit-graph"])
    )?)
    .context("invalid Cargo unit graph")?;
    ensure!(graph.version == 1, "unsupported Cargo unit graph version");
    ensure!(
        !graph.roots.is_empty(),
        "no active Cargo verification targets"
    );
    let mut targets = Vec::new();
    let mut seen = BTreeSet::new();
    let mut packages = BTreeSet::new();
    for index in graph.roots {
        let unit = graph.units.get(index).context("invalid Cargo root index")?;
        let package = meta
            .packages
            .iter()
            .find(|p| p.id == unit.pkg_id)
            .context("Cargo selected a package outside the workspace")?;
        let t = &unit.target;
        let kind = if t.kind == ["bin"] {
            "bin"
        } else if !t.kind.is_empty()
            && t.kind.iter().all(|k| {
                matches!(
                    k.as_str(),
                    "lib" | "dylib" | "cdylib" | "staticlib" | "rlib" | "proc-macro"
                )
            })
        {
            "lib"
        } else {
            bail!("unsupported Cargo target {:?} for {}", t.kind, t.name);
        };
        ensure!(
            unit.mode == "check",
            "unexpected Cargo build mode {} for {}",
            unit.mode,
            t.name
        );
        ensure!(
            options.package.as_ref().is_none_or(|p| p == &package.name)
                && (!options.lib || kind == "lib")
                && options
                    .bin
                    .as_ref()
                    .is_none_or(|b| kind == "bin" && b == &t.name),
            "Cargo selection does not match the requested package or target"
        );
        ensure!(
            seen.insert((&package.name, kind, &t.name)),
            "ambiguous Cargo target {} {kind} {}",
            package.name,
            t.name
        );
        packages.insert(&package.id);
        targets.push(Target {
            package: package.name.clone(),
            name: t.name.clone(),
            kind: kind.to_owned(),
            src: t.src_path.clone(),
            manifest: package.manifest_path.clone(),
            features: unit.features.clone(),
            package_id: package.id.clone(),
            kinds: t.kind.clone(),
            requested_target: options.target.clone(),
        });
    }
    targets.sort_by(|a, b| (&a.package, &a.kind, &a.name).cmp(&(&b.package, &b.kind, &b.name)));
    let mut config = Config::read(&meta.metadata)?;
    if packages.len() == 1 {
        let selected = meta
            .packages
            .iter()
            .find(|p| packages.contains(&p.id))
            .context("missing selected Cargo package")?;
        config = config.with_package(Config::read(&selected.metadata)?);
    }
    Ok(Project {
        root: meta.workspace_root,
        config,
        targets,
    })
}

#[derive(Deserialize)]
pub(crate) struct Artifact {
    pub(crate) filenames: Vec<PathBuf>,
    package_id: String,
    manifest_path: PathBuf,
    target: CargoTarget,
    features: Vec<String>,
    fresh: bool,
}

pub(crate) fn artifacts(output: &[u8]) -> Result<Vec<Artifact>> {
    let mut built = Vec::new();
    let mut finished = false;
    for line in output.split(|b| *b == b'\n').filter(|l| !l.is_empty()) {
        let message: Value =
            serde_json::from_slice(line).context("invalid Cargo build response")?;
        match message["reason"].as_str() {
            Some("compiler-artifact") => built.push(serde_json::from_value(message)?),
            Some("build-finished") => finished = message["success"] == true,
            _ => {}
        }
    }
    ensure!(finished, "Cargo did not confirm a successful build");
    Ok(built)
}

impl Target {
    pub(crate) fn is_rlib(&self) -> bool {
        self.kinds == ["lib"] || self.kinds == ["rlib"]
    }

    pub(crate) fn matches(&self, a: &Artifact) -> bool {
        !a.fresh
            && a.package_id == self.package_id
            && a.manifest_path == self.manifest
            && a.target.name == self.name
            && a.target.kind == self.kinds
            && a.target.src_path == self.src
            && a.features == self.features
    }

    pub(crate) fn capture(&self, output: &Path, built: &[Artifact]) -> Result<Crate> {
        ensure!(
            built.iter().any(|a| self.matches(a)),
            "Cargo did not compile the selected target with its planned features"
        );
        let file = if self.kind == "bin" {
            format!("bin-{}.json", self.name)
        } else {
            "lib.json".to_owned()
        };
        let path = output.join(&self.package).join(file);
        let mut krate = driver::read(&path).context(
            "missing or invalid compiler capture, rebuild with scripts/bootstrap-driver.sh",
        )?;
        ensure!(
            krate.name == self.name.replace('-', "_"),
            "unexpected crate name {}",
            krate.name
        );
        ensure!(
            Path::new(&krate.source).canonicalize()? == self.src.canonicalize()?,
            "compiler capture root differs from Cargo source {}",
            self.src.display()
        );
        if let Some(requested) = &self.requested_target {
            ensure!(
                requested == &krate.target,
                "compiler target {} differs from requested --target {requested}",
                krate.target
            );
        }
        ensure!(
            krate.linkage.rmeta.is_none(),
            "unexpected Cargo artifact in compiler capture"
        );
        if self.is_rlib() {
            for path in built
                .iter()
                .filter(|a| self.matches(a))
                .flat_map(|a| &a.filenames)
                .filter(|p| p.extension().is_some_and(|ext| ext == "rmeta"))
            {
                ensure!(
                    krate.linkage.rmeta.is_none(),
                    "ambiguous Cargo metadata artifact"
                );
                krate.linkage.rmeta = Some(path.canonicalize()?);
            }
        }
        Ok(krate)
    }
}

pub(crate) fn capture_command(
    options: &Options,
    targets: &[Target],
    output: &Path,
    replay: Option<&str>,
) -> Result<Command> {
    let mut cmd = selected_command(options, if replay.is_some() { "build" } else { "check" });
    cmd.args([
        "--message-format=json-render-diagnostics",
        "-Zprofile-rustflags",
        "-Zchecksum-freshness",
    ]);
    driver::configure(&mut cmd, output)?;
    if let Some(name) = replay {
        cmd.env("PROVABLY_REPLAY_FUNCTION", name);
    }
    // The wrapper records PROVABLY_OUTPUT as a rustc environment dependency.
    // Each temporary output path forces fresh captures, without changing cfg
    // or accumulating a new Cargo artifact name for every verification run.
    let flags = serde_json::json!(["-Coverflow-checks=yes", "-Zmir-opt-level=0"]);
    for pkg in targets.iter().map(|t| &t.package).collect::<BTreeSet<_>>() {
        fs::create_dir(output.join(pkg))?;
        let key = format!("profile.dev.package.{}", serde_json::to_string(pkg)?);
        cmd.arg("--config")
            .arg(format!("{key}.overflow-checks=true"))
            .arg("--config")
            .arg(format!("{key}.rustflags={flags}"));
    }
    Ok(cmd)
}

/// Captures appear in exactly the order of `project.targets`. No program is
/// returned if even one requested target lacks matching compilation evidence.
pub fn compile(options: &Options, project: &Project) -> Result<Vec<Crate>> {
    let temp = tempfile::tempdir()?;
    let output = temp.path().canonicalize()?;
    let mut cmd = capture_command(options, &project.targets, &output, None)?;
    let built = artifacts(&run(&mut cmd)?)?;
    project
        .targets
        .iter()
        .map(|target| {
            target.capture(&output, &built).with_context(|| {
                format!(
                    "{} {} {} in {}",
                    target.package,
                    target.kind,
                    target.name,
                    project.root.display()
                )
            })
        })
        .collect()
}

pub mod linkage;

#[cfg(test)]
mod tests;
