#!/usr/bin/env python3
"""Measure one fresh verification and its checked dependencies per run."""

import argparse
import hashlib
import json
import math
from pathlib import Path
import statistics
import subprocess
import time


ROOT = Path(__file__).resolve().parents[1]


def digest(path):
    if not path.is_file():
        raise SystemExit(f"Missing benchmark input {path}")
    return hashlib.sha256(path.read_bytes()).hexdigest()


def inputs(args, parser):
    """Prepare the command and find inputs outside the measured interval."""
    command = [str(args.binary.resolve()), "check"]
    files = {"verifier_sha256": args.binary}
    manifest = args.binary.resolve().parents[1] / "INSTALL.sha256"
    if manifest.is_file():
        files["bundle_sha256"] = manifest

    if args.manifest_path is None:
        if args.workspace or args.package or args.target or args.features:
            parser.error("Cargo options require --manifest-path")
        source = (args.source or ROOT / "samples/valid.rs").resolve()
        command.append(str(source))
        files["source_sha256"] = source
        return command, ROOT, ROOT, files

    manifest = args.manifest_path.resolve()
    if not manifest.is_file():
        parser.error(f"missing Cargo manifest {manifest}")
    cwd = manifest.parent
    lines = (ROOT / "scripts/compiler-pins").read_text().splitlines()
    pins = dict(line.split("=", 1) for line in lines)
    locate = subprocess.run(
        [
            "rustup", "run", pins["toolchain"], "cargo", "locate-project",
            "--workspace", "--message-format", "plain", "--manifest-path", str(manifest),
        ],
        cwd=cwd, text=True, stdout=subprocess.PIPE, check=True,
    )
    workspace = Path(locate.stdout.strip())
    files["manifest_sha256"] = manifest
    files["workspace_sha256"] = workspace
    files["cargo_lock_sha256"] = workspace.with_name("Cargo.lock")
    command.extend(["--manifest-path", str(manifest), "--locked"])
    if args.workspace:
        command.append("--workspace")
    for key in ("package", "features", "target"):
        value = getattr(args, key)
        if value:
            command.extend(["--" + key, value])
    return command, cwd, workspace.parent, files


def matches_function(name, selector):
    """Accept the short form of a unique concrete generic instance, too."""
    stem = name.rsplit("::<", 1)[0] if name.endswith(">") else name
    return any(item == selector or item.endswith("::" + selector) for item in (name, stem))


def checked_program(report, function, backend, root):
    rows = report["results"]
    selected = [row for row in rows if matches_function(row["function"], function)]
    if (
        report.get("schema_version") != 1
        or len(selected) != 1
        or any(
            row["status"] != "Proven" or row["backend"] != backend
            or row["cached"] or row["obligations"] < 1 for row in rows
        )
    ):
        raise SystemExit(f"Expected a fresh proof of {function} and every dependency, got {rows!r}")
    functions = {}
    for row in rows:
        name = row["function"]
        if name in functions:
            raise SystemExit(f"Duplicate benchmark function {name}")
        functions[name] = {
            "obligations": row["obligations"],
            "dependencies": row["dependencies"],
            "source_sha256": digest(root / row["span"]["file"]),
        }
    for name, item in functions.items():
        if not set(item["dependencies"]).issubset(functions):
            raise SystemExit(f"Unreported benchmark dependency of {name}")
    targets = [
        {key: target[key] for key in ("target", "target_triple", "features", "pointer_width")}
        for target in report["coverage"]
    ]
    if not targets:
        raise SystemExit("No compiler target in benchmark report")
    return {"selected": selected[0]["function"], "functions": functions, "targets": targets}


def measure(command, args, cwd, root):
    start = time.perf_counter_ns()
    completed = subprocess.run(
        command, text=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE, cwd=cwd
    )
    wall_us = (time.perf_counter_ns() - start) / 1_000
    if completed.returncode != 0:
        raise SystemExit(f"Verification failed\n{completed.stdout}\n{completed.stderr}")
    report = json.loads(completed.stdout)
    program = checked_program(report, args.function, args.backend, root)
    return program, {
        "wall_us": wall_us,
        "frontend_us": report["timings"]["frontend_us"],
        "verification_us": report["timings"]["verification_us"],
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/cargo-provably")
    source = parser.add_mutually_exclusive_group()
    source.add_argument("--source", type=Path)
    source.add_argument("--manifest-path", type=Path, help="benchmark a locked Cargo project")
    packages = parser.add_mutually_exclusive_group()
    packages.add_argument("--workspace", action="store_true")
    packages.add_argument("--package")
    parser.add_argument("--target")
    parser.add_argument("--features")
    parser.add_argument("--function", default="withdraw")
    parser.add_argument("--backend", choices=["antt", "z3"], default="z3")
    parser.add_argument("--runs", type=int, default=10)
    args = parser.parse_args()
    if args.runs < 1:
        parser.error("--runs must be positive")
    if not args.binary.is_file():
        parser.error("build first with cargo build --locked --release -p cargo-provably")
    command, cwd, root, files = inputs(args, parser)
    command.extend([
        "--function", args.function, "--backend", args.backend, "--format", "json",
        "--timings", "--no-cache",
    ])
    hashes = {name: digest(path) for name, path in files.items()}
    program, warmup = measure(command, args, cwd, root)
    runs = []
    for _ in range(args.runs):
        current, sample = measure(command, args, cwd, root)
        if current != program:
            raise SystemExit("Verified source, dependency graph or targets changed during benchmark")
        runs.append(sample)
    if any(digest(path) != hashes[key] for key, path in files.items()):
        raise SystemExit("Benchmark inputs changed during measurement")
    summary = {}
    for key in runs[0]:
        values = sorted(run[key] for run in runs)
        summary[key] = {
            "median": statistics.median(values),
            "p95": values[math.ceil(0.95 * len(values)) - 1],
        }
    print(json.dumps({
        "function": args.function,
        "backend": args.backend,
        **hashes,
        **program,
        "runs": args.runs,
        "warmup": warmup,
        "summary": summary,
        "samples": runs,
    }, indent=2))


if __name__ == "__main__":
    main()
