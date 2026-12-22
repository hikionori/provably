#!/usr/bin/env python3
"""Exercise the two original generated studies and their separate reductions offline."""

import argparse
import resource
import shlex
import subprocess
import sys
import tempfile
import time
import traceback
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import compare
import controls
from common import (
    AUDIT,
    BACKENDS,
    BASE,
    PIN,
    frozen,
    inventory,
    module,
    read,
    require,
    save,
    setup,
    sha,
)


@dataclass(frozen=True)
class Run:
    audit: Path
    subject: Path
    out: Path
    tmp: Path
    workers: int

    @property
    def cli(self):
        return self.subject / "target/release/cargo-provably"

    def script(self, relative, *args, expected=0, ending=None):
        # The generators import siblings. -E and -s disable external Python configuration.
        cmd = [sys.executable, "-EBs", "-X", f"pycache_prefix={self.tmp / 'pycache'}",
               str(self.audit / relative), *map(str, args)]
        name = relative.replace("/", "-").removesuffix(".py")
        if "--backend" in args:
            name += "-" + args[args.index("--backend") + 1]
        path = self.out / "logs" / (name + ".txt")
        print(f"Running {relative}, see {path}", flush=True)
        with path.open("x") as log:
            print("+", shlex.join(cmd), file=log, flush=True)
            completed = subprocess.run(cmd, cwd=self.out, stdout=log, stderr=subprocess.STDOUT)
        text = path.read_text().strip()
        require(completed.returncode == expected and (not ending or text.endswith(ending)),
                f"{relative} returned {completed.returncode}, see {path}\n{text[-1200:]}")
        return text


def unsigned(ctx, tools):
    folder, evidence, spool = (ctx.out / name for name in ("pairs", "evidence", "proofs"))
    ctx.script("differential/generate.py", "--output", folder, "--seed", 20260815,
               "--count", 40, "--batch-size", 20)
    ctx.script("differential/run.py", "--output", folder, "--keep-tables")
    for name in ("summary.json", "manifest.csv"):
        require(sha(folder / name) == sha(ctx.audit / "differential" / name), f"unsigned {name} changed")
    ctx.script("compile_tables.py", folder, "--subject", ctx.subject, "--evidence", evidence)
    for name in ("compiled_capture.json", "compiled_optimized.json"):
        require(sha(evidence / name) == sha(ctx.audit / "evidence" / name), f"annotated {name} changed")

    # The old top-level run() requires source at 9091d60. Reuse its unchanged
    # batch collector and join with our own checked inventory of the new build.
    collector = module(ctx.audit / "verify_pairs.py")
    groups = collector.load_cases(folder, "cases.csv")
    spool.mkdir()
    save(spool / "pin.json", {"tools": tools})
    with ThreadPoolExecutor(max_workers=ctx.workers) as pool:
        jobs = [pool.submit(collector.run_batch, folder, spool, ctx.cli, backend, path, groups[path])
                for backend in BACKENDS for path in sorted(groups)]
        for job in jobs:
            job.result()
    ctx.script("verify_pairs.py", "join", folder, spool, "--evidence", evidence)
    summary = read(evidence / "pair_summary.json")
    require(summary["verdicts_csv_sha256"] == sha(evidence / "pair_verdicts.csv"), "unsigned verdict digest")
    require(summary["obligations"] == {"antt": 13640, "z3": 13640}
            and summary["replays_matched_to_oracle"] == {"antt": 1000, "z3": 1000}
            and not summary["contradictions"] and not summary["replay_discrepancies"],
            "unsigned replay or obligation counts changed")
    return compare.differential(ctx)


def signed(ctx):
    folder, results = ctx.out / "algebra", ctx.out / "algebra-results"
    ctx.script("algebra/run.py", "--work", folder, "--out", results,
               "--lib", ctx.cli.parent, "--jobs", ctx.workers)
    for backend in BACKENDS:
        ctx.script("algebra/check_text.py", folder, "--backend", backend,
                   ending=f"{backend} printed formulas checked against 165888 Rust returns. "
                          "54561 disagreements confined to edits.")
    return compare.algebra(ctx)


def exercise(ctx, summary):
    manifest = frozen(ctx.audit)
    (ctx.out / "audit.sha256").write_text(manifest)
    # -B prevents writes, while a fresh prefix also excludes old local bytecode.
    sys.pycache_prefix = str(ctx.tmp / "pycache")
    setup(ctx.subject, ctx.tmp, ctx.out / "receipts")
    tools = summary["tools"] = inventory(ctx.audit, ctx.subject)
    save(ctx.out / "summary.json", summary)
    checks = summary["checks"]
    for name, expected in (("differential/test_study.py", 6), ("test_verdicts.py", 5)):
        text = ctx.script(name, "-v", ending="OK")
        require(f"Ran {expected} tests" in text, f"missing controls {name}")
        checks[name] = expected
    # Keep independent results available even if another comparison finds a regression.
    primary, failures = [], []
    for name, action in (("differential", lambda: unsigned(ctx, tools)), ("algebra", lambda: signed(ctx)),
                         ("isolated", lambda: controls.isolated(ctx)), ("reductions", lambda: controls.reductions(ctx)),
                         ("reproductions", lambda: controls.reproductions(ctx))):
        try:
            result = action()
            if name in ("differential", "algebra"):
                primary.extend(result)
                checks[name] = dict(verdicts=len(result), confirmed_replays=sum(bool(r["witness"]) for r in result))
                if name == "algebra" and not failures:
                    summary["generated_totals"] = compare.primary(primary, ctx.out)
            else:
                checks[name] = result
        except (ValueError, KeyError, IndexError, TypeError, RuntimeError, OSError, subprocess.SubprocessError) as err:
            failures.append(name)
            checks[name] = {"error": str(err)}
            traceback.print_exc()
        save(ctx.out / "summary.json", summary)
    require(frozen(ctx.audit) == manifest, "frozen audit changed during run")
    require(inventory(ctx.audit, ctx.subject) == tools, "subject changed during run")
    require(not failures, f"failed checks: {', '.join(failures)}")
    require(len(list((ctx.out / "receipts").glob("*.json"))) == 64 + 24 + 102 + 12,
            "unexpected number of pinned Cargo invocations")
    files = {p.relative_to(ctx.out): sha(p) for p in sorted(ctx.out.rglob("*"))
             if p.is_file() and p != ctx.out / "summary.json"}
    evidence = ctx.out / "evidence.sha256"
    evidence.write_text("".join(f"{digest}  {path}\n" for path, digest in files.items()))
    summary["sha256"] = {str(p): digest for p, digest in files.items() if p.suffix in (".tsv", ".csv", ".bin")}
    summary["sha256"]["evidence.sha256"] = sha(evidence)
    summary["passed"] = True


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ("audit-root", "subject", "output"):
        parser.add_argument("--" + key, type=Path, required=True)
    parser.add_argument("--workers", type=int, choices=(1, 2), default=2)
    opts = parser.parse_args()
    audit, subject, out = (p.resolve() for p in (opts.audit_root, opts.subject, opts.output))
    if out.exists() or out.is_relative_to(audit):
        parser.error("--output must be a fresh directory outside the frozen audit")
    out.mkdir(mode=0o700, parents=True)
    (out / "logs").mkdir()
    (out / "receipts").mkdir()
    started = time.monotonic()
    summary = dict(passed=False, audit_commit=AUDIT, baseline_subject=BASE, audit_sha256=PIN,
                   audit_root=str(audit), subject=str(subject), python=sys.version, checks={},
                   limits=dict(workers=opts.workers, differential_jobs=1, algebra_jobs=opts.workers,
                               differential_timeout_ms=60000, reproductions_timeout_ms=60000,
                               default_timeout_ms=30000, default_max_steps=1024, check_wall_seconds=900))
    summary["limits"]["cgroup"] = {p.name: p.read_text().strip() for p in Path("/sys/fs/cgroup").glob("*.max")
                                   if p.name in ("cpu.max", "memory.max", "pids.max")}
    save(out / "summary.json", summary)
    try:
        with tempfile.TemporaryDirectory(prefix="primary-") as tmp:
            exercise(Run(audit, subject, out, Path(tmp), opts.workers), summary)
    except (Exception, SystemExit) as err:
        summary.update(passed=False, error=str(err))
        traceback.print_exc()
    finally:
        summary["elapsed_seconds"] = round(time.monotonic() - started, 2)
        summary["max_child_rss_kib"] = resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss
        summary["runner_peak_rss_kib"] = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss
        save(out / "summary.json", summary)
    print(out / "summary.json", flush=True)
    return 0 if summary["passed"] else 1


if __name__ == "__main__":
    sys.exit(main())
