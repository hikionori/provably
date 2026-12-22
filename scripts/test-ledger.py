#!/usr/bin/env python3
"""Exercise an agent repair in an isolated copy of the two-package example."""

import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
EXAMPLE = ROOT / "examples" / "ledger"
WITHDRAW = "payments::lib::payments::withdraw"
SETTLE = "account::lib::account::Account::settle"


def run(*cmd, status=0):
    out = subprocess.run(
        cmd, text=True, capture_output=True, timeout=240,
        env={**os.environ, "CARGO_NET_OFFLINE": "true"},
    )
    if out.returncode != status:
        raise RuntimeError(
            f"expected {status}, got {out.returncode} running {cmd}\n{out.stdout}\n{out.stderr}"
        )
    return out.stdout


def require(condition, reason):
    if not condition:
        raise RuntimeError(reason)


def check_evidence(work):
    """Compare live Cargo captures. A valid theorem can belong to the wrong target."""
    artifact = work / "settlement-proof"
    command = [
        "cargo", "provably", "check", "--workspace", "--locked",
        "--manifest-path", work / "Cargo.toml", "--function", SETTLE,
        "--format", "json", "--no-cache", "--backend", "antt",
    ]

    def check(width, *arguments, mismatch=False):
        report = json.loads(run(*command, *arguments, status=2 if mismatch else 0))
        rows = {r["function"]: r for r in report["results"]}
        require(len(report["results"]) == 2 and set(rows) == {SETTLE, WITHDRAW}, rows)
        coverage = report["coverage"]
        require(len(coverage) == 2 and all(c["pointer_width"] == width for c in coverage), coverage)
        require(rows[WITHDRAW]["status"] == "Proven", rows[WITHDRAW])
        require("evidence_level" not in rows[WITHDRAW], rows[WITHDRAW])
        require(all(r["backend"] == "antt" and not r["cached"] for r in rows.values()), rows)
        subject = rows[SETTLE]
        require(subject["dependencies"] == [WITHDRAW], subject)
        if mismatch:
            require(subject["status"] == "Blocked" and "binding mismatch" in subject["message"], subject)
            require("evidence_level" not in subject, subject)
            return
        require(subject["status"] == "Proven" and subject["level"] == "L4", subject)
        if "--against" in arguments or "--export" in arguments:
            require(subject["evidence_level"] == "L5" and Path(subject["artifact"]) == artifact, subject)
        else:
            require("evidence_level" not in subject, subject)

    check(64, "--export", artifact)
    run("cargo", "provably", "recheck", artifact)
    check(64, "--against", artifact)
    target = ["--target", "i686-unknown-linux-gnu"]
    check(32, *target)
    check(32, *target, "--against", artifact, mismatch=True)
    print("Ledger proof rechecked on the host and rejected for a different verified target")


def exercise(work, with_evidence):
    for entry in ["payments", "account"]:
        shutil.copytree(EXAMPLE / entry, work / entry)
    for entry in ["Cargo.toml", "Cargo.lock"]:
        shutil.copyfile(EXAMPLE / entry, work / entry)
    bridge = [sys.executable, "-I", ROOT / "integrations" / "bridge"]
    options = ["--workspace", "--root", work, "--lock", work / "candidate.json"]
    # Ephemeral test fixture only. A real deployment gets an independently
    # reviewed, immutable baseline from outside the implementation checkout.
    run(*bridge, "snapshot", *options)
    original_lock = (work / "candidate.json").read_bytes()
    src = work / "payments" / "src" / "lib.rs"
    good = src.read_text()
    bad = good.replace("balance - amount", "balance")
    require(good != bad, "mutation no longer applies")
    src.write_text(bad)
    failure = json.loads(run(*bridge, "guard", *options, status=1))
    outcomes = {r["function"]: r["status"] for r in failure["verification"]["results"]}
    require(failure["guard"]["status"] == "Unchanged", "body edit changed contract")
    require(outcomes[WITHDRAW] == "Unknown" and outcomes[SETTLE] == "Blocked", outcomes)
    rust = run(*bridge, "regress", *options, "--function", WITHDRAW)
    require("assert_eq!" in rust and "::payments::withdraw(" in rust, rust)
    tests = work / "payments" / "tests"
    tests.mkdir()
    (tests / "witness.rs").write_text(rust)
    check = ["cargo", "test", "--locked", "--manifest-path", work / "Cargo.toml",
             "--package", "payments", "--test", "witness"]
    output = run(*check, status=101)
    require("test result: FAILED" in output, "witness did not fail at runtime")
    src.write_text(bad.replace("#[ensures(result + amount == balance)]", ""))
    changed = json.loads(run(*bridge, "guard", *options, status=1))
    require(changed["guard"]["status"] == "Changed", "weakened specification escaped review")
    weaker = {r["function"]: r["status"] for r in changed["verification"]["results"]}
    require(weaker[WITHDRAW] == "Proven", "weakening should make the local proof pass")
    src.write_text(good)
    run(*check)
    passed = json.loads(run(*bridge, "guard", *options))
    require(passed["accepted"] is True, "repair did not prove")
    require(original_lock == (work / "candidate.json").read_bytes(), "baseline drifted")
    print("Ledger mutation, blocked caller, replay, specification guard and repair passed")
    if with_evidence:
        check_evidence(work)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--with-evidence", action="store_true",
                        help="also check AnTT export and i686 target binding on a 64-bit host")
    args = parser.parse_args()
    # Keep the relative dependency on ../.. valid in the temporary workspace.
    (ROOT / "target").mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=ROOT / "target", prefix="ledger-") as tmp:
        exercise(Path(tmp), args.with_evidence)
