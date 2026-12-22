"""Check the installed consumer's proof and compiled counterexamples."""

import json
import sys
from pathlib import Path

root = Path(sys.argv[1])
for mode, backend, evidence in [
    ("strict", "antt", "KernelChecked"),
    ("fast", "z3", "SolverVerified"),
    ("hybrid", "antt", "KernelChecked"),
]:
    proof = json.loads((root / f"{mode}-proof.json").read_text(encoding="utf-8"))
    (result,) = proof["results"]
    (coverage,) = proof["coverage"]
    assert result["function"] == "account::lib::account::withdraw", result
    assert (result["status"], result["mode"]) == ("Proven", mode), result
    assert (result["backend"], result["provenance"]) == (backend, evidence), result
    assert result["obligations"] == 4 and result["cached"] is False, result
    contract = result["specification"]
    assert contract["requires"] == ["amount <= balance"], contract
    assert sorted(contract["ensures"]) == [
        "result + amount == balance",
        "result <= balance",
    ], contract
    for key in ("discovered", "annotated", "checked", "proven"):
        assert coverage[key] == 1, coverage
    assert coverage["omitted"] == [], coverage
    if mode == "hybrid":
        assert result["screening"]["unsat"] == result["obligations"], result

    report = json.loads((root / f"{mode}-failure.json").read_text(encoding="utf-8"))
    (row,) = report["results"]
    assert row["function"] == result["function"], row
    assert row["specification"] == contract, row
    assert (row["mode"], row["backend"]) == (mode, backend), row
    assert row["provenance"] == "ConcreteCounterexample", row
    assert (row["status"], row["code"]) == ("Disproven", "PV0001"), row
    balance = int(row["counterexample"]["balance"])
    amount = int(row["counterexample"]["amount"])
    assert 0 <= amount < balance < 2**64, row
    replay = row["replay"]
    assert replay["arguments"] == [f"{balance}u64", f"{amount}u64"], row
    assert (replay["outcome"], replay["value"]) == ("value", "0u64"), row
    assert replay["z3_unique_result"] == f"{balance - amount}u64", row
