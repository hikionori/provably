"""Collect compact, path-independent evidence after both unchanged-corpus runners pass."""

import argparse
import json
from pathlib import Path
import shutil
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent / "primary"))
sys.path.insert(0, str(Path(__file__).resolve().parent / "supplementary"))
from common import AUDIT, BASE, PIN, read, require, sha, table
from compare import evidence_totals
from frozen import PIN as SUPPLEMENTARY_PIN, STUDIES
from locations import INVENTORY, check


def checked_summary(folder, pin):
    report = read(folder / "summary.json")
    require(report["passed"] is True and "error" not in report, f"{folder}: incomplete run")
    require(report["audit_commit"] == AUDIT and report["baseline_subject"] == BASE
            and report["audit_sha256"] == pin, f"{folder}: different controls")
    return report


def summarize(primary, secondary):
    main = checked_summary(primary, PIN)
    other = checked_summary(secondary, SUPPLEMENTARY_PIN)
    tools = main["tools"]
    require(main["subject"] == other["subject"], "mismatched subjects")
    for name, digest in other["sha256"].items():
        require(tools["sha256"][name] == digest, f"different {name}")
    require(set(other["studies"]) == set(STUDIES)
            and all(s["passed"] is True for s in other["studies"].values()), "incomplete studies")
    for name in ("primary.tsv", "changes.tsv", "evidence.sha256"):
        require(sha(primary / name) == main["sha256"][name], f"changed {name}")
    require(len(table(primary / "primary.tsv")) == main["generated_totals"]["backend_results"], "lost verdicts")
    changes = table(primary / "changes.tsv")
    require(len(changes) == main["generated_totals"]["changed_verdicts"], "lost primary deltas")
    for backend in ("antt", "z3"):
        check(primary / "pairs", primary / "proofs", primary / "algebra", backend)
    require(evidence_totals(other["studies"]) == other["evidence_totals"], "changed supplementary totals")

    # Keep the build-specific receipt hashes, without local paths or temp file names.
    result = {
        "baseline": BASE, "audit": AUDIT, "subject": tools["subject_head"],
        "build": tools, "python": main["python"], "limits": main["limits"],
        "i686": {k: other["i686"][k] for k in ("probe", "sha256", "version")},
        "primary": {
            "inventory_sha256": PIN, "checks": main["checks"], "totals": main["generated_totals"],
            "locations_per_backend": {
                name: dict(functions=n, open_goals=g, sha256=h) for name, (n, g, h) in INVENTORY.items()
            },
            "sha256": {k: main["sha256"][k] for k in ("primary.tsv", "changes.tsv", "evidence.sha256")},
        },
        "supplementary": {
            "inventory_sha256": SUPPLEMENTARY_PIN, "totals": other["evidence_totals"],
            "studies": other["studies"],
        },
    }
    for folder in (main["subject"], main["audit_root"]):
        require(folder not in json.dumps(result), "unexpected local paths")
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--primary", type=Path, required=True)
    parser.add_argument("--supplementary", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True, help="new directory outside the raw results")
    args = parser.parse_args()
    result = summarize(args.primary, args.supplementary)
    args.out.mkdir(parents=True, exist_ok=False)
    (args.out / "audit.json").write_text(json.dumps(result, indent=2, sort_keys=True) + "\n")
    shutil.copyfile(args.primary / "changes.tsv", args.out / "changes.tsv")


if __name__ == "__main__":
    main()
