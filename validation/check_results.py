"""Cross-check the saved stabilization evidence offline. This does not verify Rust."""

from collections import Counter
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.path.insert(0, str(Path(__file__).resolve().parent / "performance"))
from exports import summarize, tsv
from run import check_saved
from record import (
    AUDIT, BASE, PIN, STUDIES, SUPPLEMENTARY_PIN, evidence_totals,
    read, require, sha, table,
)

HERE = Path(__file__).resolve().parent


def audit():
    path = HERE / "results"
    saved = read(path / "audit.json")
    primary, extra = saved["primary"], saved["supplementary"]
    require(saved["baseline"] == BASE and saved["audit"] == AUDIT, "unexpected audit base")
    require(saved["subject"] == saved["build"]["subject_head"] ==
            "4b960781e39bdceab087afae6de1365b1ca6f171", "unexpected candidate")
    require(primary["inventory_sha256"] == PIN and extra["inventory_sha256"] == SUPPLEMENTARY_PIN,
            "wrong audit inputs")
    changes = path / "changes.tsv"
    require(sha(changes) == primary["sha256"][changes.name], "changed primary deltas")
    counts = Counter((row["backend"], row["old"], row["new"]) for row in table(changes))
    require(counts == {("antt", "Unknown", "Proven"): 40,
                       ("antt", "InternalError", "Disproven"): 12}, counts)
    totals = primary["totals"]
    for name, count in dict(function_variants=4048, wrong_bodies=2024, compiled_comparisons=131237888,
                            wrong_returns=16691685, backend_results=8096, historical_witnesses_checked=4036,
                            changed_verdicts=52, confirmed_replays=4048).items():
        require(totals[name] == count, name)
    for engine in ("antt", "z3"):
        require(totals["verdicts"][engine] == dict(Proven=2024, Disproven=2024)
                and totals["obligations"][engine] == 40083, engine)
    studies = extra["studies"]
    require(set(studies) == set(STUDIES) and all(s["passed"] is True for s in studies.values()),
            "missing or failed supplementary study")
    require(evidence_totals(studies) == extra["totals"], "supplementary evidence drift")
    return saved["build"]["sha256"]


def performance():
    path = HERE / "performance"
    check_saved(path / "results")
    export = path / "export-results"
    rows = [
        {k: v if k in ("function", "proof_sha256") else int(v) for k, v in row.items()}
        for row in table(export / "exports.tsv")
    ]
    require(tsv(list(summarize(rows, 6))) == (export / "summary.tsv").read_text(),
            "export summary differs from measurements")
    return read(path / "results/environment.json")["sha256"], read(export / "sha256.json")


def applications():
    path = HERE / "real_world/results"
    cases = table(path / "cases.tsv")
    require(len({(r["project"], r["source"], r["function"]) for r in cases}) == len(cases) == 154,
            "changed source coverage")
    require(len({r["project"] for r in cases}) == 7 and sum(int(r["lowered"]) for r in cases) == 49,
            "changed project or lowering count")
    require(sum(int(r["contract_attrs"]) > 0 for r in cases) == 33, "changed contract selection")
    counts = Counter((r["contract_level"], r["contract"]) for r in cases)
    require(counts == {("-", "Unsupported"): 111, ("-", "Blocked"): 26,
                       ("L3", "Proven"): 15, ("L4", "Proven"): 2}, counts)
    require(sum(int(r["contract_goals"]) for r in cases if r["contract"] == "Proven") == 110,
            "missing proof obligations")
    return read(path / "environment.json")["sha256"]


def main():
    tools = audit()
    modes, exports = performance()
    projects = applications()
    for file, key, name in (
        ("target/release/cargo-provably", "cli", "cli"),
        ("driver/target/release/provably-driver", "driver", "adapter"),
        ("target/tools/z3/bin/z3", "z3", "Z3"),
        ("target/tools/antt/target/release/antt", "antt", "antt"),
        ("target/tools/antt/target/release/antt-core", "core", "antt-core"),
    ):
        require(tools[file] == modes[file] == exports[key] == projects[name], f"mismatched {file}")
    print("Saved audit, mode, export and project results agree on the measured binaries.")


if __name__ == "__main__":
    main()
