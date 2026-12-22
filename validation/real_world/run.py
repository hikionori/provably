#!/usr/bin/env python3
"""Reproduce the real-project study offline. Requires Linux, Python 3.11+ and GNU timeout."""

import argparse
import csv
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
import tomllib
from collections import Counter, defaultdict
from pathlib import Path

sys.dont_write_bytecode = True
HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
from cohort import CONTRACTS, PROJECTS, REWRITES  # noqa: E402
from prepare import inventory, render, unpack  # noqa: E402

ROOT = Path(os.getenv("PROVABLY_ROOT", HERE.parents[1])).resolve()
CARGO_HOME = Path(os.getenv("CARGO_HOME", Path.home() / ".cargo"))
NIGHTLY = "nightly-2026-08-15"
HOST = "x86_64-unknown-linux-gnu"
BACKENDS = ("z3", "antt")
STATES = ("Proven", "Unsupported", "Blocked", "Unknown", "Disproven", "InternalError")


def require(condition, detail):
    if not condition:
        raise RuntimeError(detail)


def sha(path):
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()


def write_tsv(path, rows):
    with path.open("w", newline="", encoding="utf8") as stream:
        writer = csv.DictWriter(stream, list(rows[0]), delimiter="\t", lineterminator="\n",
                                restval="-")
        writer.writeheader()
        for row in rows:
            writer.writerow({key: "-" if value == "" else value for key, value in row.items()})


def environment():
    env = os.environ.copy()
    for key in ("RUSTC", "RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS", "RUSTC_WRAPPER",
                "RUSTC_WORKSPACE_WRAPPER", "PROVABLY_REPLAY_FUNCTION", "PROVABLY_OUTPUT"):
        env.pop(key, None)
    env.update(
        RUSTUP_TOOLCHAIN=NIGHTLY, CARGO_NET_OFFLINE="true", CARGO_INCREMENTAL="0",
        CARGO_BUILD_JOBS="1", CARGO_TERM_COLOR="never",
    )
    env.setdefault("PROVABLY_DRIVER", str(ROOT / "driver/target/release/provably-driver"))
    env.setdefault("Z3", str(ROOT / "target/tools/z3/bin/z3"))
    env.setdefault("ANTT", str(ROOT / "target/tools/antt"))
    return env


def tools(env, binary):
    antt = Path(env["ANTT"]) / "target/release"
    paths = {
        "cli": binary, "adapter": env["PROVABLY_DRIVER"], "Z3": env["Z3"],
        "antt": antt / "antt", "antt-core": antt / "antt-core",
        "Cargo.lock": ROOT / "Cargo.lock", "marker": ROOT / "src/lib.rs",
        "macros": ROOT / "macros/src/lib.rs",
    }
    rustc = subprocess.check_output(["rustc", "-vV"], text=True, env=env)
    require(f"host: {HOST}" in rustc, rustc)
    cargo = subprocess.check_output(["cargo", "--version"], text=True, env=env)
    limits = [Path("/sys/fs/cgroup") / key for key in ("cpu.max", "memory.max")]
    return {
        "rustc": rustc.splitlines()[0], "cargo": cargo.strip(),
        "cgroup": {p.name: p.read_text().strip() for p in limits if p.is_file()},
        "sha256": {k: sha(p) for k, p in paths.items()},
    }


def invoke(directory, env, args):
    # Separate wait4 calls avoid carrying a previous command's memory peak
    # into the next one. Linux reports the largest process, not a tree sum.
    with tempfile.TemporaryFile() as out, tempfile.TemporaryFile() as err:
        start = time.monotonic_ns()
        with subprocess.Popen(
            ["timeout", "-k", "5s", "180s", *args],
            cwd=directory, env=env, stdout=out, stderr=err,
        ) as process:
            _, status, usage = os.wait4(process.pid, 0)
            process.returncode = os.waitstatus_to_exitcode(status)
        us = (time.monotonic_ns() - start) // 1000
        out.seek(0)
        err.seek(0)
        output = out.read().decode()
        error = err.read().decode()
    metrics = dict(exit=process.returncode, wall_us=us, max_rss_kib=usage.ru_maxrss)
    return metrics, output, error


def lock(directory, env, manifest, marked):
    if marked:
        manifest += '\n[dependencies]\nprovably = { path = ' + json.dumps(str(ROOT)) + ' }\n'
    (directory / "Cargo.toml").write_text(manifest)
    # Seed the consumer resolution with this checkout's exact Cargo versions.
    lockfile = directory / "Cargo.lock"
    shutil.copyfile(ROOT / "Cargo.lock", lockfile)
    metrics, _, err = invoke(directory, env, ["cargo", "metadata", "--format-version=1", "--offline"])
    require(metrics["exit"] == 0, err)
    pinned = tomllib.loads((ROOT / "Cargo.lock").read_text())["package"]
    packages = tomllib.loads(lockfile.read_text())["package"]
    for package in packages:
        if "source" in package:
            require(any(p.get("checksum") == package["checksum"] for p in pinned), package)
    require(any(p["name"] == "provably" for p in packages) == marked, packages)


def native(directory, env):
    # Normal cargo test and the verifier's checksum-based cargo check can
    # invalidate each other's fingerprints. Keep the two build trees apart.
    native_env = private_build(env, directory / "native-target")
    metrics, out, err = invoke(directory, native_env, [
        "cargo", "test", "--lib", "--tests", "--locked", "--offline", "--", "--test-threads=1",
    ])
    names = sorted(re.findall(r"^test (.*?) \.\.\. ok$", out, flags=re.M))
    require(metrics["exit"] == 0 and names, err + out)
    return metrics, names


def capture(name, directory, env, lines):
    """Measure adapter lowering directly under the CLI's Cargo check settings."""
    dest = directory / "capture"
    (dest / name).mkdir(parents=True)
    rustc = subprocess.check_output(["rustup", "which", "rustc"], env=env, text=True).strip()
    key = f'profile.dev.package."{name}"'
    custom = dict(
        env, RUSTC=rustc, RUSTC_WORKSPACE_WRAPPER=env["PROVABLY_DRIVER"],
        LD_LIBRARY_PATH=os.pathsep.join(filter(None, [
            str(Path(rustc).parents[1] / "lib"), env.get("LD_LIBRARY_PATH")
        ])),
        PROVABLY_OUTPUT=str(dest),
    )
    metrics, _, err = invoke(directory, custom, [
        "cargo", "check", "--locked", "--offline", "--lib", "-Zprofile-rustflags",
        "-Zchecksum-freshness", "--config", f"{key}.overflow-checks=true",
        "--config", f'{key}.rustflags=["-Coverflow-checks=yes","-Zmir-opt-level=0"]',
    ])
    require(metrics["exit"] == 0, err)
    data = json.loads((dest / name / "lib.json").read_text())
    require(data["target"] == HOST and data["pointer_width"] == 64, name)
    bodies = {}
    for body in data["bodies"]:
        if "provably:verify()" not in body["docs"]:
            continue
        span = body["span"]
        file = Path(span["file"]).relative_to(directory / "src").as_posix()
        site = lines[file, span["line"]]
        bodies[body["name"]] = (site, body["error"] is None, span)
    require({s for s, _, _ in bodies.values()} == set(lines.values()), f"{name} capture omissions")
    return bodies


def private_build(env, path):
    return dict(env, CARGO_TARGET_DIR=str(path), CARGO_BUILD_BUILD_DIR=str(path))


def evidence(row, backend):
    mode, proof = {"antt": ("strict", "KernelChecked"), "z3": ("fast", "SolverVerified")}[backend]
    require(row["mode"] == mode and row["backend"] == backend and row["cached"] is False, row)
    require(row["status"] in STATES and row["replay"] is None, row)
    require(row["status"] not in {"InternalError", "Disproven"}, row)
    expected = row["status"]
    if expected == "Proven":
        require(row["obligations"] > 0 and not row["specification"]["assumes"], row)
        require(row["counterexample"] is None and row["level"] in ("L2", "L3", "L4"), row)
        expected = proof
    elif expected == "Unknown" and row["counterexample"] is not None:
        expected = "UnconfirmedCandidate"
    require(row["provenance"] == expected, row)


def verify(name, directory, env, phase, backend, raw, command_prefix):
    command = [
        *command_prefix, "check", "--lib", "--locked", "--coverage", "--timings",
        "--no-cache", "--no-replay", "--jobs", "1", "--timeout-ms", "10000",
        "--format", "json", "--backend", backend,
    ]
    if phase == "first":
        command += ["--function", PROJECTS[name].first]
    metrics, out, err = invoke(directory, env, command)
    require(metrics["exit"] in (0, 1, 2) and out, f"{command}\n{err}")
    if raw:
        (raw / f"{name}-{phase}-{backend}.json").write_text(out)
    report = json.loads(out)
    (coverage,) = report["coverage"]
    require(report["schema_version"] == 1 and coverage["target_triple"] == HOST, coverage)
    require(coverage["pointer_width"] == 64, coverage)
    rows = {}
    for row in report["results"]:
        evidence(row, backend)
        key = row["function"].split("::", 3)[-1]
        require(key not in rows, f"Repeated result {key}")
        rows[key] = row
    counts = Counter(r["status"] for r in rows.values())
    require(rows and coverage["proven"] == counts["Proven"], coverage)
    require((metrics["exit"] == 0) == (counts["Proven"] == len(rows)), metrics)
    if phase == "original":
        require(not coverage["checked"] and not coverage["annotated"], coverage)
        require(len(rows) == 1 and "no annotated functions" in next(iter(rows.values()))["message"], rows)
    else:
        require(len(rows) == coverage["checked"], coverage)
    metrics.update(report["timings"])
    metrics.update({key: coverage[key] for key in ("discovered", "annotated", "checked")})
    metrics.update({key: counts[key] for key in STATES})
    return metrics, rows


def diagnostic(row):
    if row["status"] == "Proven":
        return ""
    fn = row["function"].split("::", 3)[-1]
    msg = row["message"].removeprefix(f"unsupported {fn}: ")
    msg = re.sub(r"^unsupported or unverified callee [^:]+::lib::[^:]+::", "callee ", msg)
    msg = re.sub(r"\bClosure\(DefId.*", "Closure", msg)
    msg = re.sub(r"\bAnTT failed at goal(\d+): .*?found no instance.*", r"AnTT goal\1 simp miss", msg)
    return " ".join(msg.split())


def compact(name, sites, bodies, reports):
    grouped = defaultdict(list)
    for fn, (site, _, _) in bodies.items():
        grouped[site].append(fn)
    for (phase, backend), rows in reports.items():
        require(bodies.keys() <= rows.keys(), f"{name} {phase} {backend} lost a marked body")
        if backend == "antt":
            solver = reports[phase, "z3"]
            require(rows.keys() == solver.keys(), f"{name} {phase} backend coverage changed")
            for key, row in rows.items():
                for field in ("assumptions", "specification", "dependencies", "obligations", "exit_invariant_goals"):
                    require(row[field] == solver[key][field], f"{name} {phase} {key} changed {field}")
                if row["status"] == solver[key]["status"] == "Proven":
                    require(row["level"] == solver[key]["level"], f"{name} {phase} {key} assurance drift")
    for site, (short, end) in sites.items():
        file, line = site
        functions = sorted(grouped[site])
        require(all(fn.endswith("::" + short) or fn == short or f"{short}::<" in fn for fn in functions), functions)
        marker = reports["marker", "z3"]
        marker_codes = {marker[f]["code"] for f in functions}
        require(len(marker_codes) == 1, marker_codes)
        declaration = all(marker[f]["span"] == bodies[f][2] for f in functions)
        row = dict(
            project=name, source=f"{file}:{line}-{end}", function=" | ".join(functions),
            lowered=int(all(bodies[f][1] for f in functions)),
            signature=int(all(marker[f]["specification"]["signature"] for f in functions)),
            marker_code=marker_codes.pop(),
            marker_span="signature" if declaration else "other",
            contract_attrs=len(CONTRACTS[name].get(site, [])),
        )
        reasons = []
        for phase in ("marker", "contract", "rewrite"):
            statuses = []
            for backend in BACKENDS:
                if (phase, backend) not in reports:
                    continue
                results = [reports[phase, backend][f] for f in functions]
                require(len({r["status"] for r in results}) == 1, results)
                statuses.append(results[0]["status"])
                for result in results:
                    msg = diagnostic(result)
                    if msg and msg not in reasons:
                        reasons.append(msg)
            row[phase] = "/".join(dict.fromkeys(statuses))
        selected = [reports["contract", "z3"][f] for f in functions]
        row["contract_goals"] = sum(r["obligations"] for r in selected)
        row["contract_level"] = selected[0]["level"] or ""
        if row["contract"] == "Proven" and row["contract_attrs"]:
            require(all(r["specification"]["ensures"] and r["level"] in ("L3", "L4")
                        for r in selected), selected)
        row["diagnostics"] = " | ".join(reasons)
        yield row


def study(name, cache, env, raw, command_prefix):
    project = PROJECTS[name]
    print(f"Checking {name} {project.version}", flush=True)
    with tempfile.TemporaryDirectory(prefix="provably-study-") as tmp:
        directory = Path(tmp).resolve()
        env = private_build(env, directory / "target")
        runs = []
        reports = {}
        start = time.monotonic_ns()
        manifest, metadata = unpack(name, cache, directory)
        sources, sites = inventory(name, directory)
        phases = ["first", "original", "marker", "contract"]
        if name in REWRITES:
            phases.append("rewrite")
        for phase in phases:
            lines, effort = render(name, directory, sources, sites, phase)
            if phase in ("first", "original", "marker"):
                lock(directory, env, manifest, phase != "original")
            record = dict(project=name, phase=phase, **effort)
            if phase == "marker":
                bodies = capture(name, directory, env, lines)
            engines = {"first": ("antt",), "original": ("z3",)}.get(phase, BACKENDS)
            for backend in engines:
                metrics, rows = verify(name, directory, env, phase, backend, raw, command_prefix)
                first_us = ""
                if phase == "first":
                    require(project.first in rows, rows.keys())
                    if metrics["exit"] == 0:
                        first_us = (time.monotonic_ns() - start) // 1000
                elif phase != "original":
                    reports[phase, backend] = rows
                runs.append(dict(**record, task=backend, first_success_us=first_us, tests="", **metrics))
            if phase != "first":
                metrics, names = native(directory, env)
                if phase == "original":
                    original_tests = names
                require(names == original_tests, f"Native test selection changed in {name} {phase}")
                runs.append(dict(**record, task="native", tests=len(names), **metrics))
        cases = list(compact(name, sites, bodies, reports))
        metadata["native_tests"] = len(original_tests)
        metadata["test_names_sha256"] = hashlib.sha256("\n".join(original_tests).encode()).hexdigest()
        metadata["function_lines"] = sum(end - line + 1 for (_, line), (_, end) in sites.items())
        return cases, runs, metadata


def compare(reference, observed, project):
    # Keep distinctions that could change the meaning or coverage of a proof.
    # Resource samples, file-system paths and binary hashes vary by installation.
    def read(directory, file):
        with (directory / file).open(encoding="utf8") as stream:
            for row in csv.DictReader(stream, delimiter="\t"):
                if project and row["project"] != project:
                    continue
                yield {k: v for k, v in row.items() if not k.endswith(("_us", "_kib"))}

    for file in ("cases.tsv", "runs.tsv"):
        expected = list(read(reference, file))
        actual = list(read(observed, file))
        require(expected and actual == expected, f"Changed outcomes. Inspect a diff of {file}.")
    old = json.loads((reference / "environment.json").read_text())
    new = json.loads((observed / "environment.json").read_text())
    for name in ([project] if project else PROJECTS):
        require(old[name] == new[name], f"Source or native test drift in {name}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cache", type=Path, default=CARGO_HOME / "registry/cache",
                        help="Cargo registry cache or directory of .crate archives")
    parser.add_argument("--binary", type=Path,
                        help="Absolute or relative verifier executable. Defaults to the checkout release build.")
    parser.add_argument("--out", type=Path, required=True, help="New results directory")
    parser.add_argument("--raw", action="store_true", help="Keep full CLI JSON alongside tables")
    parser.add_argument("--compare", type=Path, help="Require identical normalized source outcomes")
    parser.add_argument("--project", choices=PROJECTS, help="Run only one library")
    args = parser.parse_args()
    env = environment()
    binary = (args.binary or ROOT / "target/release/cargo-provably").resolve(strict=True)
    command_prefix = [str(binary)]
    metadata = tools(env, binary)
    metadata["dispatch"] = "direct"
    args.out.mkdir(parents=True, exist_ok=False)
    raw = args.out / "raw" if args.raw else None
    if raw:
        raw.mkdir()
    cases, runs = [], []
    for name in ([args.project] if args.project else PROJECTS):
        observed, timings, metadata[name] = study(name, args.cache, env, raw, command_prefix)
        cases.extend(observed)
        runs.extend(timings)
        write_tsv(args.out / "cases.tsv", cases)
        write_tsv(args.out / "runs.tsv", runs)
        (args.out / "environment.json").write_text(json.dumps(metadata, indent=2) + "\n")
    require(metadata["sha256"] == tools(env, binary)["sha256"], "Tools changed during the run")
    print(f"{len(cases)} source functions, {sum(c['lowered'] for c in cases)} lowered")
    for phase in ("marker", "contract", "rewrite"):
        print(phase, dict(Counter(c[phase] for c in cases if c[phase])))
    if args.compare:
        compare(args.compare, args.out, args.project)
        print("Normalized verdicts, coverage and native test selections match.")


if __name__ == "__main__":
    main()
