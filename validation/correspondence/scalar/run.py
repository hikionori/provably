#!/usr/bin/env python3
"""Exercise the public CLI, exact finite oracles, coverage accounting and negative controls."""

import argparse
import csv
import io
import json
import subprocess
import sys
from collections import Counter
from pathlib import Path

DIRECTORY = Path(__file__).resolve().parent
sys.path[:0] = [str(DIRECTORY), str(DIRECTORY.parent)]

from compare import Comparison, metadata
from controls import controls
from native import ENV, HERE, ROOT, compile_and_run
from spec import cases, check


REJECTIONS = {"wrap": "Blocked", "two_masks": "Unsupported", "float_identity": "Unsupported"}
COLUMNS = (
    "typed", "admitted", "switches", "excluded_panics", "panic", "wrong_value",
    "undefined_entry", "undefined_exit", "return_paths", "visited_returns", "goals",
    "visited_goals", "false_goals", "activations", "predicates", "changed_predicates",
)


def cli(path, backend, names):
    cmd = [ROOT / "target/release/cargo-provably", "check", path.relative_to(ROOT), "--trace", "--format",
           "json", "--backend", backend, "--no-cache"]
    result = subprocess.run(cmd, cwd=ROOT, env=ENV, text=True, capture_output=True, timeout=300)
    check(result.stdout, "CLI failure", cmd, result.returncode, result.stderr)
    report = json.loads(result.stdout)
    rows = report["results"]
    check([r["function"] for r in rows] == names, "result inventory", names)
    coverage, = report["coverage"]
    check(coverage["discovered"] == coverage["annotated"] == coverage["checked"] == len(names)
          and coverage["omitted"] == [] and
          coverage["proven"] == sum(r["status"] == "Proven" for r in rows), "coverage", coverage)
    for row in rows:
        check(row["backend"] == backend and not row["cached"], "unexpected proof source")
        if path.stem == "unsupported":
            check(row["status"] == REJECTIONS[row["function"]] and not row.get("trace")
                  and not row["obligations"], "rejection boundary", row)
        else:
            check(row.get("trace") and row["trace"]["pointer_width"] == coverage["pointer_width"],
                  "missing trace", row["function"], row["message"])
    code = {"originals": 0, "mutants": 1, "partial": 1, "unsupported": 2}[path.stem]
    if result.returncode != code:
        problems = [(r["function"], r["status"], r["message"]) for r in rows if r["status"] != "Proven"]
        raise AssertionError((backend, path.name, "unexpected exit", result.returncode, problems))
    return rows


def mutation_line(original, mutant):
    check(original.name == mutant.name and original.line == mutant.line, "mutation pairing")
    before, after = original.source.splitlines(), mutant.source.splitlines()
    changes = [i for i, (a, b) in enumerate(zip(before, after, strict=True)) if a != b]
    check(len(changes) == 1, "expected one edited line", mutant.name, changes)
    return mutant.clauses[0].line + changes[0]


def account(comparison):
    c = comparison.counts.copy()
    c.update({
        "return_paths": len(comparison.sites.exit), "visited_returns": len(comparison.returns),
        "goals": len(comparison.ir.goals), "visited_goals": len(comparison.hits),
        "false_goals": len(comparison.fails), "activations": sum(comparison.hits.values()),
        "predicates": comparison.ir.occurrences, "changed_predicates": comparison.ir.changed,
    })
    return c


def goal_rows(group, case, trace, comparison):
    for i, (goal, blocks) in enumerate(zip(trace["problem"]["goals"], trace["paths"], strict=True)):
        s = goal["span"]
        location = f"{s['line']}.{s['column']}-{s['end_line']}.{s['end_column']}"
        path = "/".join(map(str, blocks)) or "entry"
        label = goal["kind"].split(" (")[0]
        yield [group, case.name, i, comparison.sites.lines[i], location, path, label,
               comparison.hits[i], comparison.fails[i]]


def study(backends):
    summary = [["suite", "function", "edited_line", *COLUMNS, *backends]]
    obligations = [["suite", "function", "goal", "source_line", "mir_span", "path",
                    "kind", "active_inputs", "false_inputs"]]
    totals, detected = Counter(), []
    originals = list(cases(HERE / "originals.rs"))
    for group in ("originals", "mutants", "partial"):
        path = HERE / f"{group}.rs"
        subjects = list(cases(path))
        names = [case.name for case in subjects]
        if group == "mutants":
            edits = [mutation_line(a, b) for a, b in zip(originals, subjects, strict=True)]
        else:
            edits = [""] * len(subjects)
        native = compile_and_run(path, subjects)
        reports = [cli(path, backend, names) for backend in backends]
        for i, case in enumerate(subjects):
            rows = [report[i] for report in reports]
            trace = rows[0]["trace"]
            for row in rows:
                metadata(path, case, row)
                check(row["trace"] == trace, "backend trace disagreement", case.name)
            comparison = Comparison(case, trace)
            comparison.run(native[case.name])
            for row in rows:
                comparison.verdict(group, row)
            detected.extend(controls(group, case, rows[0], native[case.name]))
            counts = account(comparison)
            if group == "originals" and case.name in ("route", "wide", "residue"):
                check(counts["changed_predicates"] > 0, "normalization was not exercised", case.name)
            totals.update(counts)
            summary.append([group, case.name, edits[i], *(counts[k] for k in COLUMNS),
                            *(row["status"] for row in rows)])
            obligations.extend(goal_rows(group, case, trace, comparison))
        print(f"{group} passed for {len(subjects)} functions", flush=True)

    rejected = [cli(HERE / "unsupported.rs", b, list(REJECTIONS)) for b in backends]
    for i, name in enumerate(REJECTIONS):
        summary.append(["unsupported", name, "", *([""] * len(COLUMNS)),
                        *(rows[i]["status"] for rows in rejected)])
    check(len(set(detected)) == 15, "corruption control count", detected)
    print(json.dumps({"backends": backends, "boundary_rejections": len(REJECTIONS),
                      "detected_corruptions": len(detected), **totals}, sort_keys=True))
    return {"summary.tsv": summary, "obligations.tsv": obligations}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--backend", choices=["both", "z3", "antt"], default="both")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--write-results", action="store_true")
    mode.add_argument("--check-results", action="store_true")
    args = parser.parse_args()
    if (args.write_results or args.check_results) and args.backend != "both":
        parser.error("the saved reports cover both backends")
    results = study(["z3", "antt"] if args.backend == "both" else [args.backend])
    for filename, rows in results.items():
        sink = io.StringIO()
        csv.writer(sink, delimiter="\t", lineterminator="\n").writerows(rows)
        if args.write_results:
            (HERE / filename).write_text(sink.getvalue())
        if args.check_results:
            check((HERE / filename).read_text() == sink.getvalue(), "stale results", filename)


if __name__ == "__main__":
    main()
