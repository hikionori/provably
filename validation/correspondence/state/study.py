"""Run the state, call, induction and generic translation correspondence study."""

import argparse
import hashlib
import json
import os
from collections import Counter
from pathlib import Path
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
sys.path.insert(0, str(Path(__file__).resolve().parent))

import mir
import tracecheck
from reference import BOOL, CASES, PANIC, admitted, concrete, inputs, meets_contract, require
from reports import check_row, read_report, same_trace

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
RELEASE = ROOT / "target/release"
PIN = "+nightly-2026-08-15"

VIOLATIONS = {"bad_call": 2, "bad_result": 2, "misroute": 12, "bad_start": 1, "bad_step": 2,
              "skip": 3, "end::<2>": 2, "two": 2, "direct": 3}
NONPROOF = {"direct": "unsupported loop mutation", "two": "unverified callee end::<2>"}


def command(*args, stdin=None, code=0):
    env = dict(os.environ, CARGO_NET_OFFLINE="true", PATH=f"{RELEASE}:{os.environ['PATH']}")
    run = subprocess.run(args, cwd=ROOT, env=env, input=stdin, capture_output=True, text=True, timeout=240)
    if run.returncode != code:
        raise RuntimeError((args, run.returncode, run.stderr[-1500:], run.stdout[:1000]))
    return run.stdout


def suite(backend):
    rows = {}
    for file, code in [("cases.rs", 2), ("rejected.rs", 2)]:
        path = HERE / file
        result = command(RELEASE / "cargo-provably", "check", path.relative_to(ROOT), "--trace",
                         "--format", "json", "--backend", backend, "--no-cache", code=code)
        expected = {"direct"} if file == "rejected.rs" else set(CASES) - {"direct"}
        rows.update((row["function"], row) for row in read_report(result, path, expected))
    check_rows(rows, backend)
    return rows


def check_rows(rows, backend):
    require(set(rows) == set(CASES), "instance coverage", sorted(set(rows) ^ set(CASES)))
    for name, case in CASES.items():
        row = rows[name]
        require(row["function"] == name, name, "function identity")
        path = HERE / ("rejected.rs" if name == "direct" else "cases.rs")
        check_row(row, path, backend, case.status, [case.callee] if case.callee else [])
        if name in NONPROOF:
            require(NONPROOF[name] in row["message"], name, "unexpected nonproof")


def requests():
    for name in CASES:
        for x in inputs(name):
            yield name, x


def rust_observations():
    with tempfile.TemporaryDirectory(prefix="provably-state-") as tmp:
        exe = Path(tmp) / "exercise"
        # Support a normal Cargo build as well as packaged dependency trees.
        deps = [RELEASE / "deps", *sorted(RELEASE.glob("build/provably-macros/*/out"))]
        command("rustc", PIN, "--edition=2024", "-Coverflow-checks=yes", "-Cpanic=unwind", HERE / "exercise.rs",
                "--extern", f"provably={RELEASE}/libprovably.rlib", *(f"-Ldependency={p}" for p in deps), "-o", exe)
        stream = "".join(f"{name} {' '.join(str(int(v)) for v in x)}\n" for name, x in requests())
        return command(exe, stdin=stream).splitlines()


def encode(value):
    return "()" if value is None else str(value).lower()


def executions(rows, observations):
    bodies = {k: r["trace"]["body"] for k, r in rows.items() if k not in NONPROOF}
    summary = {name: dict(status=c.status, inputs=0, admitted=0, violations=0) for name, c in CASES.items()}
    observed_paths = {name: set() for name in CASES}
    exits = {name: tracecheck.concrete_returns(name, rows[name]["trace"]) for name in bodies}
    for (name, x), line in zip(requests(), observations, strict=True):
        out, calls = concrete(name, x)
        require(line == " ".join(map(encode, out)), name, x, "compiled Rust", line, out)
        if name in bodies:
            paths = set()
            actual, events = mir.execute(bodies, name, x, paths)
            observed_paths[name].update(paths)
            require(actual == out and tuple(map(type, actual)) == tuple(map(type, out)), name, x, "MIR", actual, out)
            require(events == calls, name, x, "call observations", events, calls)
            exits[name](x, actual, events, paths)
        record = summary[name]
        record["inputs"] += 1
        if admitted(name, x):
            record["admitted"] += 1
            if not meets_contract(name, x, out):
                record["violations"] += 1
                record.setdefault("example", dict(input=list(x), observed=list(out)))
    for name, record in summary.items():
        require(record["admitted"] and record["violations"] == VIOLATIONS.get(name, 0), name, "control", record)
    return summary, observed_paths


def replay(row):
    name = row["function"]
    observed = row["replay"]
    if row["status"] != "Disproven":
        require(observed is None, name, "unexpected replay")
        return
    model = tracecheck.model_values(name, row)
    out, _ = concrete(name, model)
    require(admitted(name, model) and not meets_contract(name, model, out), name, "replay witness")
    require(observed["arguments"] == list(map(encode, model)), name, "replay arguments")
    expected = ("panic", None) if out == PANIC else ("value", encode(out[0]))
    require((observed["outcome"], observed["value"]) == expected, name, "replay outcome")
    # Both replayable state cases return a Boolean without mutable outputs.
    required, = (v for v in BOOL if meets_contract(name, model, (v,)))
    require(observed.get("z3_unique_result") == encode(required), name, "replay expectation")


def study(backends):
    observations = rust_observations()
    previous = None
    for backend in backends:
        print(f"Checking {backend}", file=sys.stderr)
        rows = suite(backend)
        if previous is None:
            records, paths = executions(rows, observations)
        else:
            for name, row in rows.items():
                require(same_trace(row.get("trace"), previous[name].get("trace")), name, "different backend traces")
        for name, row in rows.items():
            replay(row)
            if name not in NONPROOF:
                records[name].update(tracecheck.check(row, paths[name]))
        previous = rows

    counts = Counter(c.status for c in CASES.values())
    total = {k: sum(r.get(k, 0) for r in records.values())
             for k in ("inputs", "admitted", "violations", "goals", "returns", "paths", "valuations", "rewritten")}
    total.update(traced=len(CASES) - len(NONPROOF), instances=len(CASES),
                 mir_inputs=sum(v["inputs"] for k, v in records.items() if k not in NONPROOF))
    require(total["rewritten"] > 0, "normalization never exercised")
    hashes = {f: hashlib.sha256((HERE / f).read_bytes()).hexdigest()
              for f in ("cases.rs", "rejected.rs", "exercise.rs")}
    return dict(schema=1, rustc=command("rustc", PIN, "--version").strip(), sources=hashes,
                backends=backends, totals_per_backend=total, statuses_per_backend=dict(counts), cases=records)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--backend", choices=["z3", "antt", "both"], default="both")
    parser.add_argument("--output", type=Path, help="write compact JSON here instead of stdout")
    options = parser.parse_args()
    result = study(["z3", "antt"] if options.backend == "both" else [options.backend])
    data = json.dumps(result, sort_keys=True, separators=(",", ":")) + "\n"
    if options.output:
        options.output.write_text(data)
        print(result["totals_per_backend"])
    else:
        sys.stdout.write(data)


if __name__ == "__main__":
    main()
