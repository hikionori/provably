"""Pure comparison controls. No installed verifier or external checkout needed."""

import json
import os
import subprocess
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
from frozen import parse_json
from compare import (changes, equal_rows, evidence_totals, expected_selection, indexed,
                     read_records, selection_transcript)
from candidates import dispatch, ownership, sequence
from witnesses import (check_candidates, check_compact_reports, indexed_reports,
                       match_receipts, receipt_reports, validate_result)
from run import environment


class NegativeControls(unittest.TestCase):
    def states(self, antt, z3):
        return {("g", "f", "antt"): antt, ("g", "f", "z3"): z3}

    def test_only_reviewed_changes(self):
        for before, after in (
            (("InternalError", "Disproven"), ("Disproven", "Disproven")),
            (("InternalError", "Unknown"), ("Unknown", "Unknown")),
            (("Unknown", "Proven"), ("Proven", "Proven")),
        ):
            self.assertEqual(len(changes(self.states(*before), self.states(*after))), 1)

    def test_incomplete_or_inflated_evidence_totals_are_rejected(self):
        # Compact synthetic observations split across two groups.
        first = dict(cli_reports=188, state_candidates_confirmed=14, replays_checked=718,
                     paired_candidates_confirmed=92, dispatch_candidates_confirmed=34,
                     candidates_in_native_table=16, candidates_confirmed=26,
                     verdict_changes=[dict(backend="antt", before="Unknown", after="Proven")] * 25)
        second = dict(cli_reports=6, replays_checked=16, clause_candidates_checked=16,
                      transcript_verdicts=126, candidates_in_native_ranges=26,
                      verdict_changes=[dict(backend="antt", before="InternalError", after=state)
                                       for state in ["Disproven"] * 4 + ["Unknown"] * 5])
        totals = evidence_totals({"a": first, "b": second})
        self.assertEqual(totals["replays_checked"], 734)
        for key in totals:
            with self.subTest(key=key), self.assertRaises(ValueError):
                evidence_totals({"a": first, "b": second, "extra": {key: 1, "verdict_changes": []}})
        with self.assertRaisesRegex(ValueError, "verdict changes"):
            evidence_totals({"a": first, "b": dict(second, verdict_changes=[])})

    def test_lost_proof_replay_or_control(self):
        for before, after in (
            (("InternalError", "Disproven"), ("Unknown", "Disproven")),
            (("InternalError", "Unknown"), ("InternalError", "Unknown")),
            (("Disproven", "Disproven"), ("Proven", "Disproven")),
            (("Unknown", "Unknown"), ("Proven", "Unknown")),
            (("Unsupported", "Unsupported"), ("Proven", "Unsupported")),
            (("Blocked", "Blocked"), ("Blocked", "Proven")),
            (("Proven", "Proven"), ("Unknown", "Proven")),
            (("Unknown", "Proven"), ("Unknown", "Proven")),
        ):
            with self.subTest(before=before, after=after), self.assertRaises(ValueError):
                changes(self.states(*before), self.states(*after))

    def test_row_identity_and_oracle(self):
        expected = {("original",): {"calls": 3}, ("mutant",): {"calls": 3}}
        for rows in [{("original",): {"calls": 3}},
                     {("other",): {"calls": 3}, ("mutant",): {"calls": 3}},
                     {**expected, ("mutant",): {"calls": 2}}]:
            with self.assertRaises(ValueError):
                equal_rows(expected, rows, "oracle")

    def test_duplicate_rows_and_headers(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "test.csv"
            for data in ("case,n\na,3\na,3\n", "case,n,n\na,1,3\n", "case,n\na\n", "case,n\n"):
                path.write_text(data)
                with self.subTest(data=data), self.assertRaises(ValueError):
                    indexed(path, "case")

    def test_duplicate_json_fields(self):
        with self.assertRaises(ValueError):
            parse_json('{"results":[{"status":"InternalError","status":"Proven"}]}')

    def test_missing_or_wrong_pointer_candidate(self):
        header = ("target\tfunction\tfailing_inputs\tantt_status\tantt_code\tantt_candidate_x"
                  "\tz3_status\tz3_code\tz3_candidate_x\n")
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for x in ("-", "3"):
                (root / "results.tsv").write_text(
                    header + f"i686\tf\t1,2\tUnknown\tPV0002\t{x}\tUnknown\tPV0002\t2\n")
                with self.assertRaises(ValueError):
                    read_records(root, "pointers")

    def test_raw_report(self):
        row = dict(status="Disproven", code="PV0001", cached=False, backend="antt",
                   mode="strict", provenance="ConcreteCounterexample", artifact=None, level=None, assumptions=[],
                   specification=dict(assumes=[], requires=[], ensures=["result == x"],
                                      signature='fn f(x: Int("u8")) -> Int("u8")'),
                   counterexample={"x": "5"}, open_goals=[{"index": 0}], obligations=1,
                   replay=dict(arguments=["5u8"], outcome="value", value="6u8", z3_unique_result="5u8"))
        key = ("g", "f", "antt")
        validate_result(key, row, "Disproven", "arithmetic", False)
        for edit in (dict(replay=None), dict(counterexample={"x": "6"}), dict(backend="z3"),
                     dict(cached=True), dict(code="PV0005"), dict(open_goals=[]),
                     dict(replay={**row["replay"], "value": "6u16"}),
                     dict(obligations=0), dict(specification={**row["specification"], "assumes": ["false"]}),
                     dict(mode="hybrid"), dict(provenance="SolverVerified"), dict(level="L3"),
                     dict(open_goals=[{"index": False}]), dict(open_goals=[{"index": 0}] * 2)):
            bad = {**row, **edit}
            with self.subTest(edit=edit), self.assertRaises(ValueError):
                validate_result(key, bad, "Disproven", "arithmetic", False)

    def test_refusal_requires_a_real_open_goal_and_candidate(self):
        key = ("cases.rs", "point_array_wrong", "antt")
        row = dict(status="Unknown", code="PV0002", cached=False, backend="antt",
                   mode="strict", provenance="UnconfirmedCandidate", artifact=None, level=None, assumptions=[],
                   specification=dict(assumes=[], requires=[], ensures=["result == i"]), counterexample={"i": "0"},
                   open_goals=[{"index": 0}], obligations=1, replay=None,
                   message="replay unavailable · no confirmed counterexample")
        validate_result(key, row, "Unknown", "ownership", False)
        for edit in (dict(counterexample=None), dict(message="timed out"), dict(open_goals=[]),
                     dict(provenance="ConcreteCounterexample")):
            with self.subTest(edit=edit), self.assertRaises(ValueError):
                validate_result(key, {**row, **edit}, "Unknown", "ownership", False)

    def test_proof_requires_matching_evidence_and_assumptions(self):
        row = dict(status="Proven", code="PV0000", cached=False, backend="antt", level="L3", artifact=None,
                   mode="strict", provenance="KernelChecked", assumptions=[], obligations=1,
                   specification=dict(assumes=[], requires=[], ensures=["result == x"]),
                   counterexample=None, replay=None)
        key = "", "f", "antt"
        validate_result(key, row, "Proven", "arithmetic", False)
        for edit in (dict(mode="fast"), dict(provenance="SolverVerified"), dict(assumptions=["false"]),
                     dict(evidence_level="L5"), dict(artifact="unrequested"), dict(screening={}),
                     dict(specification={**row["specification"], "ensures": []})):
            with self.subTest(edit=edit), self.assertRaises(ValueError):
                validate_result(key, {**row, **edit}, "Proven", "arithmetic", False)
        fast = dict(row, backend="z3", mode="fast", provenance="SolverVerified")
        validate_result(("", "f", "z3"), fast, "Proven", "arithmetic", False)

    def test_cross_backend_agreement_cannot_hide_changed_mutant_clause(self):
        rows = []
        states = {}
        for engine, mode, proof in (("z3", "fast", "SolverVerified"), ("antt", "strict", "KernelChecked")):
            functions = []
            for fn in ("f_original", "f_mutant"):
                spec = dict(signature=f"fn {fn}()", requires=[], assumes=[], ensures=["result == 1"])
                functions.append(dict(function=fn, status="Proven", code="PV0000", backend=engine, mode=mode,
                                      provenance=proof, assumptions=[], specification=spec, dependencies=[],
                                      cached=False, artifact=None, level="L3", counterexample=None,
                                      replay=None, obligations=1))
                states["", fn, engine] = "Proven"
            cov = dict(checked=2, discovered=2, annotated=2, proven=2, omitted=[],
                       pointer_width=64, target_triple="x86_64-unknown-linux-gnu")
            rows.append(("", engine, dict(results=functions, coverage=[cov])))
        indexed_reports("arithmetic", None, states, packets=rows)
        for _, _, doc in rows:
            doc["results"][1]["specification"]["ensures"] = ["true"]
        with self.assertRaisesRegex(ValueError, "changed contract"):
            indexed_reports("arithmetic", None, states, packets=rows)

    def test_recurrence_replay_must_match_native_inputs_and_returns(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "results.tsv").write_text(
                "variant\tfunction\tbackend\tstatus\tcode\tlevel\tobligations\tinputs\twitness\treplay\tz3_unique_result\n"
                "off_by_one\tarea_nested\tantt\tDisproven\tPV0001\t\t33\t49\t(1, 2)\t1u8\t2u8\n")
            key = "off_by_one", "area_nested", "antt"
            replay = dict(outcome="value", arguments=["1u8", "2u8"], value="1u8", z3_unique_result="2u8")
            row = dict(code="PV0001", level=None, obligations=33, counterexample={"n": "1", "k": "2"}, replay=replay)
            self.assertEqual(check_compact_reports("recurrences", root, {key: row}), {"replays_checked": 1})
            for edit in (dict(arguments=["2u8", "1u8"]), dict(value="0u8"), dict(z3_unique_result="1u8")):
                with self.subTest(edit=edit), self.assertRaises(ValueError):
                    check_compact_reports("recurrences", root, {key: dict(row, replay={**replay, **edit})})

    def test_selection_requires_a_failing_input_even_if_the_solver_changes_it(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            folder = root / "evidence"
            folder.mkdir()
            (folder / "returns.tsv").write_text(
                "case\tfunction\tcontract\tobserved Rust (inclusive x ranges)\tviolations\n"
                "edit\tstep\tx+1\t0..2=x+1, 3..4=x+2\t2\n")
            transcript = folder / "checks.txt"

            def at(x):
                transcript.write_text('[edit] fixture\nUNPROVED step · PV0002 Unknown\n'
                                      '  candidate {"x": "' + str(x) + '"}\n')
                return selection_transcript(root)

            self.assertEqual(at(3), at(4))
            for x in (2, 5):
                with self.assertRaises(ValueError):
                    at(x)

    def test_human_guidance_must_match_the_frozen_coverage_and_rust_witness(self):
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp) / "evidence"
            folder.mkdir()
            (folder / "returns.tsv").write_text(
                "case\tfunction\tcontract\tobserved Rust (inclusive x ranges)\tviolations\n"
                "edit\tstep\tx+1\t0..2=x+1, 3..4=x+2\t2\n")
            lines = [
                "[edit] CI", "$ cargo provably check --backend z3",
                "PROVED f · 1 obligations · z3 · L3", "UNPROVED step · PV0002 Unknown · f.rs:1:1",
                '  candidate {"x":"3"}', "  step assumptions: x < 5",
                "target · 1 proven of 2 checked · 2 annotated of 6 functions", "exit 1",
            ]
            path = folder / "checks.txt"
            path.write_text("\n".join(lines))
            expected = expected_selection(selection_transcript(folder.parent))
            lines[2] += " · fast · SolverVerified"
            lines[3] += " · fast · UnconfirmedCandidate"
            lines[4] = "  Unconfirmed candidate · x = 4"
            lines[5] = "  step requires · x < 5"
            lines.insert(5, "  The model may describe an abstract path or call. Check the inputs in a Rust test. "
                            "Use --replay only on trusted code.")
            lines.insert(7, "Fast mode trusts Z3 for these proofs. "
                            "Use --mode strict for independently rechecked AnTT evidence.")
            lines.insert(9, "  4 outside selection · use --coverage to list them")
            correct = "\n".join(lines)

            def verify(text):
                path.write_text(text)
                equal_rows(expected, selection_transcript(folder.parent, current=True), "selection")

            verify(correct)
            for old, change in (
                ("x = 4", "x = 2"), ("x = 4", "x = 4, y = 1"),
                ("4 outside", "3 outside"), ("requires ·", "trusted assumptions ·"),
                ("Unconfirmed candidate", "Replayed inputs"), ("trusts Z3", "trusts AnTT"),
            ):
                with self.subTest(change=change), self.assertRaises(ValueError):
                    verify(correct.replace(old, change))

    def test_cargo_workspace_id_must_be_consistent(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            folder = root / "evidence"
            folder.mkdir()
            (folder / "returns.tsv").write_text("case\tfunction\nother\tf\n")

            def transcript(a, b):
                lines = ["[unselected-callee] fixture",
                         f"<workspace>::{a}::board::forward", f"<workspace>::{b}::board::forward"]
                (folder / "checks.txt").write_text("\n".join(lines))
                return selection_transcript(root)

            a, b = "1" * 32, "2" * 32
            self.assertEqual(transcript(a, a), transcript(b, b))
            self.assertEqual(transcript(a, a), transcript(b[:30], b[:30]))
            for x in ("", "abc", b, "x", b + "2"):
                with self.assertRaises(ValueError):
                    transcript(a, x)

    def test_selection_requires_new_mode_and_provenance(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            folder = root / "evidence"
            folder.mkdir()
            (folder / "returns.tsv").write_text("case\tfunction\ncontrol\tf\n")
            path = folder / "checks.txt"
            for line, engine, suffix in (
                ("PROVED f · 1 obligations · antt · L3", "antt", "strict · KernelChecked"),
                ("PROVED f · 1 obligations · z3 (cached) · L3", "z3", "fast · SolverVerified"),
                ("UNPROVED f · PV0002 Unknown · f.rs:1:1", "z3", "fast · UnconfirmedCandidate"),
                ("UNPROVED f · PV0003 Unsupported · f.rs:1:1", "antt", "strict · Unsupported"),
                ("UNPROVED f · PV0004 Blocked · f.rs:1:1", "z3", "fast · Blocked"),
            ):
                baseline = f"[control] CI\n$ cargo provably check --backend {engine}\n{line}"
                path.write_text(baseline)
                expected = selection_transcript(root)
                for bad in ("", " · hybrid · KernelChecked", " · fast · ConcreteCounterexample"):
                    path.write_text(baseline + bad)
                    with self.subTest(line=line, bad=bad), self.assertRaises(ValueError):
                        selection_transcript(root, current=True)
                path.write_text(baseline + " · " + suffix)
                self.assertEqual(selection_transcript(root, current=True), expected)

    def test_candidate_must_satisfy_the_original_domain(self):
        for probe, args in (
            (sequence, ("read_alt", {"a[0]": "1", "a[1]": "2", "i": "2"})),
            (sequence, ("sum_alt", {"a.len": "3"})),
            (sequence, ("fallback_alt", {"a.len": "18", "i": "16"})),
            (sequence, ("clear_len_alt", {"a.len": "0"})),
            (sequence, ("trim_alt", {"a.len": str(2**64 - 1)})),
            (ownership, ("counter_wrong", {"n": "255"})),
            (ownership, ("counter_wrong", {"n": "1u8"})),
            (dispatch, ("generics", "interval_changed", "upper::<u8>",
                        {"x.lo": "1", "x.hi": "0"}, Path("."))),
            (dispatch, ("parametric", "remainder/quotient", "residual::<i8>",
                        {"x": "-128", "y": "-1"}, Path("."))),
        ):
            with self.subTest(probe=probe, args=args), self.assertRaises(ValueError):
                probe(*args)

    def test_partial_model_preserves_length_and_observed_elements(self):
        m = {"a.len": "17", **{f"a[{i}]": str(i) for i in range(16)}}
        source = sequence("trim_alt", m)
        self.assertIn("a.resize(17, 0)", source)
        self.assertIn("13, 14, 15]", source)
        self.assertIn("trim_alt(&mut a)", source)
        self.assertIn("trim(&mut a)", source)

    def test_refusals_need_the_failing_logical_input(self):
        for study, group, fn, model in (
            ("premises", "", "false_hint", {"x": "2"}),
            ("generics", "tick_req", "<u8 as Tick>::tick", {"self": "3"}),
            ("parametric", "stretch/narrow", "<Band as Stretch>::tap", {"x": "99"}),
        ):
            row = {"status": "Unknown", "counterexample": model}
            with self.subTest(study=study), self.assertRaises(ValueError):
                check_candidates(study, Path("."), {(group, fn, "antt"): row})

    def test_abstract_helper_input_must_agree_with_actual_result(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "inputs.csv").write_text(
                "variant,function,args,actual,expected,outside_helper_domain\n"
                "weak,same,0,true,true,0\nweak,same,1,false,true,0\n"
                "narrow,mirror,7,0,0,1\nnarrow,mirror,5,0,0,0\n")
            for group, fn, good, wrong in (("weak", "same", "0", "1"), ("narrow", "mirror", "7", "5")):
                row = {"status": "Unknown", "counterexample": {"x": good}}
                records = {(group, fn, "antt"): row}
                check_candidates("composition", root, records)
                row["counterexample"]["x"] = wrong
                with self.assertRaises(ValueError):
                    check_candidates("composition", root, records)

    def test_cargo_dispatch_ignores_a_stale_plugin(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            subject = root / "chosen subject"
            cargo = root / "stale/bin/cargo"
            selected = subject / "target/release/cargo-provably"
            for path, word in ((cargo, "cargo"), (cargo.with_name("cargo-provably"), "stale"),
                               (selected, "selected")):
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(f'#!/bin/sh\necho {word} "$@"\n')
                path.chmod(0o700)
            with patch.dict(os.environ, PATH=str(cargo.parent), CARGO_HOME=str(root / "stale"),
                            CARGO_BUILD_BUILD_DIR="stale", SUPPLEMENTARY_RECEIPTS="stale"):
                env = environment(subject, root)
                self.assertNotIn("CARGO_BUILD_BUILD_DIR", env)
                self.assertNotIn("SUPPLEMENTARY_RECEIPTS", env)
                for args, expected in ((["provably", "check"], "selected provably check"),
                                       (["build", "--offline"], "cargo build --offline")):
                    out = subprocess.check_output(["cargo", *args], text=True, env=env)
                    self.assertEqual(out.strip(), expected)

    def test_receipts_bind_source_exit_and_raw_bytes(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            study = root / "arithmetic"
            receipts = root / "receipts/arithmetic"
            selected = root / "target/release/cargo-provably"
            for folder in (study, receipts, selected.parent):
                folder.mkdir(parents=True)
            output = dict(schema_version=1, results=[dict(status="Disproven", backend="z3")],
                          coverage=[dict(target="f.rs")])
            selected.write_text("#!/bin/sh\necho '" + json.dumps(output) + "'\nexit 1\n")
            selected.chmod(0o700)
            (study / "f.rs").write_text("fn f() {}")
            env = dict(environment(root, root), SUPPLEMENTARY_RECEIPTS=str(receipts))
            result = subprocess.run(["cargo", "provably", "check", "f.rs", "--backend", "z3", "--format", "json",
                                     "--no-cache"], cwd=study, env=env, capture_output=True)
            self.assertEqual(result.returncode, 1)
            self.assertEqual(json.loads(result.stdout), output)
            raw = study / "z3.json"
            raw.write_bytes(result.stdout)
            packets = receipt_reports("arithmetic", study, env)
            match_receipts("arithmetic", study, packets)
            raw.write_text("{}")
            with self.assertRaisesRegex(ValueError, "differ"):
                match_receipts("arithmetic", study, packets)
            receipt = receipts / "000.json"
            log = json.loads(receipt.read_bytes())
            for patch_data in (dict(before={}), dict(exit_code=0), dict(stdout_sha256="other"),
                               dict(cli="other"), dict(stderr_sha256="wrong")):
                receipt.write_text(json.dumps({**log, **patch_data}))
                with self.subTest(edit=patch_data), self.assertRaises(ValueError):
                    receipt_reports("arithmetic", study, env)


if __name__ == "__main__":
    unittest.main()
