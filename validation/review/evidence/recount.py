"""Recount the historical primary results without importing either validator."""

import argparse
from collections import Counter
import csv
from hashlib import sha256
import json
from pathlib import Path
import re

ENGINES = ("antt", "z3")
SOURCE = re.compile(
    r"(?P<attrs>(?:^#\[provably::\w+\(.+\)\]\n)+)"
    r"^pub fn (?P<name>\w+)\(x: (?P<ty>[iu]8), y: (?P=ty)\) -> (?P<result>\w+) ", re.M
)


def check(ok, *details):
    if not ok:
        raise ValueError(details)


def read(path):
    return json.loads(path.read_bytes())


def rows(path, field):
    with path.open(newline="") as stream:
        data = list(csv.DictReader(stream, delimiter="\t" if path.suffix == ".tsv" else ","))
    result = {r[field]: r for r in data}
    check(len(result) == len(data), path)
    return result


def compact(s):
    return "".join(s.split())


def witness(r, good, bad, arg, result):
    def literal(value):
        if result == "bool":
            check(value in (0, 1), value)
            return ("false", "true")[value]
        return f"{value}{result}"

    model = r["counterexample"]
    check(set(model) == {"x", "y"}, model)
    x, y = int(model["x"]), int(model["y"])
    domain = range(256) if arg == "u8" else range(-4, 5)
    k = domain.index(x) * len(domain) + domain.index(y)
    p = r["replay"]
    check(good[k] != bad[k] and p["outcome"] == "value" and
          p["arguments"] == [f"{x}{arg}", f"{y}{arg}"] and
          p["value"] == literal(bad[k]) and p["z3_unique_result"] == literal(good[k]), r["function"], p)
    return f"{x},{y},{good[k]},{bad[k]}"


def recount(audit, unsigned, reports, signed):
    manifest = rows(audit / "differential/manifest.csv", "function")
    old = rows(audit / "evidence/pair_verdicts.csv", "function")
    algebra = rows(audit / "algebra/results/cases.tsv", "case")
    check(old.keys() == manifest.keys() and len(old) == 2000 and len(algebra) == 1024, "case count")
    counts = Counter()
    distinct = set()
    combined = sha256()
    # Read the retained tables in case order. Only the control/oracle and the
    # edit are stored. The frozen annotated runs provide separate table hashes.
    with (unsigned / "oracle.bin").open("rb") as ref, (unsigned / "invalid.bin").open("rb") as edit:
        for i in range(1000):
            good, bad = ref.read(65536), edit.read(65536)
            check(len(good) == len(bad) == 65536, i)
            for values in (good, bad):
                combined.update(values)
                distinct.add(sha256(values).digest())
            mismatches = sum(a != b for a, b in zip(good, bad, strict=True))
            records = [r for r in manifest.values() if int(r["case_id"]) == i]
            record, = [r for r in records if r["variant"] == "invalid"]
            check(len(records) == 2 and mismatches == int(record["mismatches"]) > 0, i)
            counts["unsigned_differences"] += mismatches
        check(not ref.read(1) and not edit.read(1), "surplus table")
    for profile in ("capture", "optimized"):
        expected = read(audit / f"evidence/compiled_{profile}.json")
        check(combined.hexdigest() == expected["tables_sha256"], profile)
    data = (signed / "compiled.bin").read_bytes()
    sources = sorted(signed.glob("pairs_*.rs"))
    pins = read(audit / "algebra/results/summary.json")["sha256"]
    check(len(data) == 165888 and sha256(data).hexdigest() == pins["compiled_returns_and_oracle"], "i8")
    check(sha256(b"\n".join(p.read_bytes() for p in sources)).hexdigest() == pins["all_source"], "sources")
    for i in range(1024):
        good, bad = data[i * 162:i * 162 + 81], data[i * 162 + 81:(i + 1) * 162]
        distinct.update(sha256(b).digest() for b in (good, bad))
        mismatches = sum(a != b for a, b in zip(good, bad, strict=True))
        check(mismatches == int(algebra[f"{i:04d}"]["violations"]) > 0, i)
        counts["signed_differences"] += mismatches
    check(len(distinct) == 4048, "duplicate return table")
    check(counts == {"unsigned_differences": 16637124, "signed_differences": 54561}, counts)
    print(dict(counts), "distinct return tables", len(distinct))

    for group, files in (("differential", sorted(unsigned.glob("*/*.rs"))), ("algebra", sources)):
        byte = group == "differential"
        expected_names = set(manifest) if byte else {f"a{i}_{s}" for i in algebra for s in ("ok", "edit")}
        for engine in ENGINES:
            context, contracts, outcomes = {}, {}, Counter()
            for src in files:
                fname = src.relative_to(unsigned) if byte else Path(src.name)
                raw = ((reports / engine / fname).with_suffix(".stdout") if byte else
                       src.with_suffix(f".{engine}.json"))
                decls = {m["name"]: m for m in SOURCE.finditer(src.read_text())}
                for r in read(raw)["results"]:
                    name = r["function"]
                    check(name not in context and r["backend"] == engine and r["cached"] is False, name)
                    context[name] = {k: r[k] for k in ("specification", "assumptions", "dependencies", "obligations")}
                    decl = decls.pop(name)
                    attrs = decl["attrs"]
                    for clause in ("requires", "ensures"):
                        text = re.findall(r"#\[provably::" + clause + r"\((.+)\)\]", attrs)
                        check(list(map(compact, text)) == list(map(compact, r["specification"][clause])), name)
                    if byte:
                        record = manifest[name]
                        check(str(fname) == record["file"] and sha256(src.read_bytes()).hexdigest()
                              == record["source_sha256"], name)
                        case = record["case_id"]
                        wanted = old[name][engine]
                        negative = record["variant"] == "invalid"
                    else:
                        case, tag = name[1:].split("_")
                        wanted = algebra[case][f"{engine}_{tag}"]
                        negative = tag == "edit"
                    check(contracts.setdefault(case, attrs) == attrs, case, "changed contract")
                    check(r["status"] == wanted and wanted in (("Disproven", "InternalError") if negative
                          else ("Proven", "Unknown")), name, wanted)
                    outcomes[wanted] += 1
                    if wanted != "Disproven":
                        check(r["replay"] is None, name)
                        continue
                    if byte:
                        tables = []
                        for file in ("oracle.bin", "invalid.bin"):
                            with (unsigned / file).open("rb") as stream:
                                stream.seek(int(case) * 65536)
                                tables.append(stream.read(65536))
                        check(json.loads(old[name][engine + "_input"]) == r["counterexample"], name)
                    else:
                        offset = int(case) * 162
                        values = memoryview(data)[offset:offset + 162].cast("b")
                        tables = values[:81], values[81:]
                    result = witness(r, *tables, decl["ty"], decl["result"])
                    if not byte:
                        check(result == algebra[case][engine + "_x,y,expected,actual"], name)
                check(not decls, "unreported functions", list(decls))
            check(context.keys() == expected_names and len(contracts) * 2 == len(context), "missing pair")
            print(group, engine, dict(outcomes), sum(r["obligations"] for r in context.values()), "goals",
                  sha256(json.dumps(context, sort_keys=True, separators=(",", ":")).encode()).hexdigest())
            counts["replays"] += outcomes["Disproven"]
    check(counts["replays"] == 4036, counts)
    print(counts["replays"], "historical replays matched")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for directory in ("audit", "unsigned", "reports", "signed"):
        parser.add_argument("--" + directory, type=Path, required=True)
    recount(**vars(parser.parse_args()))
