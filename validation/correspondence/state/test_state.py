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

    def test_report_evidence_and_dependencies(self):
        for name, field, wrong in (
            ("chain", "level", "L3"), ("permit", "level", "L4"), ("chain", "dependencies", []),
            ("permit", "mode", "strict"), ("chain", "provenance", "KernelChecked"),
            ("chain", "code", "PV0001"), ("chain", "assumptions", []), ("clear", "cached", True),
            ("chain", "exit_invariant_goals", 1), ("permit", "obligations", True),
            ("mark", "open_goals", {}), ("chain", "screening", {}), ("chain", "evidence_level", "L5"),
            ("bad_call", "provenance", "UnconfirmedCandidate"), ("twice", "provenance", "ConcreteCounterexample"),
            ("direct", "counterexample", {"flags.has_true": "false"}), ("two", "dependencies", []),
        ):
            with self.subTest(name=name, field=field), self.assertRaises(AssertionError):
                row = dict(self.rows[name], **{field: wrong})
                study.check_rows({**self.rows, name: row}, "z3")

    def test_printed_contract_and_source_identity(self):
        for name, field, wrong in (
            ("chain", "requires", ["true"]), ("permit", "assumes", ["false"]),
            ("bad_result", "ensures", ["true"]), ("mark", "loop_invariants", []),
            ("skip", "decreases", ["i"]), ("end::<1>", "ghosts", {"N": "2"}),
            ("direct", "requires", []), ("lesser::<i8>", "signed", False),
            ("lesser::<u8>", "signature", self.rows["lesser::<i8>"]["specification"]["signature"]),
        ):
            row = deepcopy(self.rows[name])
            row["specification"][field] = wrong
            row["assumptions"] = row["specification"]["requires"] + row["specification"]["assumes"]
            with self.subTest(name=name, field=field), self.assertRaises(AssertionError):
                study.check_rows({**self.rows, name: row}, "z3")
        for name in ("chain", "bad_call", "direct"):
            row = dict(self.rows[name], span=self.rows["permit"]["span"])
            with self.subTest(name=name), self.assertRaisesRegex(AssertionError, "source"):
                study.check_rows({**self.rows, name: row}, "z3")

    def test_consistently_misattributed_goal(self):
        for name, index, block, error in (
            ("bad_result", 2, 2, "goal outside function"),
            ("bad_result", 2, 2, "exit source"),
            ("bad_call", 1, 1, "call source"),
            ("bad_start", 1, 1, "loop source"),
        ):
            row = deepcopy(self.rows[name])
            trace = row["trace"]
            wrong = self.rows["permit"]["span"]
            if error == "call source":
                wrong = trace["problem"]["goals"][0]["span"]
            elif error != "goal outside function":
                wrong = trace["body"]["span"]
            row["span"] = row["open_goals"][0]["span"] = wrong
            trace["body"]["blocks"][block]["span"] = wrong
            for stage in ("problem", "normalized"):
                trace[stage]["goals"][index]["span"] = wrong
            with self.subTest(error=error), self.assertRaisesRegex(AssertionError, error):
                study.check_rows({**self.rows, name: row}, "z3")

    def test_printed_goal_clause(self):
        row, trace = self.altered("chain")
        for stage in ("problem", "normalized"):
            trace[stage]["goals"][2]["kind"] = "bb2 ensures #1 (true)"
        self.rejects(row, "kind")

    def test_model_fails_another_branch_only(self):
        row, _ = self.altered("misroute")
        # Same wrong output on the opposite branch. Both branches end at
        # the same source span, so checking the span alone would accept it.
        row["counterexample"] = dict(a="false", b="false", first="false", value="false")
        self.rejects(row, "wrong witness goal")

    def test_replay_attribution(self):
        for name in ("bad_call", "bad_result"):
            row = self.rows[name]
            study.replay(row)
            for change in (dict(arguments=[]), dict(value="invalid"), dict(z3_unique_result="invalid")):
                with self.subTest(name=name, change=change), self.assertRaisesRegex(AssertionError, "replay"):
                    study.replay(dict(row, replay=dict(row["replay"], **change)))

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
