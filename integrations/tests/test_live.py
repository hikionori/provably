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
from verification import Verifier  # noqa: E402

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
        repaired = json.loads(self.bridge("guard", *self.options, "--mode", "fast"))
        self.assertTrue(repaired["accepted"])
        self.assertEqual({r["provenance"] for r in repaired["verification"]["results"]},
                         {"SolverVerified"})

    def test_hybrid_keeps_a_fixed_mode_across_review_replay_and_repair(self):
        args = [*self.options, "--mode", "hybrid"]
        self.bridge("snapshot", *args)
        lock = (self.root / "reviewed.json").read_bytes()
        self.assertEqual(json.loads(lock)["mode"], "hybrid")
        self.bridge("guard", *self.options, "--backend", "antt", expected=2)
        check = Verifier(self.root, "hybrid", 120)
        preflight = check.check(self.source, replay=False)
        self.assertTrue(all(
            r["status"] == "Unknown" and r["provenance"] == "UnconfirmedCandidate"
            and r["screening"]["sat"] and r["replay"] is None
            for r in preflight.results
        ))
        failed = json.loads(self.bridge("guard", *args, expected=1))
        self.assertFalse(failed["accepted"])
        self.assertTrue(all(
            r["provenance"] == "ConcreteCounterexample" and r["replay"]
            for r in failed["verification"]["results"]
        ))
        self.assertIn("regression_next", self.bridge("regress", *args))
        self.source.write_text(FIXED)
        result = json.loads(self.bridge("guard", *args))
        self.assertTrue(result["accepted"])
        self.assertTrue(all(
            r["mode"] == "hybrid" and r["provenance"] == "KernelChecked"
            and r["screening"]["sat"] == 0
            for r in result["verification"]["results"]
        ))
        self.assertEqual((self.root / "reviewed.json").read_bytes(), lock)

    def test_compile_and_replay_generated_tests(self):
        self.bridge("snapshot", *self.options)
        tests = self.bridge("regress", *self.options)
        self.assertIn("assert_eq!(super::next(", tests)
        self.assertIn("assert_eq!(super::raise(255u8), 255u8)", tests)
        self.compile_regressions(tests, BAD, FIXED)

    def test_locked_structural_replay_generates_compilable_counterexamples(self):
        bad = """
#[provably::requires(a[0] == 7 && a[1] == 13 && p.0 == 1 && p.1 == i16::MIN)]
#[provably::ensures(result == a[1] + p.0)]
pub fn adjusted(a: &[u8; 2], p: (u8, i16), z: ()) -> u8 { a[0] }

#[provably::requires(t.0 && t.1[0].0 == u128::MAX && t.1[1].0 == 0)]
#[provably::ensures(result == t.1[0].0)]
pub fn first(t: (bool, [(u128,); 2])) -> u128 { t.1[1].0 }

#[provably::requires(*n == i128::MIN)]
#[provably::ensures(result == *n)]
pub fn borrowed(n: &i128) -> i128 { 0 }

#[provably::requires(a[0] == 255)]
#[provably::ensures(result == 0)]
pub fn fail(a: [u8; 1]) -> u8 { a[0] + 1 }

#[provably::requires(t.0)]
#[provably::ensures(result == t.0)]
pub fn flag(empty: [u8; 0], z: &(), t: &(bool,)) -> bool { false }
"""
        fixed = (
            bad.replace("{ a[0] }", "{ a[1] + p.0 }")
            .replace("{ t.1[1].0 }", "{ t.1[0].0 }")
            .replace("{ 0 }", "{ *n }")
            .replace("{ a[0] + 1 }", "{ 0 }")
            .replace("{ false }", "{ t.0 }")
        )
        self.source.write_text(bad)
        self.bridge("snapshot", *self.options)
        default = json.loads(self.bridge("guard", *self.options, expected=1))
        self.assertEqual(default["guard"]["status"], "Unchanged")
        self.assertTrue(
            all(
                r["status"] == "Unknown" and r["replay"] is None
                for r in default["verification"]["results"]
            )
        )
        self.bridge("regress", "--file", "check.rs", expected=2)
        tests = self.bridge("regress", *self.options)
        self.assertIn("adjusted(&[7u8, 13u8], (1u8, -32768i16), ()), 14u8", tests)
        self.assertIn(f"first((true, [({(1 << 128) - 1}u128,), (0u128,)]))", tests)
        self.assertIn(f"borrowed(&{-(1 << 127)}i128)", tests)
        self.assertIn("fail([255u8]), 0u8", tests)
        self.assertIn("flag([], &(), &(true,)), true", tests)
        # Every leaf is fixed. Both backends should produce the same compiled
        # witnesses and attribute the optional output calculation to Z3.
        kernel = ["--file", "check.rs", "--lock", "reviewed-antt.json", "--backend", "antt"]
        self.bridge("snapshot", *kernel)
        self.assertEqual(self.bridge("regress", *kernel), tests)
        self.assertEqual(tests.count("Z3 found a unique result"), 5)
        self.compile_regressions(tests, bad, fixed, count=5)
        self.source.write_text(fixed)
        self.assertTrue(json.loads(self.bridge("guard", *self.options))["accepted"])

    def test_nonunique_results_and_raw_identifiers(self):
        bad = """
#[provably::ensures(result > 0)]
pub fn r#match(x: u8) -> u8 { 0 }

#[provably::ensures(result >= 0)]
pub fn may_panic(n: u8) -> u8 { n + 1 }
"""
        self.source.write_text(bad)
        tests = self.bridge("regress", "--file", "check.rs")
        self.assertIn("assert_ne!(super::r#match(", tests)
        self.assertIn("let _ = super::may_panic(255u8)", tests)
        self.assertNotIn("assert_eq!", tests)
        self.compile_regressions(
            tests, bad, bad.replace("{ 0 }", "{ 1 }").replace("{ n + 1 }", "{ n }")
        )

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

    def compile_regressions(self, tests, bad, fixed, count=2):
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
            self.assertIn(f"{count} failed" if code else f"{count} passed", output)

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
        self.assertEqual(checked["mode"], "fast")
        self.assertTrue(all(
            item["provenance"] == "ConcreteCounterexample"
            for item in checked["verification"]["results"]
        ))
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
        self.assertTrue(all(
            d["data"] == {"mode": "fast", "provenance": "ConcreteCounterexample"}
            for d in params["diagnostics"]
        ))
        self.assertTrue(
            all("Unique contract result" in d["message"] for d in params["diagnostics"])
        )

    def cargo_library(self, name):
        manifest = self.root / "Cargo.toml"
        manifest.write_text(
            f'[package]\nname="{name}"\nversion="0.1.0"\nedition="2024"\n[dependencies]\n'
            + "provably={path="
            + json.dumps(str(BRIDGE.parents[1]))
            + "}\n"
        )
        src = self.root / "src"
        src.mkdir()
        return src

    def test_cargo_replay_is_bound_to_the_reviewed_library_function(self):
        src = self.cargo_library("bank-app")
        (src / "lib.rs").write_text("pub mod ledger;\n")
        module = src / "ledger.rs"
        program = """
#[provably::pure]
#[provably::ensures(result == x)]
fn identity(x: u8) -> u8 { x }

#[provably::requires(x == 7)]
#[provably::ensures(result == crate::ledger::identity(x + 1))]
pub fn next(x: u8) -> u8 { identity(x + 1) }

#[provably::ensures(result == 8)]
pub fn consumer() -> u8 { next(7) }
"""
        module.write_text(program)
        args = ["--workspace", "--lock", "reviewed.json"]
        self.bridge("snapshot", *args)
        module.write_text(program.replace("{ identity(x + 1) }", "{ identity(x) }"))
        bad = json.loads(self.bridge("guard", *args, expected=1))
        self.assertEqual(bad["guard"]["status"], "Unchanged")
        rows = {r["function"]: r for r in bad["verification"]["results"]}
        prefix = "bank-app::lib::bank_app::ledger::"
        self.assertEqual(rows[prefix + "consumer"]["status"], "Blocked")
        self.assertEqual(rows[prefix + "consumer"]["provenance"], "Blocked")
        self.assertEqual(rows[prefix + "next"]["status"], "Unknown")
        self.assertEqual(rows[prefix + "next"]["provenance"], "UnconfirmedCandidate")
        self.assertIsNone(rows[prefix + "next"]["replay"])
        self.assertEqual(rows[prefix + "next"]["dependencies"], [prefix + "identity"])
        reference = rows[prefix + "next"]["specification"]["definitions"]["ledger::identity"]
        self.assertEqual(reference["spec"], rows[prefix + "identity"]["specification"])
        tests = self.bridge("regress", *args, "--function", prefix + "next")
        self.assertIn("assert_eq!(::bank_app::ledger::next(7u8), 8u8)", tests)
        self.assertNotIn("fn regression_identity", tests)
        self.assertNotIn("fn regression_consumer", tests)
        (self.root / "tests").mkdir()
        (self.root / "tests" / "regressions.rs").write_text(tests)
        test = [
            "cargo",
            "+nightly-2026-08-15",
            "test",
            "--locked",
            "--offline",
            "--test",
            "regressions",
        ]
        for body, code in [("identity(x)", 101), ("42", 101), ("identity(x + 1)", 0)]:
            module.write_text(program.replace("{ identity(x + 1) }", "{ " + body + " }"))
            result = self.command(test, expected=code)
            self.assertIn("1 failed" if code else "1 passed", result)
        self.assertTrue(json.loads(self.bridge("guard", *args))["accepted"])
        self.bridge("regress", *args, "--function", prefix + "next", expected=2)
        module.write_text(
            program.replace("{ identity(x + 1) }", "{ identity(x) }").replace(
                "pub fn next", "fn next"
            )
        )
        self.bridge("regress", *args, "--function", prefix + "next", expected=2)

    def test_cargo_structural_replay_calls_the_selected_host_library(self):
        module = self.cargo_library("packet-app") / "lib.rs"
        program = """
#[provably::requires(xs[0] && !xs[1] && tag.0 == 7)]
#[provably::ensures(result == xs[0])]
pub fn enabled(xs: &[bool; 2], tag: (u8,), marker: ()) -> bool { xs[1] }
"""
        module.write_text(program)
        args = ["--workspace", "--lock", "reviewed.json"]
        self.bridge("snapshot", *args)
        tests = self.bridge("regress", *args, "--function", "packet-app::lib::packet_app::enabled")
        self.assertIn("assert_eq!(::packet_app::enabled(&[true, false], (7u8,), ()), true)", tests)
        (self.root / "tests").mkdir()
        (self.root / "tests" / "replay.rs").write_text(tests)
        test = ["cargo", "+nightly-2026-08-15", "test", "--offline", "--locked", "--test", "replay"]
        self.assertIn("1 failed", self.command(test, expected=101))
        module.write_text(program.replace("{ xs[1] }", "{ xs[0] }"))
        self.assertIn("1 passed", self.command(test))
        self.assertTrue(json.loads(self.bridge("guard", *args))["accepted"])

    def test_workspace_guard_binds_resolved_features_and_target(self):
        src = self.cargo_library("bank")
        manifest = self.root / "Cargo.toml"
        initial = manifest.read_text() + "\n[features]\ndefault=[]\naudit=[]\n"
        manifest.write_text(initial)
        (src / "lib.rs").write_text(
            "#[provably::ensures(result == x)] pub fn keep(x:u8)->u8 { x }\n"
        )
        args = ["--workspace", "--lock", "reviewed.json"]
        self.bridge("snapshot", *args)
        baseline = json.loads((self.root / "reviewed.json").read_text())
        [target] = baseline["targets"]
        self.assertEqual(target["target"], "bank::lib::bank")
        self.assertEqual(target["target_triple"], "x86_64-unknown-linux-gnu")
        self.assertEqual(target["pointer_width"], 64)
        self.assertEqual(target["features"], ["default"])

        def require_drift(field, expected):
            drift = json.loads(self.bridge("guard", *args, expected=1))
            self.assertFalse(drift["accepted"])
            self.assertEqual(drift["verification"]["results"][0]["status"], "Proven")
            self.assertEqual(drift["verification"]["coverage"][0][field], expected)
            self.assertEqual(drift["guard"]["status"], "Changed")
            self.assertIn(field, drift["guard"]["diff"])

        manifest.write_text(initial.replace("default=[]", 'default=["audit"]'))
        require_drift("features", ["audit", "default"])
        manifest.write_text(initial + '\n[lib]\nname="other"\n')
        require_drift("target", "bank::lib::other")
        manifest.write_text(initial)
        with self.subTest("actual target architecture switch"):
            target = "i686-unknown-linux-gnu"
            installed = self.command(
                ["rustup", "target", "list", "--installed", "--toolchain", "nightly-2026-08-15"]
            )
            if target not in installed.splitlines():
                self.skipTest("requires i686-unknown-linux-gnu Rust standard library")
            (self.root / ".cargo").mkdir()
            (self.root / ".cargo/config.toml").write_text(f'[build]\ntarget="{target}"\n')
            require_drift("target_triple", target)

    def test_workspace_covers_method_invariant_and_field_layout(self):
        src = self.cargo_library("vault")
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

    def test_lock_follows_a_shared_definition_through_multiple_pure_calls(self):
        program = (BRIDGE.parents[1] / "samples/charges.rs").read_text()
        self.source.write_text(program)
        self.bridge("snapshot", *self.options)
        baseline = json.loads((self.root / "reviewed.json").read_text())
        specs = {entry["function"]: entry["specification"] for entry in baseline["declarations"]}
        keeps = specs["settle"]["definitions"]["keeps_reserve"]["spec"]
        after = keeps["definitions"]["after_fee"]["spec"]
        self.assertEqual(after, specs["settle"]["definitions"]["after_fee"]["spec"])
        self.assertEqual(after["definitions"]["debit"]["spec"], specs["debit"])
        self.assertTrue(json.loads(self.bridge("guard", *self.options))["accepted"])
        changed = program.replace(
            "result == balance - amount", "result == nat_sub(balance, amount)"
        )
        self.assertNotEqual(changed, program)
        self.source.write_text(changed)
        drift = json.loads(self.bridge("guard", *self.options, expected=1))
        self.assertEqual(drift["guard"]["status"], "Changed")
        self.assertEqual({r["status"] for r in drift["verification"]["results"]}, {"Proven"})

    def test_lock_captures_the_definition_and_full_contract_of_logical_calls(self):
        program = (BRIDGE.parents[1] / "samples/pure.rs").read_text()
        self.source.write_text(program)
        self.bridge("snapshot", *self.options)
        baseline = json.loads((self.root / "reviewed.json").read_text())
        specs = {entry["function"]: entry["specification"] for entry in baseline["declarations"]}
        definition = specs["advance_two"]["definitions"]["next"]
        self.assertEqual(definition["spec"], specs["next"])
        self.assertTrue(definition["spec"]["pure"])
        self.assertTrue(json.loads(self.bridge("guard", *self.options))["accepted"])
        # The record retains the exact formula even when this rewrite is equivalent.
        changed = program.replace("result == n + 1", "result == 1 + n")
        self.assertNotEqual(changed, program)
        self.source.write_text(changed)
        drift = json.loads(self.bridge("guard", *self.options, expected=1))
        self.assertTrue(
            all(item["status"] == "Proven" for item in drift["verification"]["results"])
        )
        self.assertEqual(drift["guard"]["status"], "Changed")
        self.assertIn("expression", drift["guard"]["diff"])

    def test_kernel_backend_stays_distinct(self):
        self.source.write_text("#[provably::ensures(result == x)] pub fn same(x: u8) -> u8 { x }")
        args = [*self.options, "--backend", "antt"]
        self.bridge("snapshot", *args)
        result = json.loads(self.bridge("guard", *args))
        self.assertTrue(result["accepted"])
        self.assertEqual(result["verification"]["results"][0]["backend"], "antt")
        strict = json.loads(self.bridge("guard", *self.options, "--mode", "strict"))
        self.assertEqual(strict["mode"], "strict")
        self.assertEqual(strict["verification"]["results"][0]["provenance"], "KernelChecked")
        self.bridge("guard", *self.options, expected=2)


if __name__ == "__main__":
    unittest.main()
