"""Fast unit checks for the independent oracles. No compiler or solver needed."""

import json
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
sys.path.insert(0, str(Path(__file__).resolve().parent))

from compare import check_replay, model_inputs, unique_result
from logic import evaluate
from mir import cast, execute, prefixes, rvalue
from reports import ROOT, check_row, read_report, same_trace
from spec import Parser, cases

HERE = Path(__file__).resolve().parent


class ReportTests(unittest.TestCase):
    def test_requested_scope_and_duplicate_json(self):
        path = HERE / "originals.rs"
        rows = [{"function": "route", "status": "Proven"}]
        coverage = dict(target=str(path.relative_to(ROOT)), target_triple="x86_64-unknown-linux-gnu",
                        features=[], pointer_width=64, discovered=1, annotated=1, checked=1, proven=1, omitted=[])

        def parse(**changes):
            text = json.dumps(dict(schema_version=1, results=rows, coverage=[dict(coverage, **changes)]))
            return read_report(text, path, ["route"])

        self.assertEqual(parse(), rows)
        for field, wrong in (("target", "mutants.rs"), ("pointer_width", 32), ("target_triple", "other"),
                             ("features", ["extra"]), ("proven", True)):
            with self.subTest(field=field), self.assertRaisesRegex(AssertionError, "coverage"):
                parse(**{field: wrong})
        with self.assertRaisesRegex(AssertionError, "duplicate JSON field"):
            read_report('{"results": [], "results": []}', path, [])
        self.assertFalse(same_trace({"result": {"Int": 1}}, {"result": {"Int": True}}))

    def test_rejection_dependency_and_source(self):
        path = HERE / "unsupported.rs"
        deps = ["::core::num::<impl u8>::wrapping_add"]
        span = dict(file=str(path.relative_to(ROOT)), line=2, column=1, end_line=2, end_column=25)
        spec = dict(signature='fn wrap(n: Int("u8")) -> Int("u8") [pointer width 64]',
                    requires=[], assumes=[], ensures=["result == n"], loop_invariants=[], decreases=[],
                    invariants=[], types={}, signed=False)
        row = dict(function="wrap", backend="z3", mode="fast", cached=False, status="Blocked",
                   code="PV0004", level=None, provenance="Blocked", obligations=0, exit_invariant_goals=0,
                   replay=None, counterexample=None, artifact=None, dependencies=deps, assumptions=[],
                   specification=spec, span=span)
        check_row(row, path, "z3", "Blocked", deps)
        for change in (dict(dependencies=[]), dict(span=dict(span, line=7)), dict(assumptions=["false"]),
                       dict(counterexample={"n": "0"}), dict(provenance="KernelChecked")):
            with self.subTest(change=change), self.assertRaises(AssertionError):
                check_row(dict(row, **change), path, "z3", "Blocked", deps)

    def test_replay_inputs_and_outputs(self):
        fixtures = {c.name: c for c in cases(HERE / "mutants.rs")}
        case = fixtures["route"]
        args = model_inputs(case, {"n": "1", "up": "true"})
        for model in (dict(n="1", up="true", extra="0"), dict(n="01", up="true")):
            with self.subTest(model=model), self.assertRaisesRegex(AssertionError, "model"):
                model_inputs(case, model)
        replay = dict(arguments=["1u8", "true"], outcome="value", value="0u8", z3_unique_result="2u8")
        check_replay(case, args, 0, replay)
        for change in (dict(arguments=["true", "1u8"]), dict(outcome="panic"), dict(value="1u8"),
                       dict(z3_unique_result="1u8"), dict(z3_unique_result=None)):
            with self.subTest(change=change), self.assertRaisesRegex(AssertionError, "replay"):
                check_replay(case, args, 0, dict(replay, **change))
        self.assertEqual(unique_result(fixtures["wide"], (1,)), f"{(1 << 128) - 2}u128")
        self.assertEqual(unique_result(fixtures["guarded"], (0,)), "false")
        self.assertIsNone(unique_result(fixtures["rescale"], (43,)))
        panic = dict(arguments=["-128i8"], outcome="panic", value=None)
        check_replay(fixtures["magnitude"], (-128,), None, panic)
        with self.assertRaisesRegex(AssertionError, "replay expectation"):
            check_replay(fixtures["magnitude"], (-128,), None, dict(panic, z3_unique_result="128i8"))


class LogicTests(unittest.TestCase):
    def test_non_euclidean_division_and_totalization(self):
        for x, y, q, r in [
            (7, 3, 2, 1), (-7, 3, -2, -1), (7, -3, -2, 1), (-7, -3, 2, -1),
            (-128, -1, 128, 0), (-3, 0, 0, -3), ((1 << 150) + 7, 2, (1 << 149) + 3, 1),
        ]:
            for op, expect in (("Div", q), ("Rem", r)):
                expr = {"Binary": [op, {"Var": 0}, {"Var": 1}]}
                self.assertEqual(evaluate(expr, [x, y]), expect)

    def test_sorts_including_unselected_arms(self):
        self.assertIs(evaluate({"Not": {"Var": 0}}, [False]), True)
        for expr in [{"Var": -1}, {"Int": False}, {"Binary": ["Eq", {"Var": 0}, {"Int": 1}]},
                     {"Ite": [{"Bool": True}, {"Int": 3}, {"Bool": False}]}]:
            with self.assertRaises(ValueError):
                evaluate(expr, [True])

    def test_signedness_and_old_values(self):
        text = "old(n) - 5 == 0 && math_sub(n, 5) == -3 && nat_sub(n, 5) == 0"
        for signed in (False, True):
            pred = Parser(text, {"n": int}, signed).predicate()
            self.assertIs(pred.value({"n": 2}, []), not signed)
        functions = {c.name: c for c in cases(HERE / "originals.rs")}
        self.assertTrue(functions["decode"].signed)  # signed result, unsigned input
        self.assertFalse(functions["discount"].signed)

    def test_definedness(self):
        for text, guarded in [
            ("x == 0 || 5 % x > 0", True), ("x != 0 && 5 / x > 0", True),
            ("if x == 0 { true } else { 12 / x == 1 }", True), ("12 / x > 0", False),
        ]:
            guards = []
            Parser(text, {"x": int}, True).predicate().value({"x": 0}, guards)
            self.assertEqual(guards, [guarded])
        for text in ["true || 1", "x + true == 1", "if true { 1 } else { false } == 1",
                     "old(result) == x", "x == missing", "x == 0 trailing"]:
            with self.assertRaises(AssertionError):
                Parser(text, {"x": int, "result": int}, True).predicate()


class MachineTests(unittest.TestCase):
    def test_checked_arithmetic(self):
        ty = {"Int": "i8"}
        args = [{"Copy": {"local": i, "projection": []}} for i in (0, 1)]
        for op, x, y, expected in [
            ("AddWithOverflow", 127, 1, ((-128, True), False)),
            ("SubWithOverflow", -128, 1, ((127, True), False)),
            ("MulWithOverflow", -4, 6, ((-24, False), True)),
            ("Div", -7, 2, (-3, True)), ("Rem", -7, 2, (-1, True)), ("Shr", -7, 1, (-4, True)),
        ]:
            self.assertEqual(rvalue([ty, ty], [x, y], {"Binary": [op, *args]}), expected)
        self.assertEqual(cast(-1, "u128"), (1 << 128) - 1)
        self.assertEqual(cast(255, "i8"), -1)

    def test_signed_switch_and_joins(self):
        ty = {"Int": "i8"}
        src = {"Copy": {"local": 1, "projection": []}}
        blocks = [{"assigns": [], "span": {"line": 1}, "term": {"Switch": [src, [["255", 1]], 2]}}]
        for text in ("11", "22"):
            assignment = {"dest": {"local": 0, "projection": []}, "value": {"Use": {"Const": [text, ty]}}}
            blocks.append({"assigns": [assignment], "term": {"Goto": 3}})
        blocks.append({"assigns": [], "term": "Return"})
        body = {"locals": [ty, ty], "blocks": blocks}
        self.assertEqual(execute(body, [-1]).result, 11)
        self.assertEqual(execute(body, [-128]).result, 22)
        self.assertEqual({p for p, _ in prefixes(body) if p[-1] == 3}, {(0, 1, 3), (0, 2, 3)})
        blocks[1]["term"] = {"Goto": 0}
        with self.assertRaises(AssertionError):
            list(prefixes(body))


if __name__ == "__main__":
    unittest.main()
