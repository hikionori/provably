"""Fast unit checks for the independent oracles. No compiler or solver needed."""

import sys
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE.parent)]

from logic import evaluate
from mir import cast, execute, prefixes, rvalue
from spec import Parser, cases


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
