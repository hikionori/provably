"""Negative controls for the adapter. All inputs here are local, synthetic fixtures."""

import copy
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
from common import fingerprint, read, save, setup
from compare import (
    SIGNED,
    captured,
    inputs,
    metadata,
    report,
    signed_tables,
    validate,
    witness,
)
from controls import reproduction_witness, trial_oracle
from locations import locations
from run import Run


def proof():
    spec = dict(assumes=[], decreases=[], invariants=[], loop_invariants=[], types={},
                requires=[], ensures=["result == x"], signature='fn f(x: Int("i8")) -> Int("i8")')
    return dict(function="f", status="Proven", code="PV0000", backend="antt", mode="strict",
                provenance="KernelChecked", message="checked", specification=spec, span={"file": "f.rs"},
                artifact=None, obligations=1, cached=False, level="L3", counterexample=None,
                replay=None, assumptions=[], dependencies=[])


def disproof():
    span = {"file": "f.rs"}
    return dict(proof(), status="Disproven", code="PV0001", level=None,
                provenance="ConcreteCounterexample", counterexample={"x": "-4", "y": "4"},
                open_goals=[{"index": 0, "span": span}],
                replay=dict(outcome="value", arguments=["-4i8", "4i8"], value="-1i8",
                            z3_unique_result="2i8"))


class ReportControls(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.path = Path(tmp.name) / "result.json"

    def test_match_postcondition_and_body_to_generated_function(self):
        text = "pub fn f(x: i8) -> i8 { x }\npub fn f_edit(x: i8) -> i8 { 0 }"
        rows = [proof(), dict(disproof(), function="f_edit")]
        for n, row in enumerate(rows, 1):
            row.update(exit_invariant_goals=0)
            row["span"].update(line=n, end_line=n)
        goal = rows[1]["open_goals"][0]
        goal.update(kind="bb0 ensures #1 (result == x)", span=rows[1]["span"].copy())
        self.assertEqual(set(locations(text, "f.rs", rows, "antt")), {"f", "f_edit"})
        for edit in (
            lambda r: r[0]["span"].update(line=2, end_line=2),
            lambda r: r[0].update(exit_invariant_goals=1),
            lambda r: r[1]["open_goals"][0].update(kind="bb0 ensures #1 (result == 0)"),
            lambda r: r[1]["open_goals"][0]["span"].update(line=1),
            lambda r: r[1]["open_goals"][0].update(index=True),
            lambda r: r[1]["open_goals"].clear(),
        ):
            altered = copy.deepcopy(rows)
            edit(altered)
            with self.assertRaises(ValueError):
                locations(text, "f.rs", altered, "antt")

    def test_reject_duplicate_json_keys(self):
        self.path.write_text('{"status": "InternalError", "status": "Proven"}')
        with self.assertRaisesRegex(ValueError, "duplicate"):
            read(self.path)

    def test_coverage_and_exits(self):
        cov = dict(target="f.rs", target_triple="x86_64-unknown-linux-gnu", features=[], pointer_width=64,
                   checked=1, annotated=1, discovered=1, omitted=[], proven=1)

        def check(rows, rc=0, **changes):
            save(self.path, dict(schema_version=1, results=rows, coverage=[dict(cov, **changes)]))
            return report(self.path, rc, "antt", "f.rs", {"f": "Proven"})

        self.assertEqual(check([proof()]), {"f": proof()})
        for rows in ([], [proof(), proof()], [dict(proof(), function="g")]):
            with self.subTest(rows=rows), self.assertRaises(ValueError):
                check(rows)
        for change in (dict(rc=1), dict(rc=2), dict(pointer_width=32), dict(discovered=2),
                       dict(features=["test"]), dict(omitted=["f"]), dict(target="other.rs")):
            with self.subTest(change=change), self.assertRaises(ValueError):
                check([proof()], **change)

    def test_closed_strict_proofs(self):
        validate(proof(), "antt", "f.rs", "Proven")
        for field, wrong in (("backend", "z3"), ("cached", True), ("level", "L2"),
                             ("status", "Unknown"), ("code", "PV0002"), ("mode", "hybrid"),
                             ("provenance", "SolverVerified"), ("obligations", 0), ("screening", {}),
                             ("open_goals", [1]), ("counterexample", {}), ("assumptions", ["x > 0"]),
                             ("dependencies", ["helper"]), ("artifact", "old"), ("evidence_level", "L5")):
            with self.subTest(field=field), self.assertRaises(ValueError):
                validate({**proof(), field: wrong}, "antt", "f.rs", "Proven")
        fast = dict(proof(), mode="fast", backend="z3", provenance="SolverVerified")
        validate(fast, "z3", "f.rs", "Proven")
        with self.assertRaises(ValueError):
            validate(dict(fast, provenance="KernelChecked"), "z3", "f.rs", "Proven")

    def test_historical_context_is_keyed_by_function(self):
        a, b = metadata(proof()), metadata(dict(proof(), obligations=2))
        self.assertNotEqual(fingerprint({"a": a, "b": b}), fingerprint({"a": b, "b": a}))
        before = copy.deepcopy(a)
        a["specification"]["ensures"][0] = "true"
        self.assertNotEqual(fingerprint(a), fingerprint(before))

    def test_mutant_requires_real_disproof(self):
        row = disproof()
        validate(row, "antt", "f.rs", "Disproven")
        for change in (dict(status="Proven"), dict(status="InternalError"), dict(status="Unknown"),
                       dict(provenance="UnconfirmedCandidate"), dict(open_goals=[]), dict(replay=None),
                       dict(open_goals=[{"index": 1, "span": {"file": "f.rs"}}]), dict(counterexample={})):
            with self.subTest(change=change), self.assertRaises(ValueError):
                validate(dict(row, **change), "antt", "f.rs", "Disproven")

    def test_signed_byte_replay(self):
        compiled = bytearray(162)
        compiled[8], compiled[81 + 8] = 2, 255
        expected, actual = signed_tables(compiled, "0000")

        def check(row):
            return witness(row, (SIGNED, SIGNED), expected, actual, "i8", "i8")

        self.assertEqual(check(disproof()), "-4,4,2,-1")
        for change in (dict(arguments=["4i8", "-4i8"]), dict(outcome="panic"), dict(value="255i8"),
                       dict(z3_unique_result=None), dict(z3_unique_result="3i8")):
            with self.subTest(change=change), self.assertRaises(ValueError):
                check(dict(disproof(), replay=dict(disproof()["replay"], **change)))
        for model in ({"x": "-4", "y": "5"}, {"x": "0", "y": "0"}, {"x": "-04", "y": "4"},
                      {"x": "1", "y": "1", "z": "1"}):
            with self.subTest(model=model), self.assertRaises(ValueError):
                check(dict(disproof(), counterexample=model))
        with self.assertRaises(ValueError):
            signed_tables(compiled[:-1], "0000")

    def test_reduction_domain_and_boundary(self):
        src = ("#[provably::requires(y < 127)] "
               "#[provably::ensures(result == (if x > 1 { y } else { 2 }) + 1)] "
               "pub fn example(x: i8, y: i8) -> i8 { 1 + if x <= 0 { 2 } else { y } }")
        domains, expected = trial_oracle(src)
        self.assertEqual(len(expected), 65280)
        for x, value in ((1, 3), (2, -127)):
            _, i = inputs(dict(x=str(x), y="-128"), domains)
            self.assertEqual(expected[i], value)
        with self.assertRaises(ValueError):
            inputs(dict(x="0", y="127"), domains)

    def test_array_candidate_is_not_a_confirmed_replay(self):
        data = bytearray(512 + 4 * 65536)
        row = dict(function="store_wrong", counterexample={"p[0]": "0", "p[1]": "0", "i": "1"})
        data[514:516] = bytes([7, 0])
        self.assertIn("required=[0, 7] returned=[7, 0]", reproduction_witness(row, data))
        data[514:516] = bytes([0, 7])
        with self.assertRaises(ValueError):
            reproduction_witness(row, data)
        row["counterexample"]["i"] = "2"
        with self.assertRaises(ValueError):
            reproduction_witness(row, data)


class CargoControls(unittest.TestCase):
    def test_absolute_plugin_and_unchanged_input(self):
        with tempfile.TemporaryDirectory(prefix="primary with spaces ") as tmp, patch.dict(os.environ):
            root = Path(tmp)
            ctx = Run(root, root, root, root / "private", 1)
            home = root / "stale"
            for folder in (ctx.cli.parent, ctx.tmp, home / "bin", root / "receipts"):
                folder.mkdir(parents=True)

            def script(path, body):
                path.write_text("#!/bin/sh\n" + body + "\n")
                path.chmod(0o700)

            script(home / "bin/cargo", "echo delegated")
            script(home / "bin/cargo-provably", "echo stale")
            script(ctx.cli, "echo pinned")
            os.environ.update(CARGO_HOME=str(home), PATH=f"{home}/bin:{os.environ['PATH']}")
            setup(ctx.subject, ctx.tmp, root / "receipts")
            self.assertEqual(subprocess.check_output(["cargo", "-V"]), b"delegated\n")
            src = root / "f.rs"
            src.write_text("fn f() {}")
            cmd = ["cargo", "provably", "check", src.name, "--backend", "antt", "--format", "json"]
            raw = root / "f.json"
            raw.write_bytes(subprocess.check_output(cmd, cwd=root))
            self.assertEqual(raw.read_text(), "pinned\n")
            src.write_text("fn g() {}")
            with self.assertRaisesRegex(ValueError, "changed"):
                captured(ctx, raw, src, "antt", {}, [])
            raw.write_text("rewritten")
            with self.assertRaisesRegex(ValueError, "report changed"):
                captured(ctx, raw, src, "antt", {}, [])


if __name__ == "__main__":
    unittest.main()
