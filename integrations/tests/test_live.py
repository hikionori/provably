"""End-to-end tests. Run with PROVABLY_INTEGRATION=1 after tool bootstrap."""

import io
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

BAD = """
#[provably::requires(x < 255)]
#[provably::ensures(result == x + 1)]
pub fn next(x: u8) -> u8 { x }

#[provably::ensures(result >= n)]
pub fn raise(n: u8) -> u8 { n + 1 }
"""
FIXED = BAD.replace("{ x }", "{ x + 1 }").replace(
    "{ n + 1 }", "{ if n == 255 { n } else { n + 1 } }"
)


@unittest.skipUnless(os.getenv("PROVABLY_INTEGRATION") == "1", "requires bootstrapped verifier")
class Live(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.source = self.root / "check.rs"
        self.source.write_text(BAD)
        self.options = ["--file", "check.rs", "--lock", "reviewed.json"]

    def command(self, args, data=b"", expected=0):
        # The local Cargo fixture uses only dependencies already built in the workspace.
        result = subprocess.run(
            args,
            cwd=self.root,
            input=data,
            capture_output=True,
            timeout=180,
            env=dict(os.environ, CARGO_NET_OFFLINE="true"),
        )
        self.assertEqual(result.returncode, expected, (args, result.stdout, result.stderr))
        return result.stdout.decode()

    def bridge(self, mode, *args, **kwargs):
        return self.command([sys.executable, "-I", str(BRIDGE), mode, *args], **kwargs)

    def test_lock_before_repair_and_reject_a_weaker_postcondition(self):
        self.bridge("snapshot", *self.options)
        bad = json.loads(self.bridge("guard", *self.options, expected=1))
        self.assertFalse(bad["accepted"])
        self.assertEqual(bad["guard"]["status"], "Unchanged")
        self.source.write_text(FIXED.replace("result == x + 1", "result >= x"))
        drift = json.loads(self.bridge("guard", *self.options, expected=1))
        self.assertEqual(drift["guard"]["status"], "Changed")
        self.assertEqual({r["status"] for r in drift["verification"]["results"]}, {"Proven"})
        self.source.write_text(FIXED)
        self.assertTrue(json.loads(self.bridge("guard", *self.options))["accepted"])

    def test_compile_and_replay_generated_tests(self):
        tests = self.bridge("regress", "--file", "check.rs")
        self.assertIn("regression_next", tests)
        self.assertIn("regression_raise", tests)
        self.compile_regressions(tests, BAD, FIXED)

    def test_wide_boundary_replays_round_trip_through_rustc(self):
        bad = """
#[provably::requires(x == i128::MIN)]
#[provably::ensures(result != x)]
pub fn signed_edge(x: i128) -> i128 { x }

#[provably::requires(y == u128::MAX)]
#[provably::ensures(result != y)]
pub fn unsigned_edge(y: u128) -> u128 { y }
"""
        self.source.write_text(bad)
        tests = self.bridge("regress", "--file", "check.rs")
        self.assertIn(f"{-(1 << 127)}i128", tests)
        self.assertIn(f"{(1 << 128) - 1}u128", tests)
        self.compile_regressions(
            tests, bad, bad.replace("{ x }", "{ 0 }").replace("{ y }", "{ 0 }")
        )

    def compile_regressions(self, tests, bad, fixed):
        for version, code in [(bad, 101), (fixed, 0)]:
            # The tests exercise these exact function bodies. Remove inert
            # attributes so rustc does not need the macro crate on its path.
            bodies = "\n".join(line for line in version.splitlines() if not line.startswith("#["))
            (self.root / "exercise.rs").write_text(bodies + "\n" + tests)
            self.command(
                [
                    "rustup",
                    "run",
                    "nightly-2026-08-15",
                    "rustc",
                    "--edition=2024",
                    "-C",
                    "overflow-checks=yes",
                    "--test",
                    "exercise.rs",
                ]
            )
            output = self.command(["./exercise", "--test-threads=1"], expected=code)
            self.assertIn("2 failed" if code else "2 passed", output)

    def test_stdio_mcp_finds_both_confirmed_failures(self):
        self.bridge("snapshot", *self.options)
        messages = [
            {"method": "initialize", "id": 0, "params": {"protocolVersion": "2025-11-25"}},
            {"method": "notifications/initialized"},
            {"method": "tools/call", "id": 1, "params": {"name": "provably_check"}},
            {"method": "tools/call", "id": 2, "params": {"name": "provably_regressions"}},
        ]
        data = b"".join((json.dumps(dict(m, jsonrpc="2.0")) + "\n").encode() for m in messages)
        replies = self.bridge("mcp", *self.options, data=data).splitlines()
        checked = json.loads(replies[1])["result"]["structuredContent"]
        self.assertFalse(checked["accepted"])
        self.assertEqual(
            [item["status"] for item in checked["verification"]["results"]],
            ["Disproven", "Disproven"],
        )
        self.assertIn(
            "regression_next", json.loads(replies[2])["result"]["structuredContent"]["rust"]
        )

    def test_saved_diagnostics_run_the_verifier(self):
        doc = {"uri": self.source.as_uri()}
        requests = [
            {"method": "initialize", "id": 0, "params": {}},
            {"method": "initialized", "params": {}},
            {
                "method": "textDocument/didOpen",
                "params": {"textDocument": dict(doc, text=BAD, languageId="rust", version=13)},
            },
            {"method": "textDocument/didSave", "params": {"textDocument": doc, "text": BAD}},
            {"method": "shutdown", "id": 1},
            {"method": "exit"},
        ]
        data = bytearray()
        for request in requests:
            body = json.dumps(dict(request, jsonrpc="2.0")).encode()
            data.extend(f"Content-Length: {len(body)}\r\n\r\n".encode() + body)
        replies = io.BytesIO(self.bridge("lsp", data=bytes(data)).encode())
        frame(replies, True)
        params = json.loads(frame(replies, True))["params"]
        self.assertEqual(params["version"], 13)
        self.assertEqual([d["code"] for d in params["diagnostics"]], ["PV0001", "PV0001"])
        self.assertTrue(all("Replayed" in d["message"] for d in params["diagnostics"]))

    def test_workspace_covers_method_invariant_and_field_layout(self):
        manifest = self.root / "Cargo.toml"
        manifest.write_text(
            '[package]\nname="vault"\nversion="0.1.0"\nedition="2024"\n[dependencies]\n'
            + "provably={path="
            + json.dumps(str(BRIDGE.parents[1]))
            + "}\n"
        )
        src = self.root / "src"
        src.mkdir()
        (src / "lib.rs").write_text("mod storage; pub use storage::Storage;\n")
        module = src / "storage.rs"
        program = """
use provably::prelude::*;

#[derive(Verify)]
#[invariant(self.used <= self.capacity)]
pub struct Storage { pub used: u64, pub capacity: u64, pub tag: u64 }

impl Storage {
    #[requires(amount <= self.capacity - self.used)]
    #[ensures(self.used == old(self.used) + amount)]
    pub fn allocate(&mut self, amount: u64) { self.used += amount; }
}
"""
        module.write_text(program)
        args = ["--workspace", "--lock", "reviewed.json"]
        self.bridge("snapshot", *args)
        ok = json.loads(self.bridge("guard", *args))
        self.assertTrue(ok["accepted"])
        row = ok["verification"]["results"][0]
        self.assertIn("storage::Storage::allocate", row["function"])
        self.assertTrue(row["specification"]["invariants"])
        for edited in [
            program.replace("tag: u64", "tag: u8"),
            program.replace(
                "self.used <= self.capacity", "self.used <= self.capacity && self.capacity > 0"
            ),
        ]:
            module.write_text(edited)
            drift = json.loads(self.bridge("guard", *args, expected=1))
            self.assertEqual(drift["guard"]["status"], "Changed")
            self.assertEqual(drift["verification"]["results"][0]["status"], "Proven")

    def test_safety_frames_and_proof_guidance_are_locked(self):
        src = (BRIDGE.parents[1] / "samples/proofs.rs").read_text()
        self.source.write_text(src)
        self.bridge("snapshot", *self.options)
        ok = json.loads(self.bridge("guard", *self.options))
        self.assertTrue(ok["accepted"])
        entries = json.loads((self.root / "reviewed.json").read_text())["declarations"]
        specs = {item["function"]: item["specification"] for item in entries}
        self.assertTrue(specs["doubled"]["safety"])
        self.assertTrue(specs["successor"]["hints"])
        self.assertTrue(specs["successor"]["ghosts"])
        self.assertTrue(specs["successor"]["pure"])
        self.assertTrue(specs["cancellation"]["lemma"])
        self.assertTrue(specs["clear_first"]["frames"])
        self.assertTrue(specs["square"]["assumes"])
        self.source.write_text(src.replace("#[provably::frame(pair.1)]", ""))
        drift = json.loads(self.bridge("guard", *self.options, expected=1))
        self.assertEqual(drift["guard"]["status"], "Changed")
        self.assertIn("frames", drift["guard"]["diff"])

    def test_kernel_backend_stays_distinct(self):
        self.source.write_text("#[provably::ensures(result == x)] pub fn same(x: u8) -> u8 { x }")
        args = [*self.options, "--backend", "antt"]
        self.bridge("snapshot", *args)
        result = json.loads(self.bridge("guard", *args))
        self.assertTrue(result["accepted"])
        self.assertEqual(result["verification"]["results"][0]["backend"], "antt")
        self.bridge("guard", *self.options, expected=2)


if __name__ == "__main__":
    unittest.main()
