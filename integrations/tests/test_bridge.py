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
from regressions import cargo_path, regression_tests  # noqa: E402
from verification import Error, Verifier, parse, source_path  # noqa: E402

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

    def write_report(self, exit_code=0):
        count = len(self.report["results"])
        coverage = [
            {
                "discovered": count,
                "annotated": count,
                "checked": count,
                "proven": count,
                "omitted": [],
            }
        ]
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

    def test_failures_do_not_block_spec_review_or_permit_approval(self):
        self.row.update(status="Disproven", code="PV0001")
        self.write_report(1)
        self.call("snapshot", *self.options)
        result = parse(self.call("guard", *self.options, expected=1))
        self.assertFalse(result["accepted"])
        self.assertEqual(result["guard"]["status"], "Unchanged")
        self.row.update(status="Proven", code="PV0000")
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
                diff = self.verifier_run().guard(baseline)
                self.assertEqual(diff["status"], "Changed")
                self.assertIn(key, diff["diff"])
                self.row.update(deepcopy(original))
        self.row["assumptions"] = ["unchecked"]
        self.assertEqual(self.verifier_run().guard(baseline)["status"], "Changed")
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

    def test_path_and_change_checks(self):
        (self.root / "escape.rs").symlink_to(Path(__file__))
        for name in ("escape.rs", "../missing.rs", "exitcode", None, "\0"):
            with self.assertRaises(Error):
                source_path(self.root, name)
        (self.root / "change").touch()
        with self.assertRaisesRegex(Error, "source changed"):
            self.verifier_run()

    def test_regression_generation_requires_sanitized_replay(self):
        self.row.update(status="Disproven", code="PV0001", counterexample={"x": "255"})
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
            self.row["replay"] = {"outcome": "panic", "arguments": arguments}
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

    def test_changed_lock_stops_before_executing_a_candidate(self):
        self.row.update(status="Unknown", code="PV0002", counterexample={"x": "1"})
        self.write_report(1)
        self.call("snapshot", *self.options)
        self.row["specification"]["requires"] = ["x == 1"]
        self.write_report(1)
        self.call("regress", *self.options, expected=2)
        drift = parse(self.call("guard", *self.options, expected=1))
        self.assertEqual(drift["guard"]["status"], "Changed")
        self.assertTrue(all("--no-replay" in cmd for cmd in self.history()))

    def test_unique_expectations_must_be_distinct_well_typed_literals(self):
        self.row.update(
            status="Disproven",
            code="PV0001",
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
            status="Unknown",
            code="PV0002",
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
            status="Disproven",
            code="PV0001",
            replay={
                "arguments": ["1u8"],
                "outcome": "value",
                "value": "0u8",
                "z3_unique_result": "1u8",
            },
        )
        self.replayed = {"schema_version": 1, "results": [replay]}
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
        (self.root / "after.json").write_text(json.dumps(self.report))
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
        self.assertIn("result == x", str(messages[6]))
        self.assertIn("error", messages[7])
        self.assertEqual(messages[8]["error"]["code"], -32601)

    def lsp(self, requests):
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
        stream = BytesIO(self.call("lsp", data=data))
        messages = []
        while (payload := frame(stream, True)) is not None:
            messages.append(parse(payload))
        self.assertEqual(messages[-1], {"jsonrpc": "2.0", "id": 3, "result": None})
        return messages[:-1]

    def test_lsp_utf16_and_edit_invalidation(self):
        self.row.update(status="Unknown", code="PV0002", counterexample={"x": "15"})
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
