"""Protocol and fail-closed tests. The CLI fixture exercises transport, never proof."""

from copy import deepcopy
from io import BytesIO
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

BRIDGE = Path(__file__).resolve().parents[1] / "bridge"
sys.path.insert(0, str(BRIDGE))
from transport import frame  # noqa: E402
from regressions import cargo_path, regression_tests, render_arguments  # noqa: E402
from verification import Error, Verifier, parse, source_path  # noqa: E402

CANDIDATE = dict(status="Unknown", code="PV0002", level=None, provenance="UnconfirmedCandidate")
REPRODUCED = dict(status="Disproven", code="PV0001", level=None, provenance="ConcreteCounterexample")

CLI_FIXTURE = """#!/usr/bin/env python3
import json, sys
from pathlib import Path
Path("invoked.json").write_text(json.dumps(sys.argv[1:]))
with Path("history.jsonl").open("a") as log:
    print(json.dumps(sys.argv[1:]), file=log)
if "--replay" in sys.argv and Path("replay.json").exists():
    if Path("after.json").exists():
        Path("result.json").write_text(Path("after.json").read_text())
    print(Path("replay.json").read_text())
    sys.exit(1)
if Path("change").exists():
    Path(sys.argv[2]).write_text("changed")
print(Path("result.json").read_text())
sys.exit(int(Path("exitcode").read_text()))
"""


class Bridge(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.path = self.root / "a b.rs"
        self.path.write_text("// à😊y\n")
        binary = self.root / "cargo-provably"
        binary.write_text(CLI_FIXTURE)
        binary.chmod(0o755)
        self.env = dict(os.environ, PATH=f"{self.root}{os.pathsep}{os.environ['PATH']}")
        self.verifier = Verifier(self.root, "z3", 10, str(binary))
        self.row = {
            "function": "f",
            "status": "Proven",
            "code": "PV0000",
            "backend": "z3",
            "mode": "fast",
            "provenance": "SolverVerified",
            "level": "L3",
            "dependencies": [],
            "span": {"file": str(self.path), "line": 1, "column": 5},
            "assumptions": [],
            "message": "checked",
            "obligations": 1,
            "cached": False,
            "specification": {
                "signature": "fn f(x: u8) -> u8",
                "requires": [],
                "ensures": ["result == x"],
                "assumes": [],
                "invariants": [],
                "signed": False,
                "loop_invariants": [],
                "decreases": [],
                "types": {},
            },
        }
        self.report = {"schema_version": 1, "results": [self.row]}
        self.write_report()
        self.options = ["--file", self.path.name, "--lock", "reviewed.json"]

    def coverage(self, rows):
        count = len(rows)
        name = rows[0]["function"] if rows else ""
        target = "::".join(name.split("::", 3)[:3]) if "::" in name else str(self.path)
        return [
            {
                "target": target,
                "target_triple": "x86_64-unknown-linux-gnu",
                "pointer_width": 64,
                "features": [],
                "discovered": count,
                "annotated": count,
                "checked": count,
                "proven": sum(item["status"] == "Proven" for item in rows),
                "omitted": [],
            }
        ]

    def write_report(self, exit_code=0):
        coverage = self.coverage(self.report["results"])
        (self.root / "result.json").write_text(json.dumps({"coverage": coverage, **self.report}))
        (self.root / "exitcode").write_text(str(exit_code))

    def call(self, mode, *args, data=b"", expected=0):
        output = subprocess.run(
            [sys.executable, "-I", str(BRIDGE), mode, *args],
            input=data,
            capture_output=True,
            env=self.env,
            cwd=self.root,
            timeout=30,
        )
        self.assertEqual(output.returncode, expected, (output.stdout, output.stderr))
        return output.stdout

    def test_baseline_is_exclusive_and_body_locations_are_irrelevant(self):
        self.call("snapshot", *self.options)
        self.call("snapshot", *self.options, expected=2)
        self.row["span"]["line"] = 270
        self.write_report()
        report = parse(self.call("guard", *self.options))
        self.assertTrue(report["accepted"])
        self.assertEqual(report["guard"]["status"], "Unchanged")
        self.call("guard", *self.options, "--backend", "antt", expected=2)

    def test_repeated_policy_or_target_cannot_silently_replace_an_earlier_value(self):
        for options in [
            ["--mode=strict", "--mode", "fast"],
            ["--backend", "antt", "--backend=z3"],
            ["--root", "other", "--root", "."],
            ["--timeout", "10", "--timeout", "120"],
            ["--file", "other.rs"],
            ["--lock", "other.json"],
        ]:
            self.call("snapshot", *options, *self.options, expected=2)
            self.assertFalse((self.root / "invoked.json").exists())
            self.assertFalse((self.root / "reviewed.json").exists())
        self.call("lsp", "--workspace", "--workspace", expected=2)
        self.call("snapshot", "--lock", "reviewed.json", "--workspace", "--workspace", expected=2)

    def test_failures_do_not_block_spec_review_or_permit_approval(self):
        original = self.row.copy()
        # The snapshot and guard preflight request --no-replay.
        self.row.update(CANDIDATE, counterexample={"x": "0"})
        self.write_report(1)
        self.call("snapshot", *self.options)
        result = parse(self.call("guard", *self.options, expected=1))
        self.assertFalse(result["accepted"])
        self.assertEqual(result["guard"]["status"], "Unchanged")
        self.row.clear()
        self.row.update(original)
        self.write_report()
        self.assertTrue(parse(self.call("guard", *self.options))["accepted"])

    def test_proved_but_changed_specs_are_rejected(self):
        second = dict(deepcopy(self.row), function="another")
        self.report["results"].append(second)
        baseline = self.verifier_run().specification()
        original = deepcopy(self.row)
        for key, value in [
            ("requires", ["x == 0"]),
            ("ensures", ["result == result"]),
            ("signature", "fn f(y: u8) -> u8"),
            ("assumes", ["x != 0"]),
            ("invariants", ["x == 1"]),
            ("types", {"Storage": {"usage": "u8"}}),
            ("signed", True),
            ("decreases", ["y"]),
            ("loop_invariants", ["x <= 0"]),
        ]:
            with self.subTest(key=key):
                self.row["specification"][key] = value
                if key in {"requires", "assumes"}:
                    self.row["assumptions"] = value
                diff = self.verifier_run().guard(baseline)
                self.assertEqual(diff["status"], "Changed")
                self.assertIn(key, diff["diff"])
                self.row.update(deepcopy(original))
        self.row["assumptions"] = ["unchecked"]
        with self.assertRaisesRegex(Error, "assumptions"):
            self.verifier_run()
        self.row["specification"]["assumes"] = ["unchecked"]
        changed = self.verifier_run().guard(baseline)
        self.assertEqual(changed["status"], "Changed")
        self.assertIn("assumptions", changed["diff"])
        self.row.update(original)
        self.report["results"].reverse()
        self.assertEqual(self.verifier_run().guard(baseline)["status"], "Unchanged")
        self.report["results"].remove(second)
        self.assertEqual(self.verifier_run().guard(baseline)["status"], "Changed")

    def verifier_run(self):
        self.write_report()
        return self.verifier.check(self.path)

    def test_ambiguous_or_missing_specs_cannot_be_locked(self):
        self.report["results"].append(self.row)
        with self.assertRaisesRegex(Error, "ambiguous"):
            self.verifier_run().specification()
        self.report["results"].pop()
        self.row.pop("specification")
        with self.assertRaisesRegex(Error, "missing specification"):
            self.verifier_run().specification()

    def test_workspace_maps_to_explicit_selector(self):
        self.row["function"] = "bank-app::lib::bank_app::redeem"
        self.write_report()
        args = ["--workspace", "--lock", "reviewed.json"]
        self.call("snapshot", *args)
        argv = parse((self.root / "reviewed.json").read_bytes())
        self.assertEqual(argv["target"], "--workspace")
        self.assertEqual(
            json.loads((self.root / "invoked.json").read_text()),
            [
                "check",
                "--workspace",
                "--format",
                "json",
                "--backend",
                "z3",
                "--no-cache",
                "--no-replay",
            ],
        )
        self.call("guard", *self.options, expected=2)

    def test_modes_bind_reviews_and_legacy_backends_are_unambiguous(self):
        path = self.root / "reviewed.json"
        for mode, backend, proof in [
            ("fast", "z3", "SolverVerified"),
            ("strict", "antt", "KernelChecked"),
            ("hybrid", "antt", "KernelChecked"),
        ]:
            with self.subTest(mode=mode):
                self.row.update(mode=mode, backend=backend, provenance=proof)
                if mode == "hybrid":
                    self.row["screening"] = {"sat": 0, "unsat": 0, "unknown": 1}
                self.write_report()
                args = [*self.options, "--mode", mode]
                self.call("snapshot", *args)
                lock = parse(path.read_bytes())
                self.assertEqual((lock["mode"], lock["backend"]), (mode, backend))
                result = parse(self.call("guard", *args))
                self.assertTrue(result["accepted"])
                self.assertEqual(result["mode"], mode)
                self.assertIn("--mode", self.history()[-1])
                self.assertNotIn("--backend", self.history()[-1])
                before = self.history()
                self.call("guard", *args, "--backend", backend, expected=2)
                other = "strict" if mode != "strict" else "hybrid"
                for action in ("guard", "regress", "mcp"):
                    self.call(action, *self.options, "--mode", other, expected=2)
                self.assertEqual(self.history(), before)
                del lock["mode"]
                path.write_text(json.dumps(lock))
                if mode == "hybrid":
                    self.call("guard", *args, expected=2)
                    self.assertEqual(self.history(), before)
                else:
                    self.call("guard", *args)
                    self.call("guard", *self.options, "--backend", backend)
                self.assertEqual(parse(path.read_bytes()), lock)
                path.unlink()

    def test_hybrid_never_accepts_wrong_or_incomplete_dependency_evidence(self):
        screen = {"sat": 0, "unsat": 1, "unknown": 0}
        self.row.update(
            mode="hybrid", backend="antt", provenance="KernelChecked", screening=screen,
            dependencies=["helper"], level="L4",
        )
        helper = dict(deepcopy(self.row), function="helper", level="L3", dependencies=[])
        check = Verifier(self.root, "hybrid", 10, self.verifier.binary)
        for bad in [
            dict(helper, mode="strict"),
            dict(helper, provenance="SolverVerified"),
            dict(helper, screening=dict(screen, sat=1, unsat=0)),
            dict(helper, screening=dict(screen, unsat=True)),
            dict(helper, screening=dict(screen, unknown=-1, unsat=2)),
            dict(helper, screening=dict(screen, unsat=0)),
            dict(helper, cached=True),
            dict(helper, artifact="old", evidence_level="L5"),
            *[{k: v for k, v in helper.items() if k != field}
              for field in ("mode", "provenance", "screening")],
        ]:
            self.report["results"] = [self.row, bad]
            self.write_report()
            with self.subTest(helper=bad), self.assertRaises(Error):
                check.check(self.path)

    def test_candidate_and_compiled_replay_cannot_be_interchanged(self):
        replay = {"arguments": ["1u8"], "outcome": "value", "value": "0u8"}
        candidate = dict(self.row, **CANDIDATE, counterexample={"x": "1"})
        confirmed = dict(candidate, **REPRODUCED, replay=replay)
        for bad in [
            dict(candidate, provenance="Unknown"),
            dict(candidate, provenance="ConcreteCounterexample"),
            dict(candidate, counterexample=None),
            dict(candidate, replay=replay),
            dict(confirmed, provenance="UnconfirmedCandidate"),
            dict(confirmed, counterexample=None),
            dict(confirmed, replay=None),
            dict(confirmed, replay=dict(replay, outcome="panic")),
        ]:
            self.report["results"] = [bad]
            self.write_report(1)
            with self.subTest(row=bad), self.assertRaises(Error):
                self.verifier.check(self.path)
        self.report["results"] = [confirmed]
        self.write_report(1)
        self.call("snapshot", *self.options, expected=2)
        self.assertFalse((self.root / "reviewed.json").exists())
        self.assertFalse(self.verifier.check(self.path).proven)

    def test_exit_status_and_schema_checks(self):
        original = deepcopy(self.report)
        for report, code in [
            (dict(original, schema_version=2), 0),
            (dict(original, results=[]), 0),
            (dict(original, coverage=[]), 0),
            (
                dict(
                    original,
                    coverage=[
                        {
                            "discovered": 2,
                            "annotated": 2,
                            "checked": 1,
                            "proven": 1,
                            "omitted": ["g"],
                        }
                    ],
                ),
                0,
            ),
            (dict(original, results=[dict(self.row, backend="antt")]), 0),
            (dict(original, results=[dict(self.row, provenance="KernelChecked")]), 0),
            (dict(original, results=[dict(self.row, artifact="old")]), 0),
            (dict(original, results=[dict(self.row, evidence_level="L5")]), 0),
            (dict(original, results=[dict(self.row, screening={})]), 0),
            (dict(original, results=[dict(self.row, level="L1")]), 0),
            (dict(original, results=[dict(self.row, open_goals=[{"index": 0}])]), 0),
            (dict(original, results=[dict(self.row, level="bounded")]), 0),
            (dict(original, results=[dict(self.row, replay={"value": "0u8"})]), 0),
            (dict(original, results=[dict(self.row, counterexample={"x": "0"})]), 0),
            (dict(original, results=[dict(self.row, dependencies=["not_checked"])]), 0),
            (dict(original, results=[dict(self.row, code="PV0001")]), 0),
            (dict(original, results=[dict(self.row, obligations=0)]), 0),
            (dict(original, results=[dict(self.row, cached=True)]), 0),
            (dict(original, results=[dict(self.row, status="Unchecked")]), 0),
            (dict(original, results=[dict(self.row, status="Unknown")]), 0),
            (original, 1),
            (original, 23),
        ]:
            self.report = report
            self.write_report(code)
            with self.assertRaises(Error):
                self.verifier.check(self.path)
        for data in [b'{"x":1,"x":2}', b"NaN", b'{"number":Infinity}', b"null"]:
            with self.assertRaises(Error):
                parse(data)

    def test_logical_callees_are_bound_to_the_exact_cargo_target_and_specification(self):
        prefix = "bank::lib::ledger::"
        callee = dict(deepcopy(self.row), function=prefix + "math::identity")
        callee["specification"]["pure"] = True
        self.row.update(function=prefix + "f", dependencies=[callee["function"]], level="L4")
        definition = {"spec": deepcopy(callee["specification"]), "expression": "x"}
        self.row["specification"]["definitions"] = {"math::identity": definition}
        self.report["results"].append(callee)
        self.write_report()
        lock = self.verifier.check(None).specification()
        definition["expression"] = "x + 0"
        self.write_report()
        drift = self.verifier.check(None).guard(lock)
        self.assertEqual(drift["status"], "Changed")
        self.assertIn("expression", drift["diff"])
        self.row["dependencies"] = []
        self.write_report()
        with self.assertRaisesRegex(Error, "logical definition"):
            self.verifier.check(None)
        self.row["dependencies"] = [callee["function"]]
        definition["spec"]["requires"] = ["x != 0"]
        self.write_report()
        with self.assertRaisesRegex(Error, "logical definition"):
            self.verifier.check(None)

    def test_dependency_checks_allow_proved_recursion_but_reject_broken_chains(self):
        helper = dict(deepcopy(self.row), function="helper")
        self.row.update(dependencies=["helper"], level="L4")
        helper.update(dependencies=["helper"], level="L4")
        self.report["results"].append(helper)
        self.assertTrue(self.verifier_run().proven)
        helper.update(dependencies=["omitted"])
        with self.assertRaisesRegex(Error, "missing dependency for helper"):
            self.verifier_run()
        helper.update(status="Blocked", code="PV0004", level=None, provenance="Blocked")
        self.write_report(1)
        with self.assertRaisesRegex(Error, "missing dependency for f"):
            self.verifier.check(self.path)

    def test_coverage_must_match_each_target_and_cannot_hide_proof_failures(self):
        self.row["function"] = "client::lib::client::f"
        self.row["dependencies"] = ["ledger::lib::bank::helper"]
        helper = dict(deepcopy(self.row), function="ledger::lib::bank::helper", dependencies=[])
        self.report["results"].append(helper)
        coverage = self.coverage([self.row]) + self.coverage([helper])
        self.report["coverage"] = coverage
        self.write_report()
        baseline = self.verifier.check(None).specification()
        coverage.reverse()
        self.write_report()
        self.assertEqual(self.verifier.check(None).guard(baseline)["status"], "Unchanged")
        for malformed in [
            coverage[:1],
            coverage + [coverage[0]],
            [dict(coverage[0], target="ledger::bin::bank"), coverage[1]],
            [dict(coverage[0], features=["a", "a"]), coverage[1]],
            [dict(coverage[0], proven=0), coverage[1]],
            [dict(coverage[0], discovered=2, omitted=[helper["function"]]), coverage[1]],
            [dict(coverage[0], target_triple=""), coverage[1]],
            [dict(coverage[0], pointer_width=63), coverage[1]],
        ]:
            self.report["coverage"] = malformed
            self.write_report()
            with self.assertRaises(Error):
                self.verifier.check(None)
        for field, value in [
            ("features", ["next"]),
            ("target_triple", "aarch64-unknown-linux-gnu"),
            ("pointer_width", 32),
        ]:
            self.report["coverage"] = [dict(coverage[0], **{field: value}), coverage[1]]
            self.write_report()
            drift = self.verifier.check(None).guard(baseline)
            self.assertEqual(drift["status"], "Changed")
            self.assertIn(field, drift["diff"])

    def test_path_and_change_checks(self):
        (self.root / "escape.rs").symlink_to(Path(__file__))
        for name in ("escape.rs", "../missing.rs", "exitcode", None, "\0"):
            with self.assertRaises(Error):
                source_path(self.root, name)
        (self.root / "change").touch()
        with self.assertRaisesRegex(Error, "source changed"):
            self.verifier_run()

    def test_regression_generation_requires_sanitized_replay(self):
        self.row.update(REPRODUCED, counterexample={"x": "255"})
        self.write_report(1)
        with self.assertRaisesRegex(Error, "no confirmed"):
            regression_tests(self.verifier.check(self.path))
        for arguments in (
            ["255u8);panic!()"],
            ["x"],
            [1],
            ["-1u8"],
            [f"{1 << 128}u128"],
            [f"{1 << 127}i128"],
            [f"{-(1 << 127) - 1}i128"],
            None,
        ):
            self.row["replay"] = {"outcome": "panic", "arguments": arguments, "value": None}
            self.write_report(1)
            with self.assertRaises(Error):
                regression_tests(self.verifier.check(self.path))
        self.row["replay"] = {"outcome": "value", "arguments": ["-128i8"], "value": "false"}
        self.write_report(1)
        self.assertIn(
            "assert_ne!(super::f(-128i8), false", regression_tests(self.verifier.check(self.path))
        )
        self.row["function"] = "f() {} fn injected"
        self.write_report(1)
        with self.assertRaises(Error):
            regression_tests(self.verifier.check(self.path))

    def history(self):
        return [json.loads(line) for line in (self.root / "history.jsonl").read_text().splitlines()]

    def test_structural_replay_rejects_malformed_and_unsafe_constructors(self):
        for data in [
            {"array": ["1u8"]},
            [None],
            [True],
            [[]],
            [{}],
            [{"tuple": "1u8"}],
            [{"tuple": ["true"], "array": []}],
            [{"array": ["false"], "extra": "panic!()"}],
            [{"array": [1]}],
            [{"shared": ["0u8"]}],
            [{"shared": {"shared": "0u8"}}],
            [{"tuple": [{"shared": "false"}]}],
            [{"shared": {"array": [{"shared": "1u8"}]}}],
            [{"mutable": "1u8"}],
            [{"array": [{"tuple": ["1u8); panic!()"]}]}],
            [{"tuple": [{"array": ["-129i8"]}]}],
            [{"array": ["false", "1u8"]}],
            [{"array": ["1u8", "1u16"]}],
            [{"array": [{"tuple": ["1u8"]}, {"tuple": ["1i8"]}]}],
            [{"array": [{"array": ["1u8"]}, {"array": []}]}],
        ]:
            with self.subTest(data=data), self.assertRaises(Error):
                render_arguments(data)
        with self.assertRaisesRegex(Error, "duplicate"):
            parse(b'{"arguments": [{"tuple": [], "tuple": ["1u8"]}]}')

    def test_structural_replay_bounds_count_containers_across_all_arguments(self):
        self.assertEqual(render_arguments([]), "")
        self.assertEqual(render_arguments([{"shared": {"tuple": []}}]), "&()")
        self.assertEqual(render_arguments([{"array": ["0u8"] * 256}]).count("0u8"), 256)
        with self.assertRaisesRegex(Error, "array length"):
            render_arguments([{"array": ["0u8"] * 257}])
        complete = [{"array": ["1u8"] * 255}] * 4
        self.assertEqual(render_arguments(complete).count("1u8"), 1020)
        with self.assertRaisesRegex(Error, "limit"):
            render_arguments(complete + [{"tuple": []}])
        with self.assertRaisesRegex(Error, "excessive"):
            render_arguments(["false"] * 1025)
        nested = "1u8"
        for _ in range(15):
            nested = {"tuple": [nested]}
        self.assertEqual(render_arguments([{"shared": nested}]), "&" + "(" * 15 + "1u8" + ",)" * 15)
        nested = {"tuple": [nested]}
        self.assertEqual(render_arguments([nested]), "(" * 16 + "1u8" + ",)" * 16)
        for excessive in [{"shared": nested}, {"tuple": [nested]}]:
            with self.assertRaisesRegex(Error, "limit"):
                render_arguments([excessive])

    def test_structural_replay_only_runs_after_regression_preflight(self):
        self.row.update(CANDIDATE, counterexample={"x[0]": "7"})
        self.write_report(1)
        self.call("snapshot", *self.options)
        replay = dict(
            deepcopy(self.row),
            **REPRODUCED,
            replay={
                "arguments": [{"shared": {"array": ["7u8"]}}],
                "outcome": "value",
                "value": "0u8",
            },
        )
        payload = {"schema_version": 1, "results": [replay], "coverage": self.coverage([replay])}
        (self.root / "replay.json").write_text(json.dumps(payload))
        self.call("guard", *self.options, expected=1)
        self.call("regress", "--file", self.path.name, expected=2)
        self.assertTrue(all("--replay" not in cmd for cmd in self.history()))
        snippet = self.call("regress", *self.options).decode()
        self.assertIn("super::f(&[7u8])", snippet)
        pre, replay_cmd = self.history()[-2:]
        self.assertIn("--no-replay", pre)
        self.assertIn("--replay", replay_cmd)
        # A changed declaration in the second report must suppress even a valid replay.
        replay["specification"]["requires"] = ["false"]
        replay["assumptions"] = ["false"]
        (self.root / "replay.json").write_text(json.dumps(payload))
        self.assertEqual(self.call("regress", *self.options, expected=2), b"")
        replay["specification"] = self.row["specification"]
        replay["assumptions"] = []
        valid = replay["replay"]
        for invalid in [
            dict(valid, arguments=[{"tuple": [{"array": ["0u8);panic!()"]}]}]),
            {"outcome": "panic", "arguments": valid["arguments"]},
            dict(valid, value={"tuple": []}),
            dict(valid, z3_unique_result=None),
            dict(valid, z3_unique_result={"tuple": []}),
        ]:
            replay["replay"] = invalid
            (self.root / "replay.json").write_text(json.dumps(payload))
            with self.subTest(replay=invalid):
                self.assertEqual(self.call("regress", *self.options, expected=2), b"")

    def test_changed_lock_stops_before_executing_a_candidate(self):
        self.row.update(CANDIDATE, counterexample={"x": "1"})
        self.write_report(1)
        self.call("snapshot", *self.options)
        self.row["specification"]["requires"] = ["x == 1"]
        self.row["assumptions"] = ["x == 1"]
        self.write_report(1)
        self.call("regress", *self.options, expected=2)
        drift = parse(self.call("guard", *self.options, expected=1))
        self.assertEqual(drift["guard"]["status"], "Changed")
        self.assertTrue(all("--no-replay" in cmd for cmd in self.history()))

    def test_unique_expectations_must_be_distinct_well_typed_literals(self):
        self.row.update(
            REPRODUCED,
            counterexample={"x": "1"},
            replay={"arguments": ["1u8"], "outcome": "value", "value": "0u8"},
        )
        for bad in ["0u8", "-0u8", "1", "true", "256u8", "1u16", "1u8); panic!()", 1]:
            self.row["replay"]["z3_unique_result"] = bad
            self.write_report(1)
            with self.assertRaisesRegex(Error, "invalid unique"):
                regression_tests(self.verifier.check(self.path))
        self.row["replay"]["z3_unique_result"] = "1u8"
        self.write_report(1)
        self.assertIn(
            "assert_eq!(super::f(1u8), 1u8)", regression_tests(self.verifier.check(self.path))
        )

    def cargo_candidate(self):
        self.row.update(
            CANDIDATE,
            counterexample={"x": "1"},
            function="bank-app::lib::bank_app::ledger::f",
        )
        self.other = dict(deepcopy(self.row), function="bank-app::lib::bank_app::other")
        self.report["results"].append(self.other)
        self.write_report(1)
        args = ["--workspace", "--lock", "protected.json"]
        self.call("snapshot", *args)
        replay = dict(
            deepcopy(self.row),
            **REPRODUCED,
            replay={
                "arguments": ["1u8"],
                "outcome": "value",
                "value": "0u8",
                "z3_unique_result": "1u8",
            },
        )
        self.replayed = {
            "schema_version": 1,
            "results": [replay],
            "coverage": self.coverage([replay]),
        }
        (self.root / "replay.json").write_text(json.dumps(self.replayed))
        return args + ["--function", self.row["function"]]

    def test_cargo_requires_exact_reviewed_function_and_complete_workspace_lock(self):
        args = self.cargo_candidate()
        for bad in [
            args[:-2],
            ["--workspace", "--function", args[-1]],
            args[:-1] + ["f"],
            args[:-1] + ["bank-app::lib::bank_app::missing"],
            args[:-1] + ["bank-app::bin::bank_app::ledger::f"],
            self.options + args[-2:],
        ]:
            self.call("regress", *bad, expected=2)
        self.other["specification"]["ensures"] = ["true"]
        self.write_report(1)
        self.call("regress", *args, expected=2)
        self.assertTrue(all("--no-replay" in cmd for cmd in self.history()))
        self.other["specification"]["ensures"] = ["result == x"]
        self.write_report(1)
        snippet = self.call("regress", *args).decode()
        self.assertIn("assert_eq!(::bank_app::ledger::f(1u8), 1u8)", snippet)
        pre, replay, post = self.history()[-3:]
        self.assertEqual(pre, post)
        self.assertIn("--no-replay", pre)
        self.assertIn("--workspace", replay)
        self.assertEqual(replay[-3:], ["--replay", "--function", args[-1]])
        locked = parse((self.root / "protected.json").read_bytes())
        partial = self.verifier.check(None, replay_function=args[-1])
        self.assertEqual(partial.guard(locked)["status"], "Unavailable")

    def test_filtered_replay_and_postflight_must_also_match_the_lock(self):
        args = self.cargo_candidate()
        original = self.replayed["results"][0]
        changed_features = [dict(self.replayed["coverage"][0], features=["unapproved"])]
        (self.root / "replay.json").write_text(
            json.dumps(dict(self.replayed, coverage=changed_features))
        )
        self.assertEqual(self.call("regress", *args, expected=2), b"")
        for changed in [
            dict(original, function=self.other["function"]),
            dict(original, assumptions=["trust me"]),
            dict(original, cached=True),
            dict(original, backend="antt"),
            dict(original, specification=dict(original["specification"], ensures=["true"])),
        ]:
            (self.root / "replay.json").write_text(
                json.dumps(dict(self.replayed, results=[changed]))
            )
            self.assertEqual(self.call("regress", *args, expected=2), b"")
        (self.root / "replay.json").write_text(json.dumps(self.replayed))
        self.other["specification"]["ensures"] = ["true"]
        (self.root / "after.json").write_text(
            json.dumps(dict(self.report, coverage=self.coverage(self.report["results"])))
        )
        self.assertEqual(self.call("regress", *args, expected=2), b"")
        self.assertIn("--no-replay", self.history()[-1])

    def test_cargo_path_only_emits_checked_crate_and_module_names(self):
        for invalid in [
            "f",
            "pkg::lib::crate::f",
            "pkg::lib::x::super::f",
            "pkg::lib::x::_",
            "pkg::lib::x::f();panic!()",
            "pkg::lib::x::f<u8>",
            "pkg::lib::x::::f",
        ]:
            with self.assertRaises(Error):
                cargo_path(invalid)
        self.assertEqual(cargo_path("tag::lib::tag::gen::match"), "::tag::r#gen::r#match")

    def test_cargo_mcp_opt_in_is_fixed_by_the_host(self):
        args = self.cargo_candidate()
        data = b"".join(
            json.dumps({"jsonrpc": "2.0", "id": i, "method": m, "params": p}).encode() + b"\n"
            for i, (m, p) in enumerate(
                [
                    ("initialize", {"protocolVersion": "2025-11-25"}),
                    ("tools/list", {}),
                    (
                        "tools/call",
                        {
                            "name": "provably_regressions",
                            "arguments": {"function": self.other["function"]},
                        },
                    ),
                    ("tools/call", {"name": "provably_regressions"}),
                ]
            )
        )
        without = list(map(parse, self.call("mcp", *args[:-2], data=data).splitlines()))
        self.assertEqual(len(without[1]["result"]["tools"]), 1)
        self.assertIn("error", without[3])
        with_replay = list(map(parse, self.call("mcp", *args, data=data).splitlines()))
        self.assertEqual(len(with_replay[1]["result"]["tools"]), 2)
        self.assertIn("error", with_replay[2])
        self.assertIn(
            "::bank_app::ledger::f", with_replay[3]["result"]["structuredContent"]["rust"]
        )
        self.assertEqual(sum("--replay" in cmd for cmd in self.history()), 1)

    def test_mcp_keeps_fixed_scope_and_surfaces_drift(self):
        self.call("snapshot", *self.options)
        self.row["specification"]["ensures"] = ["true"]
        self.write_report()
        requests = [
            ("initialize", {"protocolVersion": "2025-06-18"}),
            ("tools/list", {}),
            ("tools/call", {"name": "provably_check", "arguments": {"file": "../x.rs"}}),
            ("tools/call", {"name": "provably_check"}),
            ("prompts/list", {}),
            ("prompts/get", {"name": "provably_invariant"}),
            ("resources/read", {"uri": "provably://reviewed/specification"}),
            ("resources/read", {"uri": "file:///etc/passwd"}),
            ("bogus", {}),
            ("tools/call", {"name": "provably_check", "arguments": {"mode": "hybrid"}}),
        ]
        data = b"".join(
            json.dumps({"jsonrpc": "2.0", "id": i, "method": m, "params": p}).encode() + b"\n"
            for i, (m, p) in enumerate(requests)
        )
        messages = list(map(parse, self.call("mcp", *self.options, data=data).splitlines()))
        self.assertEqual(len(requests), len(messages))
        self.assertEqual(messages[0]["result"]["protocolVersion"], "2025-06-18")
        self.assertEqual(len(messages[1]["result"]["tools"]), 2)
        self.assertIn("error", messages[2])
        result = messages[3]["result"]
        self.assertTrue(result["isError"])
        self.assertEqual(result["structuredContent"]["guard"]["status"], "Changed")
        self.assertIn("provably_repair", str(messages[4]))
        self.assertIn("provably_proof", str(messages[4]))
        self.assertIn("result == x", str(messages[5]))
        self.assertIn("inductive", str(messages[5]))
        self.assertIn("SolverVerified", str(messages[5]))
        self.assertIn("UnconfirmedCandidate", str(messages[5]))
        self.assertIn("result == x", str(messages[6]))
        self.assertIn("error", messages[7])
        self.assertEqual(messages[8]["error"]["code"], -32601)
        self.assertIn("error", messages[9])
        self.assertEqual(len(self.history()), 2)

    def lsp(self, requests, *options):
        def encode(method, params, ident=None):
            message = {"jsonrpc": "2.0", "method": method, "params": params}
            if ident is not None:
                message["id"] = ident
            body = json.dumps(message, ensure_ascii=False).encode()
            return f"Content-Length: {len(body)}\r\n\r\n".encode() + body

        data = b"".join(
            encode(*req)
            for req in [
                ("initialize", {}, 1),
                ("initialized", {}),
                *requests,
                ("shutdown", None, 3),
                ("exit", None),
            ]
        )
        stream = BytesIO(self.call("lsp", *options, data=data))
        messages = []
        while (payload := frame(stream, True)) is not None:
            messages.append(parse(payload))
        self.assertEqual(messages[-1], {"jsonrpc": "2.0", "id": 3, "result": None})
        return messages[:-1]

    def test_mcp_tool_notifications_cannot_execute_the_verifier(self):
        self.call("snapshot", *self.options)
        history = self.history()
        data = b"".join(
            json.dumps(dict(row, jsonrpc="2.0")).encode() + b"\n"
            for row in [
                {"id": 0, "method": "initialize", "params": {"protocolVersion": "2025-11-25"}},
                {"method": "tools/call", "params": {"name": "provably_check"}},
                {"id": None, "method": "tools/call", "params": {"name": "provably_regressions"}},
                {"id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18"}},
            ]
        )
        init, malformed, duplicate = map(
            parse, self.call("mcp", *self.options, data=data).splitlines()
        )
        self.assertIn("result", init)
        self.assertEqual(malformed["error"]["code"], -32600)
        self.assertIn("already initialized", duplicate["error"]["message"])
        self.assertEqual(history, self.history())

    def test_lsp_workspace_publishes_each_open_document_and_hides_stale_results(self):
        self.row["function"] = "book::lib::book::reserve"
        self.row["level"] = "L4"
        self.row["specification"]["invariants"] = ["Book: self.used <= self.capacity"]
        helper = self.root / "jobs.rs"
        helper.write_text("\ufeff// à😊y\n")
        missing = dict(
            deepcopy(self.row),
            function="book::lib::book::jobs::next",
            status="Unknown",
            code="PV0002",
            provenance="Unknown",
            level=None,
            span=dict(self.row["span"], file=str(helper)),
        )
        self.report["results"].append(missing)
        self.write_report(1)
        active = {"uri": self.path.as_uri(), "version": 11}
        other = {"uri": helper.as_uri(), "version": 29}
        methods = [
            ("textDocument/didOpen", {"textDocument": dict(active, text=self.path.read_text())}),
            (
                "textDocument/didOpen",
                {"textDocument": dict(other, text=helper.read_text(encoding="utf-8-sig"))},
            ),
            ("provably/check", {"textDocument": active}, 2),
            (
                "textDocument/didChange",
                {"textDocument": dict(other, version=30), "contentChanges": [{"text": "unsaved"}]},
            ),
            ("provably/check", {"textDocument": active}, 4),
            (
                "textDocument/didChange",
                {"textDocument": other, "contentChanges": [{"text": "obsolete"}]},
                5,
            ),
        ]
        messages = self.lsp(methods, "--workspace")
        _, report, jobs, check, clear_a, clear_b, clear_c, dirty, refused, stale = messages
        local = report["params"]
        self.assertEqual(local["version"], 11)
        self.assertIn("Type invariants", local["diagnostics"][0]["message"])
        self.assertIn("jobs.rs:1 PV0002", local["diagnostics"][1]["message"])
        self.assertEqual(jobs["params"]["uri"], helper.as_uri())
        self.assertEqual(jobs["params"]["version"], 29)
        issue = jobs["params"]["diagnostics"][0]
        self.assertEqual(issue["code"], "PV0002")
        self.assertEqual(issue["range"]["start"], {"line": 0, "character": 4})
        self.assertFalse(check["result"]["proven"])
        for notice in [clear_a, clear_b, clear_c]:
            self.assertFalse(notice["params"]["diagnostics"])
        self.assertIn("save all open Rust documents", str(dirty))
        self.assertFalse(refused["result"]["proven"])
        self.assertIn("stale document version", str(stale))
        self.assertEqual(len(self.history()), 1)

    def test_lsp_never_reinterprets_a_rust_comment_as_a_new_line(self):
        text = "// next\nfn wrong() {}\n"
        doc = {"uri": self.path.as_uri(), "version": 1}
        requests = [
            ("textDocument/didOpen", {"textDocument": dict(doc, text=text)}),
            ("provably/check", {"textDocument": doc}, 2),
        ]
        self.path.write_bytes(text.replace("next\n", "next\r").encode())
        rejected = self.lsp(requests)[-1]["result"]
        self.assertFalse(rejected["proven"])
        self.assertIn("LF or CRLF", rejected["error"])
        self.assertFalse((self.root / "invoked.json").exists())
        for ending in ["\n", "\r\n"]:
            self.path.write_bytes(text.replace("\n", ending).encode("utf-8-sig"))
            self.assertTrue(self.lsp(requests)[-1]["result"]["proven"])

    def test_lsp_duplicate_open_cannot_replace_an_unsaved_newer_version(self):
        first = {"uri": self.path.as_uri(), "version": 1, "text": self.path.read_text()}
        second = {"uri": first["uri"], "version": 2}
        messages = self.lsp([
            ("textDocument/didOpen", {"textDocument": first}),
            ("textDocument/didChange", {"textDocument": second, "contentChanges": [{"text": "edit"}]}),
            ("textDocument/didOpen", {"textDocument": first}),
            ("provably/check", {"textDocument": first}, 2),
            ("provably/check", {"textDocument": second}, 4),
        ])
        self.assertIn("error", next(m for m in messages if m.get("id") == 2))
        self.assertFalse(next(m for m in messages if m.get("id") == 4)["result"]["proven"])
        self.assertFalse((self.root / "invoked.json").exists())

    def test_lsp_utf16_and_edit_invalidation(self):
        self.row.update(CANDIDATE, counterexample={"x": "15"})
        self.write_report(1)
        doc = {"uri": self.path.as_uri()}
        item = dict(doc, version=1, text=self.path.read_text())
        init, saved, cleared, dirty, response = self.lsp(
            [
                ("textDocument/didOpen", {"textDocument": item}),
                ("textDocument/didSave", {"textDocument": doc}),
                (
                    "textDocument/didChange",
                    {"textDocument": dict(doc, version=2), "contentChanges": [{"text": "new"}]},
                ),
                ("provably/check", {"textDocument": doc}, 2),
            ]
        )
        self.assertEqual(init["result"]["capabilities"]["positionEncoding"], "utf-16")
        issue = saved["params"]["diagnostics"][0]
        self.assertEqual(issue["range"]["start"], {"line": 0, "character": 4})
        self.assertEqual(issue["range"]["end"], {"line": 0, "character": 6})
        self.assertIn("Candidate", issue["message"])
        self.assertIn("UnconfirmedCandidate", issue["message"])
        self.assertNotIn("Replayed", issue["message"])
        self.assertEqual(cleared["params"]["diagnostics"], [])
        self.assertEqual(cleared["params"]["version"], 2)
        self.assertIn("save this buffer", dirty["params"]["diagnostics"][0]["message"])
        self.assertFalse(response["result"]["proven"])

    def test_lsp_rejects_nonlocal_uris_without_running_tools(self):
        doc = {"uri": "file://example.org/etc/test.rs"}
        _, error = self.lsp(
            [
                ("textDocument/didOpen", {"textDocument": dict(doc, version=1, text="")}),
                ("textDocument/didSave", {"textDocument": doc}),
            ]
        )
        self.assertIn("local file URI", str(error))
        self.assertFalse((self.root / "invoked.json").exists())

    def test_lsp_requires_absolute_explicit_tool(self):
        self.call("lsp", "--verifier", "./cargo-provably", expected=2)
        self.assertFalse((self.root / "invoked.json").exists())

    def test_lsp_frame_errors(self):
        for data in [
            b"Content-Length: 7\r\n\r\nshort",
            b"Content-Length: 1\r\nContent-length: 1\r\n\r\nx",
            b"Content-Length: -1\r\n\r\n",
        ]:
            with self.assertRaises(Error):
                frame(BytesIO(data), True)


if __name__ == "__main__":
    unittest.main()
