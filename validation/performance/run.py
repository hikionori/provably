#!/usr/bin/env python3
"""Measure the prebuilt checkout CLI on a fixed three-mode workload matrix."""

import argparse
import csv
import hashlib
import io
import json
import math
import os
from pathlib import Path
import platform
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from collections import defaultdict

sys.path.insert(0, str(Path(__file__).resolve().parent))
from cases import CASES, LEDGER, LEDGER_CASE, ROOT, require, schedule, validate

BINARY = ROOT / "target/release/cargo-provably"
ANTT = ROOT / "target/tools/antt"
TOOLS = {
    "cli": BINARY,
    "driver": ROOT / "driver/target/release/provably-driver",
    "z3": ROOT / "target/tools/z3/bin/z3",
    "antt": ANTT / "target/release/antt",
    "antt-core": ANTT / "target/release/antt-core",
}
LEDGER_FILES = ("Cargo.toml", "Cargo.lock", "account/Cargo.toml", "payments/Cargo.toml",
                "account/src/lib.rs", "payments/src/lib.rs")
# Consecutive probes share one initially empty cache. Only the disposable
# workspace changes. Keep all probes and priming calls out of the estimates.
PROBES = (
    ("compile", "fast", "off"),
    ("seed", "fast", "empty"),
    ("hit", "fast", "repeat"),
    ("bypass", "fast", "off"),
    ("strict_on_fast", "strict", "repeat"),
    ("hybrid_on_fast", "hybrid", "repeat"),
    ("body", "fast", "repeat"),
    ("contract", "fast", "repeat"),
    ("restored", "fast", "repeat"),
)
GROUP = ("case", "jobs", "mode", "cache")
COVERAGE = ("functions", "goals", "kernel", "solver", "models", "confirmed", "candidates",
            "blocked", "unsupported", "hits", "screen_sat", "screen_unsat", "screen_unknown")


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def fingerprints():
    paths = {ROOT / c.source for c in CASES if c.source and c.name != "mixed"}
    paths.update(LEDGER / f for f in LEDGER_FILES)
    paths.update(ROOT / f for f in (
        "scripts/compiler-pins", "scripts/bootstrap.sh", "Cargo.toml", "Cargo.lock",
        "src/lib.rs", "macros/Cargo.toml", "macros/src/lib.rs", "driver/Cargo.lock",
        "validation/performance/cases.py", "validation/performance/run.py",
    ))
    paths.update(TOOLS.values())
    hashes = {str(p.relative_to(ROOT)): digest(p) for p in sorted(paths)}
    lib = ANTT / "lib"
    library = {str(p.relative_to(lib)): digest(p) for p in sorted(lib.rglob("*")) if p.is_file()}
    require(library, f"missing AnTT library at {lib}")
    hashes["target/tools/antt/lib"] = hashlib.sha256(json.dumps(library).encode()).hexdigest()
    return hashes


def compiler_pins():
    return dict(line.split("=", 1) for line in (ROOT / "scripts/compiler-pins").read_text().splitlines())


def prepare(work):
    # Rewrite the example's relative marker dependency in the temporary copy.
    ledger = work / "ledger"
    for file in LEDGER_FILES:
        dest = ledger / file
        dest.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(LEDGER / file, dest)
    manifest = ledger / "Cargo.toml"
    contents = manifest.read_text()
    require(contents.count('"../.."') == 1, manifest)
    manifest.write_text(contents.replace('"../.."', json.dumps(str(ROOT))))
    (work / "mixed.rs").write_bytes(b"\n".join(
        (ROOT / "samples" / f).read_bytes() for f in ("valid.rs", "invalid.rs")
    ))
    env = os.environ.copy()
    for key in (
        "RUSTC", "RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS", "CARGO_BUILD_TARGET", "CARGO_BUILD_RUSTC",
        "RUSTC_WRAPPER", "RUSTC_WORKSPACE_WRAPPER", "PROVABLY_OUTPUT", "PROVABLY_REPLAY_FUNCTION",
    ):
        env.pop(key, None)
    env.update(
        RUSTUP_TOOLCHAIN=compiler_pins()["toolchain"], CARGO_NET_OFFLINE="true", CARGO_INCREMENTAL="0",
        CARGO_BUILD_JOBS="1", CARGO_TERM_COLOR="never", CARGO_TARGET_DIR=str(work / "target"),
        CARGO_BUILD_BUILD_DIR=str(work / "target"),
        ANTT=str(ANTT), Z3=str(TOOLS["z3"]), PROVABLY_DRIVER=str(TOOLS["driver"]),
        TMPDIR=str(work), XDG_CACHE_HOME=str(work / "setup"),
    )
    return env


def environment(env, runs):
    def version(*command):
        return subprocess.check_output(command, env=env, text=True).strip()

    help_text = version(BINARY, "check", "--help")
    require("--mode " in help_text, "release CLI lacks --mode, rebuild before measuring")
    pins = compiler_pins()
    compiler = {}
    for tool in ("rustc", "cargo"):
        compiler[tool] = version("rustup", "run", pins["toolchain"], tool, "-vV")
        require(f"commit-hash: {pins[tool + '_commit']}" in compiler[tool].splitlines(), compiler[tool])
    cgroup = Path("/sys/fs/cgroup")
    cpu = next(line for line in Path("/proc/cpuinfo").read_text().splitlines() if "model name" in line)
    return {
        "runs": runs,
        "python": platform.python_version(), "platform": platform.platform(),
        "cpu": cpu.partition(":")[2].strip(), "affinity_cpus": len(os.sched_getaffinity(0)),
        "cgroup": {k: (cgroup / k).read_text().strip() for k in ("cpu.max", "memory.max")
                   if (cgroup / k).is_file()},
        "toolchain": pins["toolchain"], **compiler,
        "z3": version(TOOLS["z3"], "--version"),
        "sha256": fingerprints(),
    }


def invoke(command, cwd, env):
    # wait4 provides an independent Linux high-water mark for each command.
    # Use files to keep pipe capacity and Python JSON parsing out of the timing.
    with tempfile.TemporaryFile() as stdout, tempfile.TemporaryFile() as stderr:
        start = time.monotonic_ns()
        with subprocess.Popen(command, cwd=cwd, env=env, stdout=stdout, stderr=stderr) as child:
            _, status, usage = os.wait4(child.pid, 0)
            elapsed = time.monotonic_ns() - start
            child.returncode = os.waitstatus_to_exitcode(status)
        stdout.seek(0)
        stderr.seek(0)
        return dict(
            exit=child.returncode,
            wall_us=elapsed // 1000,
            cpu_us=round((usage.ru_utime + usage.ru_stime) * 1_000_000),
            rss_kib=usage.ru_maxrss,
        ), stdout.read(), stderr.read()


def metrics(report):
    rows = report["results"]
    evidence = [r["provenance"] for r in rows]
    screens = [r["screening"] for r in rows if r.get("screening")]
    return dict(
        functions=len(rows), goals=sum(r["obligations"] for r in rows),
        kernel=evidence.count("KernelChecked"), solver=evidence.count("SolverVerified"),
        models=sum(r["counterexample"] is not None for r in rows),
        confirmed=evidence.count("ConcreteCounterexample"),
        candidates=evidence.count("UnconfirmedCandidate"),
        blocked=evidence.count("Blocked"), unsupported=evidence.count("Unsupported"),
        hits=sum(r["cached"] for r in rows),
        **{f"screen_{k}": sum(s[k] for s in screens) for k in ("sat", "unsat", "unknown")},
        us_frontend=report["timings"]["frontend_us"], us_verification=report["timings"]["verification_us"],
        **{f"us_{k}": v for k, v in report["timings_us"].items()},
        **{f"n_{k}": v for k, v in report["counts"].items()},
    )


def plan(runs):
    for name, mode, cache in PROBES:
        yield name, LEDGER_CASE, mode, cache
    for index in range(runs + 1):
        for case, mode, cache in schedule(index):
            yield str(index), case, mode, cache


def run(work, env, runs, out, save):
    payment = work / "ledger/payments/src/lib.rs"
    source = payment.read_text()
    body = source.replace("balance - amount", "balance")
    contract = source.replace("result <= balance", "result < balance")
    require(len({source, body, contract}) == 3, "ledger mutation no longer applies")
    signatures = {}
    samples = []
    for index, (stage, case, mode, cache) in enumerate(plan(runs)):
        if stage in ("body", "contract", "restored"):
            payment.write_text({"body": body, "contract": contract, "restored": source}[stage])
        if stage.isdigit() and samples[-1]["stage"] != stage:
            print("Warm-up" if stage == "0" else f"Round {stage}/{runs}", flush=True)
        # The second invocation of each Cargo pair uses exactly the first's
        # cache directory. Every other measured pair starts empty.
        namespace = work / "probes"
        if stage.isdigit():
            namespace = work / ("disabled" if cache == "off" else f"cache-{stage}-{mode}")
        if cache == "empty":
            require(not list(namespace.rglob("*.z3")), f"unexpected preexisting entries in {namespace}")
        cmd = [BINARY, *case.arguments(work, mode, cache)]
        usage, stdout, stderr = invoke(cmd, work, dict(env, XDG_CACHE_HOME=str(namespace)))
        context = dict(stage=stage, case=case.name, jobs=case.jobs, mode=mode, cache=cache)
        if save:
            (out / "reports" / f"{index:04}.json").write_bytes(stdout)
        try:
            require(not stderr, stderr.decode(errors="replace"))
            report = json.loads(stdout)
            edit = stage if stage in ("body", "contract") else ""
            signature = validate(case, mode, cache, usage["exit"], report, edit)
            if not edit:
                require(signature == signatures.setdefault(case.name, signature), "contract drift")
            samples.append(context | usage | metrics(report))
        except Exception as exc:
            (out / "failed.stdout").write_bytes(stdout)
            (out / "failed.stderr").write_bytes(stderr)
            raise RuntimeError(f"Invalid benchmark sample {context}, see {out}: {exc}") from exc
    return samples


def tsv(rows):
    stream = io.StringIO()
    keys = list(rows[0])
    require(all(r.keys() == rows[0].keys() for r in rows), "inconsistent measurement fields")
    writer = csv.DictWriter(stream, fieldnames=keys, delimiter="\t", lineterminator="\n")
    writer.writeheader()
    writer.writerows(rows)
    return stream.getvalue()


def percentiles(values):
    ordered = sorted(values)
    return statistics.median(ordered), ordered[math.ceil(len(ordered) * 0.95) - 1]


def summarize(samples, runs):
    groups = defaultdict(list)
    require(runs > 0, "no measured rounds")
    for row, (stage, case, mode, cache) in zip(samples, plan(runs), strict=True):
        key = tuple(row[k] for k in GROUP)
        require(row["stage"] == stage and key == (case.name, case.jobs, mode, cache), row)
        if stage.isdigit() and int(stage) > 0:
            groups[key].append(row)
    summary, phases = [], []
    for key, group in sorted(groups.items()):
        require(len(group) == runs, key)
        info = dict(zip(GROUP, key), runs=runs)
        stats, times = info.copy(), info.copy()
        for metric in ("wall_us", "cpu_us", "rss_kib"):
            values = [row[metric] for row in group]
            stats[metric + "_median"], stats[metric + "_p95"] = percentiles(values)
            if metric == "rss_kib":
                stats["rss_kib_max"] = max(values)
        for metric in COVERAGE:
            values = {row[metric] for row in group}
            require(len(values) == 1, f"coverage varied in {key}: {metric}")
            stats[metric] = values.pop()
        for metric in sorted(group[0]):
            values = [row[metric] for row in group]
            if metric.startswith("us_"):
                times[metric + "_median"], times[metric + "_p95"] = percentiles(values)
            elif metric.startswith("n_"):
                lo, hi = min(values), max(values)
                stats[metric] = lo if lo == hi else f"{lo}..{hi}"
        summary.append(stats)
        phases.append(times)
    return {"summary.tsv": tsv(summary), "phases.tsv": tsv(phases)}


def check_saved(out):
    runs = json.loads((out / "environment.json").read_text())["runs"]
    with (out / "samples.tsv").open(newline="") as stream:
        rows = [
            {k: v if k in ("stage", "case", "mode", "cache") else int(v) for k, v in r.items()}
            for r in csv.DictReader(stream, delimiter="\t")
        ]
    for file, text in summarize(rows, runs).items():
        require((out / file).read_text() == text, f"recomputed {file} differs")
    print(f"Checked schedule and summaries for {len(rows)} CLI invocations")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--runs", type=int, default=21, help="measured rounds after one warm-up")
    output = parser.add_mutually_exclusive_group(required=True)
    output.add_argument("--out", type=Path, help="new results directory")
    output.add_argument("--check", type=Path, help="recompute summaries from saved samples only")
    parser.add_argument("--save-reports", action="store_true", help="retain full CLI JSON documents")
    args = parser.parse_args()
    if args.check:
        check_saved(args.check)
        return
    if args.runs < 1 or sys.platform != "linux" or platform.machine() != "x86_64":
        parser.error("use x86-64 Linux and at least one measured round")
    with tempfile.TemporaryDirectory(prefix="provably-perf-") as directory:
        work = Path(directory).resolve()
        env = prepare(work)
        meta = environment(env, args.runs)
        out = args.out
        out.mkdir(parents=True)
        if args.save_reports:
            (out / "reports").mkdir()
        (out / "environment.json").write_text(json.dumps(meta, indent=2) + "\n")
        samples = run(work, env, args.runs, out, args.save_reports)
        require(meta["sha256"] == fingerprints(), "inputs or binaries changed during the run")
        (out / "samples.tsv").write_text(tsv(samples))
        for file, text in summarize(samples, args.runs).items():
            (out / file).write_text(text)
        check_saved(out)


if __name__ == "__main__":
    main()
