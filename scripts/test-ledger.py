#!/usr/bin/env python3
"""Exercise an agent repair in an isolated copy of the two-package example."""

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


def exercise(work):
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


if __name__ == "__main__":
    # Keep the relative dependency on ../.. valid in the temporary workspace.
    (ROOT / "target").mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=ROOT / "target", prefix="ledger-") as tmp:
        exercise(Path(tmp))
