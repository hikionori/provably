#!/usr/bin/env python3
"""Measure an installed or already-built verifier over a single function."""

import argparse
import hashlib
import json
import math
from pathlib import Path
import statistics
import subprocess
import time


ROOT = Path(__file__).resolve().parents[1]


def measure(command, function, backend):
    start = time.perf_counter_ns()
    completed = subprocess.run(
        command, text=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE, cwd=ROOT
    )
    wall_us = (time.perf_counter_ns() - start) / 1_000
    if completed.returncode != 0:
        raise SystemExit(f"Verification failed\n{completed.stdout}\n{completed.stderr}")
    report = json.loads(completed.stdout)
    rows = report["results"]
    if (
        report.get("schema_version") != 1
        or len(rows) != 1
        or rows[0]["function"].split("::")[-1] != function.split("::")[-1]
        or rows[0]["status"] != "Proven"
        or rows[0]["backend"] != backend
        or rows[0]["cached"]
        or rows[0]["obligations"] < 1
    ):
        raise SystemExit(f"Expected one verified function, got {rows!r}")
    return {
        "wall_us": wall_us,
        "frontend_us": report["timings"]["frontend_us"],
        "verification_us": report["timings"]["verification_us"],
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/cargo-provably")
    parser.add_argument("--source", type=Path, default=ROOT / "samples/valid.rs")
    parser.add_argument("--function", default="withdraw")
    parser.add_argument("--backend", choices=["antt", "z3"], default="z3")
    parser.add_argument("--runs", type=int, default=10)
    args = parser.parse_args()
    if args.runs < 1:
        parser.error("--runs must be positive")
    if not args.binary.is_file():
        parser.error("build first with cargo build --locked --release -p cargo-provably")
    command = [
        str(args.binary.resolve()), "check", str(args.source.resolve()),
        "--function", args.function, "--backend", args.backend, "--format", "json",
        "--timings", "--no-cache",
    ]
    warmup = measure(command, args.function, args.backend)
    runs = [measure(command, args.function, args.backend) for _ in range(args.runs)]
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
        "verifier_sha256": hashlib.sha256(args.binary.read_bytes()).hexdigest(),
        "source_sha256": hashlib.sha256(args.source.read_bytes()).hexdigest(),
        "runs": args.runs,
        "warmup": warmup,
        "summary": summary,
        "samples": runs,
    }, indent=2))


if __name__ == "__main__":
    main()
