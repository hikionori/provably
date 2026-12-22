"""Optional interoperability checks against a general Draft 2020-12 validator."""

from copy import deepcopy
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

from jsonschema import Draft202012Validator, ValidationError

HERE = Path(__file__).resolve().parent
SAMPLES = HERE.parents[1] / "samples"


class Reports(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        schema = json.loads((HERE / "verification-v1.schema.json").read_text())
        Draft202012Validator.check_schema(schema)
        cls.validator = Draft202012Validator(schema)

    def run_cli(self, source, *flags, status, backend="z3", env=None):
        result = subprocess.run(
            [
                "cargo-provably",
                "check",
                str(source),
                "--backend",
                backend,
                "--format",
                "json",
                "--no-cache",
                "--timings",
                *flags,
            ],
            capture_output=True,
            timeout=120,
            env=env,
        )
        self.assertEqual(result.returncode, status, result.stderr.decode())
        report = json.loads(result.stdout)
        self.validator.validate(report)
        return report

    def test_live_verdicts_and_checked_artifact(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            export = root / "proof"
            source = root / "blocked.rs"
            source.write_text(
                "#[requires(x > 255)] #[ensures(result == x)] fn vacuous(x: u8) -> u8 { x }"
            )
            proof = self.run_cli(
                SAMPLES / "valid.rs",
                "--function",
                "withdraw",
                "--export",
                str(export),
                status=0,
                backend="antt",
            )
            self.assertEqual(proof["results"][0]["artifact"], str(export))
            self.assertEqual(proof["results"][0]["evidence_level"], "L5")
            self.assertTrue(export.is_dir())
            pending = self.run_cli(SAMPLES / "invalid.rs", "--no-replay", status=1)
            actual = self.run_cli(SAMPLES / "invalid.rs", status=1)
            blocked = self.run_cli(source, status=2)
            unsupported = self.run_cli(SAMPLES / "valid.rs", "--function", "missing", status=2)
            # Fault injection only. This executable provides no Z3 verdict.
            fault = self.run_cli(
                SAMPLES / "valid.rs", status=2, env=dict(os.environ, Z3=shutil.which("false"))
            )
            reports = [proof, pending, actual, blocked, unsupported, fault]
            self.assertEqual(
                {row["status"] for report in reports for row in report["results"]},
                {"Proven", "Unknown", "Disproven", "Blocked", "Unsupported", "InternalError"},
            )
            for program in (
                "proofs.rs",
                "generics.rs",
                "storage.rs",
                "charges.rs",
                "quantifiers.rs",
            ):
                self.run_cli(SAMPLES / program, status=0)

    def test_structural_replay_and_constructor_limits(self):
        with tempfile.TemporaryDirectory() as tmp:
            source = Path(tmp) / "products.rs"
            source.write_text(
                "#[requires(x[0].0 == 7 && p.0)] #[ensures(result == x[0].0)] "
                "fn wrong(x: &[(u8,); 1], p: (bool,), z: ()) -> u8 { 0 }"
            )
            pending = self.run_cli(source, status=1)
            self.assertIsNone(pending["results"][0]["replay"])
            report = self.run_cli(source, "--replay", status=1)
        replay = report["results"][0]["replay"]
        self.assertEqual(
            replay["arguments"],
            [{"shared": {"array": [{"tuple": ["7u8"]}]}}, {"tuple": ["true"]}, {"tuple": []}],
        )
        self.assertEqual(replay["value"], "0u8")
        self.assertEqual(replay["z3_unique_result"], "7u8")
        nested = "1u8"
        for _ in range(15):
            nested = {"tuple": [nested]}
        replay["arguments"] = [{"shared": nested}, {"array": ["true"] * 256}]
        self.validator.validate(report)
        for args in [
            [{"unknown": []}],
            [{"tuple": [], "array": []}],
            [{"shared": "0u8", "extra": 1}],
            [{"shared": {"shared": "1u8"}}],
            [{"tuple": [{"shared": "true"}]}],
            [{"array": [{"tuple": [7]}]}],
            [{"array": ["0u8); panic!()"]}],
            [{"tuple": ["0u8\n"]}],
            [{"array": ["false"] * 257}],
            ["0u8"] * 1025,
            [{"shared": {"tuple": [nested]}}],
            [{"array": [{"tuple": [nested]}]}],
        ]:
            replay["arguments"] = args
            self.assertFalse(self.validator.is_valid(report))
        replay["arguments"] = []
        for field in ("value", "z3_unique_result"):
            with self.subTest(field=field):
                original = replay[field]
                replay[field] = {"tuple": ["7u8"]}
                self.assertFalse(self.validator.is_valid(report))
                replay[field] = original

    def test_mutated_reports_are_rejected(self):
        valid = self.run_cli(SAMPLES / "valid.rs", status=0)
        failed = self.run_cli(SAMPLES / "invalid.rs", status=1)
        for key, value in [
            ("code", "PV0002"),
            ("obligations", 0),
            ("level", "L1"),
            ("evidence_level", "L5"),
            ("open_goals", [{"index": 0}]),
            ("counterexample", {"x": "1"}),
            ("replay", {"outcome": "panic", "arguments": [], "value": None}),
        ]:
            broken = deepcopy(valid)
            broken["results"][0][key] = value
            with self.assertRaises(ValidationError, msg=key):
                self.validator.validate(broken)
        for key, value in [
            ("arguments", ["1u8); panic!()"]),
            ("z3_unique_result", "-1u8"),
            ("outcome", "unsupported"),
        ]:
            broken = deepcopy(failed)
            broken["results"][0]["replay"][key] = value
            with self.assertRaises(ValidationError, msg=key):
                self.validator.validate(broken)
        for broken in [
            dict(valid, coverage=[]),
            dict(valid, results=[]),
            dict(valid, schema_version=2),
        ]:
            with self.assertRaises(ValidationError):
                self.validator.validate(broken)
        pure = self.run_cli(SAMPLES / "pure.rs", status=0)
        caller = next(row for row in pure["results"] if "definitions" in row["specification"])
        definition = next(iter(caller["specification"]["definitions"].values()))
        del definition["spec"]["signature"]
        with self.assertRaises(ValidationError):
            self.validator.validate(pure)
        target = deepcopy(valid)
        del target["coverage"][0]["target_triple"]
        with self.assertRaises(ValidationError):
            self.validator.validate(target)
        # Additive metadata must stay compatible with v1 consumers.
        valid["results"][0]["specification"]["future_clause"] = ["x != 1"]
        self.validator.validate(valid)


if __name__ == "__main__":
    unittest.main()
