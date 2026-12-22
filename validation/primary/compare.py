"""Require exact coverage, proof context and native witnesses for each backend."""

import hashlib
import json
import re
from collections import Counter

from common import (
    BACKENDS,
    fingerprint,
    indexed,
    read,
    require,
    sha,
    table,
    write_table,
)

# SHA-256 of the function -> metadata map in the retained 9091d60 JSON.
# The original AnTT and Z3 maps are identical. They include the signed
# per-function obligation counts absent from the compact cases.tsv.
METADATA = {
    "differential": "7fe8168be1813e202ffcebcf6e6925323604e015292ef34bd4cf270b01a3b85c",
    "algebra": "1bfbd32897ae20132c376fc3dcf82cdd70462177ea2fd51b02a331fee683ea76",
}
CODES = {"Proven": "PV0000", "Disproven": "PV0001", "Unknown": "PV0002"}
SIGNED = range(-4, 5)
UNSIGNED = range(256)


def metadata(row):
    return {k: row[k] for k in ("obligations", "specification", "assumptions", "dependencies")}


def validate(row, backend, target, wanted):
    name = row["function"]
    label = f"{backend} {target} {name}"
    require(row["backend"] == backend and row["cached"] is False, label)
    require(row["mode"] == {"antt": "strict", "z3": "fast"}[backend], f"{label}: wrong mode")
    require(row["status"] == wanted and row["code"] == CODES[wanted],
            f"{label}: expected {wanted}, received {row['status']} {row['code']}")
    require(row["artifact"] is None and "evidence_level" not in row and "screening" not in row,
            f"{label}: unexpected proof evidence")
    require(row["span"]["file"] == target and row["message"], f"{label}: diagnostic mismatch")
    require(type(row["obligations"]) is int and row["obligations"] > 0, f"{label}: missing goals")
    spec = row["specification"]
    require(spec["ensures"] and row["assumptions"] == spec["requires"], f"{label}: clauses")
    for key in ("assumes", "decreases", "invariants", "loop_invariants", "types"):
        require(not spec[key], f"{label}: unexpected {key}")
    require(not spec.get("frames") and row["dependencies"] == (["set"] if name == "store_wrong" else []),
            f"{label}: additional premises")
    goals = row.get("open_goals", [])
    if wanted == "Proven":
        provenance = {"antt": "KernelChecked", "z3": "SolverVerified"}[backend]
        require(row["level"] == "L3" and not goals and row["counterexample"] is None
                and row["replay"] is None, f"{label}: incomplete proof")
    else:
        require(row["level"] is None and goals and row["counterexample"], f"{label}: missing model")
        require(len({g["index"] for g in goals}) == len(goals), f"{label}: duplicate open goal")
        for goal in goals:
            require(0 <= goal["index"] < row["obligations"] and goal["span"]["file"] == target,
                    f"{label}: wrong open goal")
        if wanted == "Disproven":
            provenance = "ConcreteCounterexample"
            require(row["replay"] and row["replay"]["outcome"] == "value", f"{label}: missing replay")
        else:
            provenance = "UnconfirmedCandidate"
            require(name == "store_wrong" and row["replay"] is None, f"{label}: unexpected open result")
    require(row["provenance"] == provenance, f"{label}: wrong provenance")


def report(path, rc, backend, target, wanted, omitted=()):
    data = read(path)
    require(type(data["schema_version"]) is int and data["schema_version"] == 1, f"{path}: schema")
    rows = indexed(data["results"], "function")
    require(rows.keys() == wanted.keys(), f"{path}: changed selection {rows.keys() ^ wanted.keys()}")
    proven = sum(state == "Proven" for state in wanted.values())
    require(type(rc) is int and rc == int(proven != len(wanted)), f"{path}: unexpected exit {rc}")
    cov, = data["coverage"]
    expected = dict(target=target, target_triple="x86_64-unknown-linux-gnu", features=[],
                    pointer_width=64, discovered=len(rows) + len(omitted),
                    annotated=len(rows) + len(omitted), checked=len(rows), proven=proven)
    require(all(type(cov[k]) is type(v) and cov[k] == v for k, v in expected.items())
            and sorted(cov["omitted"]) == sorted(omitted),
            f"{path}: incorrect coverage {cov}")
    for fn, row in rows.items():
        validate(row, backend, target, wanted[fn])
    return rows


def captured(ctx, raw, source, backend, wanted, flags, *, selection=None, omitted=()):
    key = selection or source.stem
    receipt = read(ctx.out / "receipts" / f"{key}.{backend}.json")
    command = ["provably", "check", source.name, "--backend", backend, "--format", "json", *flags]
    require(receipt["args"] == command and receipt["cli"] == str(ctx.cli), f"{raw}: changed invocation")
    require(sha(raw) == receipt["stdout_sha256"], f"{raw}: report changed")
    require(sha(source) == receipt["source_sha256"] == receipt["after_sha256"], f"{source}: changed")
    return report(raw, receipt["exit_code"], backend, source.name, wanted, omitted)


def inputs(model, domains):
    names = ("x", "y")[:len(domains)]
    require(set(model) == set(names), f"unexpected model {model}")
    index = 0
    coords = []
    for key, domain in zip(names, domains, strict=True):
        value = model[key]
        require(isinstance(value, str) and re.fullmatch(r"0|-?[1-9][0-9]*", value), model)
        n = int(value)
        require(n in domain, f"out-of-domain model {model}")
        coords.append(n)
        index = index * len(domain) + domain.index(n)
    return coords, index


def literal(value, ty):
    if ty == "bool":
        require(value in (0, 1), "invalid Boolean")
        return ("false", "true")[value]
    return f"{value}{ty}"


def witness(row, domains, expected, actual, arg_type, return_type):
    """Look up a replay by its model, independent of both verifiers' chosen input."""
    coords, i = inputs(row["counterexample"], domains)
    before, after = expected[i], actual[i]
    name = row["function"]
    require(before != after, f"{name}{coords}: reported model satisfies contract")
    replay = row["replay"]
    require(replay["outcome"] == "value" and replay["arguments"] == [f"{n}{arg_type}" for n in coords],
            f"{name}: inconsistent replay arguments or outcome")
    require(replay["value"] == literal(after, return_type), f"{name}: replay differs from Rust")
    require(replay["z3_unique_result"] == literal(before, return_type),
            f"{name}: wrong claimed expectation")
    return ",".join(map(str, [*coords, int(before), int(after)]))


def comparison(group, case_id, row, before, confirmation="", **extra):
    return dict(study=group, case=case_id, function=row["function"], backend=row["backend"],
                old=before, new=row["status"], code=row["code"], mode=row["mode"],
                provenance=row["provenance"], obligations=row["obligations"], witness=confirmation, **extra)


def differential(ctx):
    folder, spool = ctx.out / "pairs", ctx.out / "proofs"
    baseline = indexed(table(ctx.audit / "evidence/pair_verdicts.csv"), "function")
    manifest = indexed(table(folder / "manifest.csv"), "function")
    require(len(manifest) == 2000 and manifest.keys() == baseline.keys(), "unsigned selection changed")
    for name in ("manifest.csv", "summary.json"):
        require(sha(folder / name) == sha(ctx.audit / "differential" / name), f"changed {name}")
    summary = read(folder / "summary.json")
    for category in ("evidence_sha256", "table_sha256"):
        for name, expected in summary[category].items():
            require(sha(folder / name) == expected, f"changed {name}")
    oracle, invalid = [memoryview((folder / f).read_bytes()) for f in ("oracle.bin", "invalid.bin")]
    groups = {}
    for fn, item in manifest.items():
        mutant = item["variant"] == "invalid"
        groups.setdefault(item["file"], {})[fn] = "Disproven" if mutant else "Proven"
        for key in ("variant", "case_id", "family"):
            require(item[key] == baseline[fn][key], f"{fn}: unsigned {key} changed")
    result = []
    for backend in BACKENDS:
        files = {str(p.relative_to(spool / backend).with_suffix(".rs"))
                 for p in (spool / backend).rglob("*.stdout")}
        require(files == groups.keys(), f"unexpected {backend} unsigned reports")
        for file, wanted in sorted(groups.items()):
            prefix = spool / backend / file
            rec = read(prefix.with_suffix(".json"))
            raw = prefix.with_suffix(".stdout")
            require(read(raw) == rec["report"] and rec["source_sha256"] == sha(folder / file),
                    f"{file}: report or source changed")
            rows = report(raw, rec["exit_code"], backend, file, wanted)
            for fn, row in rows.items():
                item, old = manifest[fn], baseline[fn]
                require(row["obligations"] == int(old[backend + "_goals"]), f"{fn}: changed obligations")
                prior = checked = ""
                if wanted[fn] == "Disproven":
                    start = int(item["case_id"]) * 65536
                    expected, actual = oracle[start:start+65536], invalid[start:start+65536]
                    checked = witness(row, (UNSIGNED, UNSIGNED), expected, actual, "u8", item["return_type"])
                    coords, i = inputs(json.loads(old[backend + "_input"]), (UNSIGNED, UNSIGNED))
                    require(expected[i] != actual[i], f"{fn}: old witness no longer fails")
                    prior = ",".join(map(str, [*coords, expected[i], actual[i]]))
                result.append(comparison("differential", item["case_id"], row, old[backend], checked,
                                         old_witness=prior, family=item["family"], source_sha256=item["source_sha256"],
                                         input_count=65536, violations=int(item["mismatches"]),
                                         table_sha256=item["actual_sha256"], context=metadata(row)))
    return result


def signed_tables(data, case):
    start = 162 * int(case)
    require(start >= 0 and start + 162 <= len(data), f"missing signed table {case}")
    return memoryview(data)[start:start+162].cast("b")[:81], memoryview(data)[start+81:start+162].cast("b")


def algebra(ctx):
    work, out = ctx.out / "algebra", ctx.out / "algebra-results"
    old = ctx.audit / "algebra/results"
    summary, previous = read(out / "summary.json"), read(old / "summary.json")
    for key, val in previous.items():
        if key not in ("backends", "flagged_rows"):
            require(summary[key] == val, f"signed {key} changed")
    require(summary["flagged_rows"] == 0, "flagged signed results")
    data = (work / "compiled.bin").read_bytes()
    hashes = previous["sha256"]
    require(hashlib.sha256(data).hexdigest() == hashes["compiled_returns_and_oracle"], "signed Rust tables")
    stems = [f"pairs_{n:04d}" for n in range(0, 1024, 32)]
    files = {p.name for p in work.glob("pairs_*")}
    require(files == {f"{name}.{ext}" for name in stems for ext in ("rs", "antt.json", "z3.json")},
            "incomplete signed batch inventory")
    source = b"\n".join((work / f"{name}.rs").read_bytes() for name in stems)
    require(hashlib.sha256(source).hexdigest() == hashes["all_source"], "signed source changed")
    baseline = indexed(table(old / "cases.tsv"), "case")
    current = indexed(table(out / "cases.tsv"), "case")
    require(len(current) == 1024 and current.keys() == baseline.keys(), "signed selection changed")
    result = []
    for i, stem in enumerate(stems):
        src = work / f"{stem}.rs"
        source_hash = sha(src)
        names = {f"a{n:04d}_{tag}": status for n in range(i * 32, (i + 1) * 32)
                 for tag, status in (("ok", "Proven"), ("edit", "Disproven"))}
        for backend in BACKENDS:
            rows = captured(ctx, work / f"{stem}.{backend}.json", src, backend, names,
                            ["--no-cache", "--jobs", str(ctx.workers)])
            for fn, row in rows.items():
                case, tag = fn[1:].split("_")
                old_case, new_case = baseline[case], current[case]
                for key in ("family", "violations", "first_x,y,expected,actual"):
                    require(old_case[key] == new_case[key], f"{fn}: changed {key}")
                before = old_case[backend + "_" + tag]
                require(new_case[backend + "_" + tag] == row["status"], f"{fn}: changed status table")
                expected, actual = signed_tables(data, case)
                prior = checked = ""
                if tag == "edit":
                    checked = witness(row, (SIGNED, SIGNED), expected, actual, "i8", "i8")
                    key = backend + "_x,y,expected,actual"
                    require(new_case[key] == checked, f"{fn}: inconsistent compact witness")
                    if before == "Disproven":
                        prior = old_case[key]
                        x, y, required, returned = map(int, old_case[key].split(","))
                        _, k = inputs({"x": str(x), "y": str(y)}, (SIGNED, SIGNED))
                        require(required == expected[k] != actual[k] == returned, f"{fn}: old replay changed")
                vector = expected if tag == "ok" else actual
                result.append(comparison("algebra", case, row, before, checked, old_witness=prior, family=old_case["family"],
                                         source_sha256=source_hash, input_count=81,
                                         violations=int(old_case["violations"]) if tag == "edit" else 0,
                                         table_sha256=hashlib.sha256(vector).hexdigest(), context=metadata(row)))
    return result


def primary(rows, out):
    changes = [r for r in rows if r["old"] != r["new"]]
    context = {}
    for study, count in (("differential", 2000), ("algebra", 2048)):
        for backend in BACKENDS:
            group = [r for r in rows if r["study"] == study and r["backend"] == backend]
            require(len(indexed(group, "function")) == count, f"wrong {study} {backend} count")
            pin = fingerprint({r["function"]: r["context"] for r in group})
            require(pin == METADATA[study], f"{study} {backend}: changed proof context {pin}")
            context[study] = pin
    for r in rows:
        del r["context"]
        r["variant"] = "mutant" if r["violations"] else "control"
        require((r["old"] == "Disproven") == bool(r["old_witness"]), "historical witness mismatch")
        require((r["new"] == "Disproven") == bool(r["witness"]) == bool(r["violations"]),
                f"{r['function']}: missing violation or replay")
    write_table(out / "primary.tsv", rows)
    if changes:
        write_table(out / "changes.tsv", changes)
    transitions = Counter((r["study"], r["backend"], r["old"], r["new"]) for r in changes)
    require(transitions == {("differential", "antt", "Unknown", "Proven"): 40,
                            ("algebra", "antt", "InternalError", "Disproven"): 12}, transitions)
    variants = [r for r in rows if r["backend"] == "antt"]
    require(len(indexed(variants, "function")) == len({r["table_sha256"] for r in variants}) == 4048,
            "duplicate primary function or table")
    totals = dict(function_variants=len(variants), backend_results=len(rows),
                  pairs=len({(r["study"], r["case"]) for r in variants}),
                  wrong_bodies=sum(r["violations"] > 0 for r in variants),
                  compiled_comparisons=sum(r["input_count"] for r in variants),
                  wrong_returns=sum(r["violations"] for r in variants),
                  confirmed_replays=sum(bool(r["witness"]) for r in rows))
    require(totals == dict(function_variants=4048, backend_results=8096, pairs=2024, wrong_bodies=2024,
                           compiled_comparisons=131237888, wrong_returns=16691685, confirmed_replays=4048),
            f"incomplete primary run {totals}")
    totals.update(metadata_sha256=context, changed_verdicts=len(changes),
                  historical_witnesses_checked=sum(bool(r["old_witness"]) for r in rows),
                  studies=list(METADATA),
                  antt_unknown_to_proven=40, antt_internal_error_to_disproven=12,
                  verdicts={b: Counter(r["new"] for r in rows if r["backend"] == b) for b in BACKENDS},
                  provenance=Counter(r["provenance"] for r in rows),
                  obligations={b: sum(r["obligations"] for r in rows if r["backend"] == b) for b in BACKENDS})
    return totals
