"""Harness tests with synthetic reports only. No verifier or solver is needed."""

from collections import Counter
from copy import deepcopy
import csv
import io
from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
import exports
import run
from cases import ACCOUNT, CASES, DEPS, HOST, LEDGER_CASE, MODES, PAYMENTS, SETTLE, WITHDRAW, schedule, validate

SINGLE = CASES[0]
CANDIDATE = next(c for c in CASES if c.name == "candidate")


def document(mode="strict"):
    fast = mode == "fast"
    counts = dict(z3=1, antt=int(not fast), antt_core=int(not fast),
                  rustc_startup=1, mir_extraction=1, missing_driver_timing=0, vc_generation=4)
    return {
        "schema_version": 1,
        "counts": counts,
        "timings": {"frontend_us": 40, "verification_us": 30},
        "timings_us": dict(counts),
        "results": [{
            "function": "withdraw", "status": "Proven", "mode": mode,
            "backend": "z3" if fast else "antt",
            "provenance": "SolverVerified" if fast else "KernelChecked",
            "cached": False, "obligations": 4, "dependencies": [], "assumptions": [],
            "specification": {}, "counterexample": None, "replay": None,
            **({"screening": dict(sat=0, unsat=4, unknown=0)} if mode == "hybrid" else {}),
        }],
        "coverage": [{
            "target": "/repo/samples/valid.rs", "target_triple": HOST, "pointer_width": 64,
            "features": [], "checked": 1, "discovered": 4, "annotated": 4, "proven": 1,
            "omitted": ["increment", "saturating", "cap"],
        }],
    }


class Reports(unittest.TestCase):
    def test_fresh_successes_match_across_modes(self):
        signatures = [validate(SINGLE, mode, "off", 0, document(mode)) for mode in MODES]
        self.assertEqual(signatures[0], signatures[1])
        self.assertEqual(signatures[0], signatures[2])

    def test_rejects_missing_duplicate_or_different_program(self):
        for change in (
            lambda d: d["results"].clear(),
            lambda d: d["results"].append(d["results"][0]),
            lambda d: d["coverage"][0].update(checked=2),
            lambda d: d["results"][0].update(obligations=3),
            lambda d: d["results"][0].update(dependencies=["missing"]),
            lambda d: d["results"][0].update(mode="fast"),
            lambda d: d["timings_us"].update(z3=-1),
        ):
            report = document()
            change(report)
            with self.assertRaises(ValueError):
                validate(SINGLE, "strict", "off", 0, report)
        with self.assertRaises(ValueError):
            validate(SINGLE, "strict", "off", 2, document())

    def test_rejects_wrong_assurance_and_cache(self):
        for mode in MODES:
            for change in ("provenance", "core", "cached"):
                report = document(mode)
                row = report["results"][0]
                if change == "provenance":
                    row["provenance"] = "KernelChecked" if mode == "fast" else "SolverVerified"
                elif change == "core":
                    report["counts"]["antt_core"] = int(mode == "fast")
                else:
                    row["cached"] = True
                with self.subTest(mode=mode, change=change), self.assertRaises(ValueError):
                    validate(SINGLE, mode, "off", 0, report)

    def test_rejects_incomplete_capture_or_screening(self):
        for phase, count in (("rustc_startup", 0), ("mir_extraction", 0),
                             ("missing_driver_timing", 1), ("vc_generation", 3)):
            report = document()
            report["counts"][phase] = count
            with self.subTest(phase=phase), self.assertRaises(ValueError):
                validate(SINGLE, "strict", "off", 0, report)
        report = document("hybrid")
        report["results"][0]["screening"]["unsat"] = 3
        with self.assertRaises(ValueError):
            validate(SINGLE, "hybrid", "off", 0, report)

    def test_candidates_are_not_counted_as_confirmations(self):
        report = document("fast")
        first = report["results"][0]
        first.update(function="overflow", obligations=3, status="Unknown",
                     provenance="UnconfirmedCandidate", counterexample={"n": str(2**64 - 1)},
                     open_goals=[{"kind": "arithmetic safety"}])
        second = deepcopy(first)
        second.update(function="wrong", obligations=4, counterexample={"amount": "0", "balance": "1"})
        report["results"].append(second)
        report["counts"]["vc_generation"] = 7
        report["coverage"][0].update(target="/repo/samples/invalid.rs", checked=2,
                                     discovered=2, annotated=2, omitted=[], proven=0)
        validate(CANDIDATE, "fast", "off", 1, report)
        metrics = run.metrics(report)
        self.assertEqual((metrics["models"], metrics["candidates"], metrics["confirmed"]), (2, 2, 0))
        first["replay"] = {"outcome": "panic"}
        with self.assertRaises(ValueError):
            validate(CANDIDATE, "fast", "off", 1, report)

    def test_cache_hit_and_dependency_invalidation(self):
        report = document("fast")
        rows = {
            name: dict(report["results"][0], function=name, obligations=count,
                       dependencies=DEPS.get(name, []), cached=True)
            for name, count in LEDGER_CASE.goals.items()
        }
        report["results"] = list(rows.values())
        report["coverage"] = [
            dict(report["coverage"][0], target=target, annotated=n, discovered=n,
                 checked=n, proven=n, omitted=[])
            for target, n in ((ACCOUNT, 5), (PAYMENTS, 1))
        ]
        report["counts"].update(z3=0, rustc_startup=2, mir_extraction=2, vc_generation=30)
        validate(LEDGER_CASE, "fast", "repeat", 0, report)
        with self.assertRaises(ValueError):
            validate(LEDGER_CASE, "fast", "empty", 0, report)
        report["counts"].update(z3=1, vc_generation=22)
        rows[WITHDRAW].update(
            status="Unknown", provenance="UnconfirmedCandidate", obligations=2,
            cached=False, counterexample={"balance": "1", "amount": "1"},
            open_goals=[{"kind": "ensures"}],
        )
        report["coverage"][1]["proven"] = 0
        # The callee's model must override a cached success of the caller.
        with self.assertRaises(ValueError):
            validate(LEDGER_CASE, "fast", "repeat", 2, report, "body")
        report["coverage"][0]["proven"] = 4
        rows[SETTLE].update(status="Blocked", provenance="Blocked", obligations=0, cached=False)
        validate(LEDGER_CASE, "fast", "repeat", 2, report, "body")
        self.assertEqual(run.metrics(report)["hits"], 4)


class Measurement(unittest.TestCase):
    def test_schedule_and_flags(self):
        positions = Counter()
        for i in range(1, 22):
            tasks = list(schedule(i))
            for case in CASES:
                modes = [m for c, m, cache in tasks if c == case and cache == "off"]
                self.assertCountEqual(modes, MODES)
                for position, mode in enumerate(modes):
                    positions[case.name, case.jobs, position, mode] += 1
            for j, (case, mode, cache) in enumerate(tasks):
                args = case.arguments(Path("/tmp/study"), mode, cache)
                self.assertEqual(args[args.index("--mode") + 1], mode)
                self.assertNotIn("--backend", args)
                self.assertEqual("--no-cache" in args, cache == "off")
                if cache == "empty":
                    self.assertEqual(tasks[j+1], (LEDGER_CASE, mode, "repeat"))
        self.assertEqual(set(positions.values()), {7})

    def test_independent_measurement(self):
        with tempfile.TemporaryDirectory() as tmp:
            env = run.prepare(Path(tmp))
            self.assertEqual(env["CARGO_NET_OFFLINE"], "true")
            metrics, stdout, stderr = run.invoke(
                [sys.executable, "-I", "-c", "print(17); raise SystemExit(2)"], tmp, env,
            )
            self.assertEqual((metrics["exit"], stdout, stderr), (2, b"17\n", b""))
            self.assertGreater(metrics["wall_us"], 0)
            self.assertGreater(metrics["rss_kib"], 0)

    def test_tail_and_exclusions(self):
        self.assertEqual(run.percentiles(range(1, 22)), (11, 20))
        self.assertEqual(run.percentiles([9, 1, 7, 4]), (5.5, 9))
        samples = []
        for stage, case, mode, cache in run.plan(3):
            time = int(stage) if stage in ("1", "2", "3") else 99999
            samples.append(dict(
                stage=stage, case=case.name, jobs=case.jobs, mode=mode, cache=cache,
                wall_us=time, cpu_us=time, rss_kib=time, **run.metrics(document(mode)),
            ))
        summary = run.summarize(samples, 3)["summary.tsv"]
        rows = list(csv.DictReader(io.StringIO(summary), delimiter="\t"))
        self.assertEqual(len(rows), 36)
        for row in rows:
            self.assertEqual((row["wall_us_median"], row["wall_us_p95"]), ("2", "3"))
        with self.assertRaises(ValueError):
            run.summarize(samples[:-1], 3)
        with self.assertRaises(ValueError):
            run.summarize(samples + [samples[0]], 3)


class ExportReports(unittest.TestCase):
    def test_only_fresh_complete_declaration_profiles_count(self):
        report = {
            "verdict": "accepted", "module": "provably", "caught": [], "stopped": None,
            "elaborated_this_run": True, "reused_declarations": 0,
            "holes": {"declarations": 0, "goals": 0},
            "trust": dict(native_extensions=["nat"], on_trust_elsewhere=0, assumed=[],
                          cached_with_natives=[], native_warnings=[], on_trust=[]),
            "declarations": [
                dict(name=f"goal{i}", status="admitted", counters=dict(elab_micros=i, kernel_micros=3))
                for i in range(2)
            ],
            "counters": dict(elab_micros=1, kernel_micros=6),
        }
        self.assertEqual(exports.counters(report, 2), report["counters"])
        for change in (
            lambda d: d.update(reused_declarations=1),
            lambda d: d["holes"].update(goals=1),
            lambda d: d["trust"].update(on_trust=["foreign"]),
            lambda d: d["declarations"].reverse(),
            lambda d: d["declarations"][0].update(status="rejected"),
            lambda d: d["declarations"][0]["counters"].update(elab_micros=False),
            lambda d: d["counters"].update(kernel_micros=7),
        ):
            altered = deepcopy(report)
            change(altered)
            with self.assertRaises(ValueError):
                exports.counters(altered, 2)

    def test_export_rounds_bind_proofs_and_exclude_warmups(self):
        rows = [
            dict(function=name, goals=n, proof_sha256=name, round=i, export_wall_us=t)
            for name, (_, n) in exports.SUBJECTS.items()
            for i, t in enumerate([501, 10, 20])
        ]
        for row in exports.summarize(rows, 2):
            self.assertEqual((row["export_wall_us_median"], row["export_wall_us_p95"]), (15, 20))
        for change in ({"round": 0}, {"goals": 0}, {"proof_sha256": "another"}):
            altered = deepcopy(rows)
            altered[1].update(change)
            with self.assertRaises(ValueError):
                list(exports.summarize(altered, 2))


if __name__ == "__main__":
    unittest.main()
