"""Fault injection against real uncached traces. No production files are edited."""

from copy import deepcopy
from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
sys.path.insert(0, str(Path(__file__).resolve().parent))
import mir
import study
import tracecheck
from reference import concrete, inputs


class DetectFaults(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.rows = study.suite("z3")
        cls.bodies = {name: row["trace"]["body"] for name, row in cls.rows.items() if row.get("trace")}

    def altered(self, name):
        row = deepcopy(self.rows[name])
        self.paths = set()
        for x in inputs(name):
            mir.execute(self.bodies, name, x, self.paths)
        return row, row["trace"]

    def rejects(self, row, pattern):
        with self.assertRaisesRegex(AssertionError, pattern):
            tracecheck.check(row, self.paths)

    def test_missing_second_precondition(self):
        row, t = self.altered("bad_call")
        for stage in ("problem", "normalized"):
            del t[stage]["goals"][1]
        del t["paths"][1]
        t["returns"][0]["first_goal"] -= 1
        row["obligations"] -= 1
        self.rejects(row, "obligation count")

    def test_normalized_second_call_loses_result(self):
        row, t = self.altered("chain")
        t["normalized"]["goals"][2]["facts"][-1] = {"Bool": True}
        self.rejects(row, "second_post")

    def test_stale_poststate_link(self):
        row, t = self.altered("twice")
        # Incorrectly substitute the original input for the first poststate.
        t["problem"]["goals"][0]["facts"][1] = {"Binary": ["Eq", {"Var": 3}, {"Var": 0}]}
        self.rejects(row, "second_post")

    def test_collapsed_call_results(self):
        row, t = self.altered("chain")
        t["returns"][0]["result"] = {"Var": 3}
        self.rejects(row, "result")

    def test_swapped_branch_loan(self):
        row, t = self.altered("route")
        t["returns"][0]["poststate"][0][1] = {"Var": 1}
        self.rejects(row, "a1")

    def test_missing_exit(self):
        row, t = self.altered("permit")
        del t["returns"][1]
        self.rejects(row, "return count")

    def test_wrong_captured_index(self):
        row, t = self.altered("captured")
        t["returns"][0]["result"] = {"Var": 3}
        self.rejects(row, "other")

    def test_back_edge_replaced_by_duplicate(self):
        row, t = self.altered("mark")
        t["paths"][8:12] = t["paths"][4:8]
        self.rejects(row, "proof paths")

    def test_forgotten_initiation(self):
        row, t = self.altered("bad_start")
        t["problem"]["goals"][1]["claim"] = {"Bool": True}
        self.rejects(row, "initial_flag")

    def test_temporary_used_at_cut(self):
        row, t = self.altered("mark")
        t["problem"]["goals"][-1]["claim"] = {"Var": 3}
        self.rejects(row, "stale loop temporary")

    def test_hidden_set_mutation(self):
        row, t = self.altered("flush")
        t["returns"][0]["poststate"][0][1] = {"Var": 0}
        self.rejects(row, "has_false")

    def test_missing_generic_instance(self):
        rows = self.rows.copy()
        del rows["lesser::<i8>"]
        with self.assertRaisesRegex(AssertionError, "instance coverage"):
            study.check_rows(rows, "z3")

    def test_fringe_detects_missing_lower_bound(self):
        row, t = self.altered("signed")
        t["problem"]["preconditions"][0] = {"Binary": ["Le", {"Var": 0}, {"Int": 127}]}
        self.rejects(row, "x_range")

    def test_blocked_caller_mislabeled_proven(self):
        rows = self.rows.copy()
        rows["two"] = dict(rows["two"], status="Proven")
        with self.assertRaisesRegex(AssertionError, "status"):
            study.check_rows(rows, "z3")

    def test_equal_contents_do_not_hide_identity_error(self):
        bodies = deepcopy(self.bodies)
        bodies["route"]["blocks"][1]["assigns"][0]["value"]["Ref"][0]["local"] = 2
        x = (False, False, True, True)
        expected, calls = concrete("route", x)
        actual, events = mir.execute(bodies, "route", x, set())
        self.assertEqual(actual, expected)
        self.assertNotEqual(events, calls)
        self.assertEqual((events[0][2], calls[0][2]), (1, 0))


if __name__ == "__main__":
    unittest.main()
