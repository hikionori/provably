#!/usr/bin/env python3
"""Time real CLI exports, then ask AnTT separately for declaration timings."""

import argparse
import json
import os
from pathlib import Path
import shutil
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parent))
from cases import require, ROOT
from run import digest, invoke, percentiles, tsv

SUBJECTS = {
    "withdraw": ("samples/valid.rs", 4),
    "twice": ("samples/induction.rs", 15),
    "residue": ("validation/correspondence/scalar/originals.rs", 22),
}


def counters(doc, count):
    """Only accept a fresh single-file observation of every exported goal."""
    require(doc["verdict"] == "accepted" and doc["module"] == "provably", doc["verdict"])
    require(doc["caught"] == [] and doc["stopped"] is None, "incomplete elaboration")
    require(doc["elaborated_this_run"] is True and doc["reused_declarations"] == 0,
            "previous elaboration reused")
    require(doc["holes"] == {"declarations": 0, "goals": 0}, "incomplete declarations")
    trust = doc["trust"]
    require(trust["native_extensions"] == ["nat"] and trust["on_trust_elsewhere"] == 0,
            "unexpected trusted dependencies")
    for key in ("assumed", "cached_with_natives", "native_warnings", "on_trust"):
        require(trust[key] == [], key)
    declarations = doc["declarations"]
    expected = [(f"goal{i}", "admitted") for i in range(count)]
    require([(d["name"], d["status"]) for d in declarations] == expected, "missing goal")
    totals = {}
    for field in ("elab_micros", "kernel_micros"):
        values = [d["counters"][field] for d in declarations]
        require(all(type(x) is int and x >= 0 for x in values), field)
        require(sum(values) == doc["counters"][field], "inconsistent declaration timers")
        totals[field] = sum(values)
    return totals


def run_once(root, name, tools, env, work):
    source, goals = SUBJECTS[name]
    bundle = work / "proof"
    cmd = [tools["cli"], "check", root / source, "--function", name, "--mode", "strict",
           "--no-cache", "--format", "json", "--timings", "--export", bundle]
    usage, out, err = invoke(cmd, work, env)
    require(usage["exit"] == 0 and not err, (out[:512], err[:512]))
    doc = json.loads(out)
    row, = doc["results"]
    require(row["function"] == name and row["obligations"] == goals and row["status"] == "Proven"
            and row["provenance"] == "KernelChecked" and row["evidence_level"] == "L5"
            and row["mode"] == "strict" and row["cached"] is False, row)
    require(doc["counts"]["artifact_serialization"] == 3 and doc["counts"]["antt_core"] == 1
            and doc["counts"]["vc_generation"] == goals and not doc["counts"]["missing_driver_timing"],
            doc["counts"])
    # A project report exposes the whole check time. File mode separately
    # exposes per-declaration time inside AnTT. This second run cannot grant
    # proof credit or read the exported core modules.
    src = work / "src"
    src.mkdir()
    cache = work / "new-core"
    cache.mkdir()
    shutil.copyfile(bundle / "Lib.antt", src / "Lib.antt")
    manifest = {"name": "provably", "mounts": {"std": str(Path(env["ANTT"]) / "lib")},
                "native-extensions": ["nat"]}
    (work / "antt-project.json").write_text(json.dumps(manifest))
    report, data, err = invoke([tools["antt"], "report", "src/Lib.antt"], work,
                               dict(env, ANTT_CACHE_DIR=str(cache)))
    require(report["exit"] == 0 and not err, (data[:512], err[:512]))
    stats = counters(json.loads(data), goals)
    times = doc["timings_us"]
    return {
        "function": name, "goals": goals, "proof_sha256": digest(src / "Lib.antt"),
        "export_wall_us": usage["wall_us"], "export_rss_kib": usage["rss_kib"],
        "project_us": times["antt"], "core_us": times["antt_core"],
        "serialization_us": times["artifact_serialization"],
        "file_wall_us": report["wall_us"], "file_elab_us": stats["elab_micros"],
        "file_admit_us": stats["kernel_micros"],
    }


def summarize(rows, runs):
    require(len(rows) == (runs + 1) * len(SUBJECTS), "incomplete schedule")
    for name, (_, count) in SUBJECTS.items():
        group = [s for s in rows if s["function"] == name]
        require([s["round"] for s in group] == list(range(runs + 1)), name)
        require(len({s["proof_sha256"] for s in group}) == 1 and all(s["goals"] == count for s in group),
                "proof source or goal count changed")
        summary = dict(function=name, goals=count, runs=runs)
        for metric in group[0]:
            if metric.endswith(("_us", "_kib")):
                median, p95 = percentiles([s[metric] for s in group[1:]])
                summary[f"{metric}_median"] = median
                summary[f"{metric}_p95"] = p95
        yield summary


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--subject", type=Path, default=ROOT)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--runs", type=int, default=21)
    args = parser.parse_args()
    require(args.runs > 0, "need at least one measured round")
    root = args.subject.resolve()
    antt = root / "target/tools/antt"
    tools = {"cli": root / "target/release/cargo-provably",
             "driver": root / "driver/target/release/provably-driver",
             "z3": root / "target/tools/z3/bin/z3",
             "antt": antt / "target/release/antt", "core": antt / "target/release/antt-core"}
    env = dict(os.environ, ANTT=str(antt), Z3=str(tools["z3"]),
               PROVABLY_DRIVER=str(tools["driver"]), CARGO_NET_OFFLINE="true")
    files = tools | {name: root / case[0] for name, case in SUBJECTS.items()}
    files["runner"] = Path(__file__)
    hashes = {k: digest(path) for k, path in files.items()}
    rows = []
    args.out.mkdir(parents=True)
    for i in range(args.runs + 1):
        keys = list(SUBJECTS)
        offset = i % len(keys)
        for name in keys[offset:] + keys[:offset]:
            with tempfile.TemporaryDirectory() as tmp:
                rows.append({"round": i, **run_once(root, name, tools, env, Path(tmp).resolve())})
    require(all(hashes[k] == digest(v) for k, v in files.items()), "inputs changed")
    totals = list(summarize(rows, args.runs))
    (args.out / "exports.tsv").write_text(tsv(rows))
    (args.out / "summary.tsv").write_text(tsv(totals))
    (args.out / "sha256.json").write_text(json.dumps(hashes, indent=2) + "\n")
    print(tsv(totals), end="")


if __name__ == "__main__":
    main()
