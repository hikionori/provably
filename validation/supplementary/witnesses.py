"""Validate raw report identities, replay data and independently compiled witnesses."""

from ast import literal_eval
from collections import Counter
import csv
import json
from pathlib import Path
import re
import subprocess
import tempfile

import candidates
from frozen import ENGINES, ISOLATED, module, parse_json, require, sha256

CODES = {"Proven": "PV0000", "Disproven": "PV0001", "Unknown": "PV0002",
         "Unsupported": "PV0003", "Blocked": "PV0004"}
MODES = {"antt": ("strict", "KernelChecked"), "z3": ("fast", "SolverVerified")}
PAIRS = {"arithmetic": ("_original", "_mutant"), "frontend": ("_ok", "_bad"),
         "sequences": ("", "_alt"), "formulas": ("", "_bad")}


def receipt_reports(study, root, env):
    """Read the CLI's original bytes independently of the frozen table writers."""
    folder = root.parent / "receipts" / study
    packets = []
    for i, path in enumerate(sorted(folder.glob("*.json"))):
        record = parse_json(path.read_text())
        args = record["args"]
        require(path.stem == f"{i:03d}" and record["cli"] == str(Path(env["PROVABLY_RELEASE"]) / "cargo-provably")
                and args[:2] == ["provably", "check"] and args.count("--backend") == 1
                and args.count("--format") == 1 and args[args.index("--format") + 1] == "json"
                and (study == "incremental" or "--no-cache" in args), f"{path}: unexpected command")
        engine = args[args.index("--backend") + 1]
        require(engine in ENGINES and record["before"] and record["before"] == record["after"],
                f"{path}: changed source or backend")
        for suffix in ("stdout", "stderr"):
            require(sha256(path.with_suffix("." + suffix)) == record[suffix + "_sha256"],
                    f"{path}: {suffix} changed")
        doc = parse_json(path.with_suffix(".stdout").read_text())
        rows = doc["results"]
        require(type(doc["schema_version"]) is int and doc["schema_version"] == 1
                and rows and all(r["backend"] == engine for r in rows), f"{path}: invalid report")
        failures = {r["status"] for r in rows} - {"Proven"}
        code = 2 if failures & {"Unsupported", "Blocked", "InternalError"} else int(bool(failures))
        require(type(record["exit_code"]) is int and record["exit_code"] == code,
                f"{path}: expected exit {code}")
        if args[2].endswith(".rs"):
            cover, = doc["coverage"]
            require(cover["target"] == args[2] and set(record["before"]) == {args[2]},
                    f"{path}: wrong standalone source")
        group = ""
        if study == "recurrences":
            group = Path(args[2]).stem
        if study == "pointers":
            group = args[args.index("--target") + 1]
        packets.append((group, engine, doc))
    require(packets, f"{study}: missing CLI receipts")
    return packets


def match_receipts(study, root, packets):
    """Include isolated checks. The blind runner rewrites JSON whitespace."""
    reports = [doc for _, _, doc in raw_reports(study, root)]
    for case in ISOLATED.get(study, ()):
        reports.extend(doc for _, _, doc in raw_reports(study, root / "isolated" / case))
    if study == "ownership":
        reports.extend(parse_json(p.read_text()) for p in (root / "raw").glob("*.json")
                       if ".all." not in p.name)
    require(Counter(json.dumps(d, sort_keys=True) for d in reports) ==
            Counter(json.dumps(d, sort_keys=True) for _, _, d in packets),
            f"{study}: retained reports differ from CLI receipts")


def raw_reports(name, root):
    """Reconcile all raw report names, including isolated blind selections."""
    if name == "replication":
        lines = (root / "observed/reports.jsonl").read_text().splitlines()
        expected = [(f"case_{i}", e) for i in range(1, 8) for e in ENGINES]
        for (case, engine), line in zip(expected, lines, strict=True):
            yield case, engine, parse_json(line)
        return
    if name == "incremental":
        for path in (root / "raw").glob("*/*.json"):
            backend = "z3" if path.stem in ("shared", "repeat", "cold", "no_cache") else "antt"
            yield f"{path.parent.name}/{path.stem}", backend, parse_json(path.read_text())
        return
    for engine in ENGINES:
        glob = {"frontend": "*/", "generics": "*/", "composition": "*/",
                "parametric": "raw/*/*/", "ownership": "raw/*.all.", "formulas": "raw/*_"}
        for path in root.glob(glob.get(name, "") + engine + ".json"):
            group = ""
            if name == "formulas":
                group = path.stem.removesuffix("_" + engine)
            elif name == "ownership":
                group = path.name.split(".")[0] + ".rs"
            elif name == "parametric":
                group = str(path.parent.relative_to(root / "raw"))
            elif name in ("generics", "composition"):
                group = path.parent.name
            yield group, engine, parse_json(path.read_text())


def validate_result(key, row, status, study, valid_control):
    """Require real proof obligations, or a reason and usable evidence for refusal."""
    code = CODES[status]
    if study == "premises" and status == "Blocked":
        code = "PV0006"
    require(row["status"] == status and row["code"] == code and row["backend"] == key[2],
            f"{key}: expected {status} {code}, got {row['status']} {row['code']}")
    mode, proof = MODES[key[2]]
    provenance = {"Proven": proof, "Disproven": "ConcreteCounterexample",
                  "Unknown": "Unknown" if valid_control else "UnconfirmedCandidate"}.get(status, status)
    require(row.get("mode") == mode and row.get("provenance") == provenance and "screening" not in row,
            f"{key}: inconsistent mode or provenance")
    require(row["cached"] is False or (row["cached"] is True and study == "incremental" and
            key[2] == "z3" and status == "Proven"), f"{key}: unexpected cache hit")
    spec = row["specification"]
    require(row["assumptions"] == spec["requires"] + spec["assumes"], f"{key}: assumptions")
    if (study == "incremental" and key[0].endswith(("/export", "/against")) and key[1] == "adjusted"
            and status == "Proven"):
        require(row.get("evidence_level") == "L5" and row["artifact"] == "../proof", f"{key}: missing artifact")
    else:
        require(row["artifact"] is None and "evidence_level" not in row, f"{key}: unexpected artifact")
    if status in ("Proven", "Disproven", "Unknown"):
        require(type(row["obligations"]) is int and row["obligations"] > 0 and spec["ensures"],
                f"{key}: missing contract or obligations")
    if study != "premises":
        assumes = ["d != 0"] if study == "composition" and key[1] == "quotient" else []
        require(row["specification"]["assumes"] == assumes, f"{key}: changed assumptions")
    replay, model = row["replay"], row["counterexample"]
    goals = row.get("open_goals", [])
    require(bool(replay) if status == "Disproven" else replay is None, f"{key}: missing or unexpected replay")
    if status != "Proven":
        require(row["level"] is None, f"{key}: unexpected proof level")
    if status in ("Unsupported", "Blocked"):
        require(model is None and not goals, f"{key}: unexpected model or open goal")
    if status == "Proven":
        require(row["obligations"] > 0 and row["level"] in ("L3", "L4") and not goals
                and model is None, f"{key}: incomplete proof evidence")
    if status in ("Unknown", "Disproven"):
        require(goals and all(type(g["index"]) is int and 0 <= g["index"] < row["obligations"] for g in goals)
                and len({g["index"] for g in goals}) == len(goals), f"{key}: missing or invalid open obligation")
        require(bool(model) != valid_control, f"{key}: missing or unexpected candidate")
    if status == "Unknown":
        require("no confirmed counterexample" in row["message"], f"{key}: {row['message']}")
        if not valid_control and study in ("ownership", "sequences", "generics", "parametric", "replication"):
            require("replay unavailable" in row["message"], f"{key}: {row['message']}")
    if replay:
        signature = row["specification"]["signature"]
        params = re.findall(r'(\w+): (?:Int\("([^"]+)"\)|Bool)', signature)
        require(params and set(model) == {n for n, _ in params}, f"{key}: wrong counterexample keys")
        args = [model[n] + ty for n, ty in params]
        require(args == replay["arguments"] and all(
            re.fullmatch(r"-?\d+[iu](?:8|16|32|64|128|size)|true|false", v) for v in args),
            f"{key}: invalid replay arguments")
        result = re.search(r'-> (?:Int\("([^"]+)"\)|Bool)', signature)
        require(result, f"{key}: missing replay return type")
        pattern = r"-?\d+" + result[1] if result[1] else "true|false"
        for field in ("value", "z3_unique_result"):
            if replay.get(field) is not None:
                require(re.fullmatch(pattern, replay[field]), f"{key}: mistyped replay {field}")
        require(replay.get("z3_unique_result") is not None and
                ((replay["outcome"] == "panic" and replay["value"] is None) or
                 (replay["outcome"] == "value" and replay["value"] is not None and
                  replay["value"] != replay["z3_unique_result"])), f"{key}: incomplete replay")


def indexed_reports(study, root, expected, *, packets=None):
    actual = {}
    reports = raw_reports(study, root) if packets is None else packets
    for group, engine, doc in reports:
        results = doc["results"]
        require(results, f"{study}/{group}/{engine}: empty report")
        if study == "incremental":
            targets = {r["function"].rsplit("::", 1)[0]: r for r in results}
            require(len(doc["coverage"]) == len(targets) == 2 and
                    {c["target"] for c in doc["coverage"]} == targets.keys(), f"{group}: Cargo targets")
            for cov in doc["coverage"]:
                target = targets[cov["target"]]
                require(cov["checked"] == cov["discovered"] == cov["annotated"] == 1
                        and not cov["omitted"] and cov["target_triple"] == "x86_64-unknown-linux-gnu"
                        and cov["pointer_width"] == 64 and cov["proven"] == int(target["status"] == "Proven"),
                        f"Invalid incremental coverage for {group}: {cov}")
        else:
            cov, = doc["coverage"]
            omitted = []
            target = group if study == "pointers" else "x86_64-unknown-linux-gnu"
            width = {"x86_64-unknown-linux-gnu": 64, "i686-unknown-linux-gnu": 32}[target]
            if study == "replication" and group in {f"case_{i}" for i in range(1, 6)}:
                omitted = sorted({f"case_{i}" for i in range(1, 6)} - {group})
            require(cov["checked"] == len(results) and sorted(cov["omitted"]) == omitted
                    and cov["annotated"] == cov["discovered"] == len(results) + len(omitted)
                    and cov["target_triple"] == target and cov["pointer_width"] == width
                    and cov["proven"] == sum(r["status"] == "Proven" for r in results),
                    f"Invalid coverage for {group} {engine}: {cov}")
        for row in results:
            fn = row["function"]
            if study in ("incremental", "pointers"):
                fn = fn.split("::")[-1]
            key = group, fn, engine
            require(key in expected and key not in actual, f"{study}: duplicate or unexpected {key}")
            valid = engine == "antt" and expected.get((group, fn, "z3")) == "Proven"
            validate_result(key, row, expected[key], study, valid)
            actual[key] = row
    require(actual.keys() == expected.keys(), f"{study}: missing reports {expected.keys() - actual.keys()}")
    for (group, fn, engine), row in actual.items():
        if engine == "antt" and study != "incremental":
            other = actual[group, fn, "z3"]
            for field in ("specification", "obligations", "dependencies"):
                require(row[field] == other[field], f"{study}/{group}/{fn}: mismatched {field}")
        # Require every unchanged control/edit contract even for the studies
        # whose original harness checked only status and native observations.
        if study in PAIRS:
            good, bad = PAIRS[study]
            if fn.endswith(bad):
                control = fn.removesuffix(bad) + good
                spec = dict(row["specification"])
                spec["signature"] = spec["signature"].replace(fn, control, 1)
                require(spec == actual[group, control, engine]["specification"], f"{study}/{fn}: changed contract")
    return actual


def isolated(study, audit, root, expected):
    for case in ISOLATED.get(study, ()):
        pair = {case + "_ok", case + "_bad"} if study == "frontend" else {case, case + "_alt"}
        indexed_reports(study, root / "isolated" / case, {k: v for k, v in expected.items() if k[1] in pair})
    if study == "ownership":
        refs = parse_json((audit / study / "diagnostics.json").read_text())
        latest = parse_json((root / "diagnostics.json").read_text())
        require(refs.keys() == latest.keys(), "ownership: single-function inventory changed")
        for fn in refs:
            for engine in ENGINES:
                entry = latest[fn][engine]
                source = "cases" if fn == "point_array_wrong" else "reduction"
                doc = parse_json((root / "raw" / f"{source}.{fn}.{engine}.json").read_text())
                require([r["function"] for r in doc["results"]] == entry["single_functions"] ==
                        refs[fn][engine]["single_functions"] and entry["same_message"] and
                        entry["single_exit"] == entry["batch_exit"] == 1, f"isolated {fn} {engine}")
                for row in doc["results"]:
                    key = source + ".rs", row["function"], engine
                    validate_result(key, row, expected[key], study, False)
    if study == "replication":
        with (root / "observed/statuses.tsv").open(newline="") as stream:
            for r in csv.DictReader(stream, delimiter="\t"):
                case, backend = r["subject"], r["backend"]
                passed = expected[case, case, backend] == "Proven"
                require(r["code"] == CODES[r["status"]] and int(r["exit"]) == int(not passed),
                        f"invalid blind selection status for {case}/{backend}")


def state_probe(fn, model):
    """Re-execute the five old S4 state cases and the related byte-array reductions."""
    if fn in ("case_7", "keep_alt"):
        length, n = int(model["a.len"]), int(model["n"])
        require(0 <= n <= 3 and 0 <= length <= 3, (fn, length, n))
        values = [model[f"a[{i}]"] for i in range(length)]
        require(all(v in ("true", "false") for v in values), (fn, values))
        return f"""{{
    let mut a = vec![{", ".join(values)}];
    let prefix = a[..{min(length, n)}].to_vec();
    let result = {fn}(&mut a, {n});
    assert_eq!(a, prefix);
    assert_ne!(result, prefix.windows(2).all(|w| w[0] == w[1]));
}}"""
    i = int(model["i"])
    require(i in (0, 1), (fn, i))
    if fn == "point_array_wrong":
        pts = [[int(model[f"p[{j}].{k}"]) for k in ("x", "y")] for j in range(2)]
        return f"""{{
    let mut expected = {pts};
    let mut p = expected.map(|[x,y]| Point {{ x, y }});
    expected[{i}].swap(0, 1);
    point_array_wrong(&mut p, {i});
    assert_ne!(p.map(|v| [v.x, v.y]), expected);
}}"""
    values = [int(model[f"p[{j}]"]) for j in range(2)]
    return f"""{{
    let mut p = {values};
    let mut expected = p;
    expected[{i}] = 7;
    {fn}(&mut p, {i});
    assert_ne!(p, expected);
}}"""


def scalar(value):
    if value in ("true", "false"):
        return value == "true"
    return int(re.sub(r"[iu](?:8|16|32|64|128|size)$", "", value))


def extra_replays(study, audit, root, records, env):
    """Complete replay checks for studies whose frozen runner checked only the first violation."""
    folder = audit / study
    if study == "formulas":
        formulas = module(folder / "run.py")
        sources = [group + ".rs" for group in formulas.GROUPS]
    elif study == "ownership":
        sources = ["cases.rs", "reduction.rs"]
    elif study == "replication":
        sources = ["values.rs", "array.rs", "trim.rs"]
    elif study == "sequences":
        sources = ["test.rs"]
    elif study == "premises":
        sources = ["sample.rs"]
        observations = parse_json((root / "results.json").read_text())["cases"]
    elif study in ("generics", "parametric"):
        sources = []
    else:
        return {}

    lines = [f'include!({json.dumps(str(folder / s), ensure_ascii=False)});' for s in sources]
    lines.append("fn main() {")
    checks = Counter()
    for key, row in records.items():
        group, fn, engine = key
        if study not in ("generics", "parametric"):
            require(re.fullmatch(r"\w+", fn), key)
        if row["status"] == "Unknown":
            lines.append(f"// {engine} {fn}")
        if fn in {"case_6", "case_7", "keep_alt", "point_array_wrong", "store_wrong",
                  "inline_wrong", "together_wrong"}:
            lines.append(state_probe(fn, row["counterexample"]))
            checks["state_candidates_confirmed"] += 1
        elif row["status"] == "Unknown":
            model = row["counterexample"]
            if study in ("ownership", "sequences"):
                if study == "ownership":
                    lines.append(candidates.ownership(fn, model))
                else:
                    lines.append(candidates.sequence(fn, model))
                checks["paired_candidates_confirmed"] += 1
            elif study in ("generics", "parametric") and group not in ("tick_req", "stretch/narrow"):
                lines.append(candidates.dispatch(study, group, fn, model, root))
                checks["dispatch_candidates_confirmed"] += 1
        if row["status"] != "Disproven":
            continue
        replay = row["replay"]
        args = tuple(map(scalar, replay["arguments"]))
        if study == "formulas":
            label = fn.removesuffix("_bad")
            types, oracle = formulas.GROUPS[group][label]
            require(all(x in formulas.DOMAINS[t][0] for t, x in zip(types, args, strict=True))
                    and (label not in formulas.GUARDS or formulas.GUARDS[label][0](*args)), key)
            expected = oracle(*args)
        elif study == "ownership":
            x, y, *tail = args
            expected = {"local_pair_wrong": y, "scalar_rebind_wrong": x, "local_calls_wrong": x,
                        "local_select_wrong": x if tail and tail[0] else y}[fn]
        elif study == "replication":
            x, = args
            expected = {"case_3": x, "case_4": x == 0 or x * 2 <= 10}[fn]
        else:
            x, = args
            entry, = [r for r in observations[fn]["executions"] if r["x"] == x]
            require(entry["observed"] == scalar(replay["value"]), key)
            expected = entry["expected"]
        actual = scalar(replay["value"])
        require(replay["outcome"] == "value" and actual != expected and
                scalar(replay["z3_unique_result"]) == expected, f"{key}: wrong replay {replay}")
        call = f'{fn}({", ".join(replay["arguments"])})'
        lines.append(f'assert_eq!({call}, {str(actual).lower()}, "{engine} {fn}");')
    lines.append("}")
    source = root / "witnesses.rs"
    source.write_text("\n".join(lines) + "\n")
    with tempfile.TemporaryDirectory(dir=env["TMPDIR"]) as tmp:
        args = module(audit / "compile_tables.py").rustc_args(Path(env["PROVABLY_ROOT"]))
        exe = Path(tmp) / "witnesses"
        subprocess.run([*args, "-Aunused", "-Zmir-opt-level=0", source, "-o", exe], env=env, check=True)
        result = subprocess.run([exe], env=env, capture_output=True, text=True)
        require(result.returncode == 0, f"Failed {source}: {result.stderr}")
    return checks


def check_candidates(name, root, records):
    """Check the models against available complete tables, including failed premises."""
    if name == "composition":
        with (root / "inputs.csv").open(newline="") as stream:
            inputs = {(r["variant"], r["function"], r["args"]): r for r in csv.DictReader(stream)}
    for (group, fn, engine), row in records.items():
        if row["status"] != "Unknown" or not row["counterexample"]:
            continue
        model = row["counterexample"]
        key = group, fn, engine
        if name == "incremental":
            stage = group.split("/")[0]
            x = int(model["x"])
            require(0 <= x <= 252, key)
            data = (root / "raw" / stage / "compiled.txt").read_text().splitlines()
            entry, step, adjusted = map(int, data[x].split())
            wrong = (step != x + 1 if fn == "step" else
                     adjusted != x + 2 or (stage == "tighten_bound" and adjusted > 253))
            require(entry == x and wrong, f"{key}: cache witness did not fail at x={x}")
        elif name == "composition":
            example = inputs[group, fn, model["x"]]
            # The weak contract permits several return values. Its caller's
            # candidate really does *not* expose a wrong result.
            require(example["actual"] == example["expected"] and
                    int(example["outside_helper_domain"]) == (group == "narrow"), key)
        elif name == "premises":
            require(fn == "false_hint" and model == {"x": "1"}, key)
        elif name == "generics" and group == "tick_req":
            require(model == {"self": "4"}, key)
        elif name == "parametric" and group == "stretch/narrow":
            require(model == {"x": "100"}, key)


def check_compact_reports(name, root, records):
    """Bind every model and replay to the native check in the original TSV."""
    with (root / "results.tsv").open(newline="") as stream:
        rows = list(csv.DictReader(stream, delimiter="\t"))
    if name == "pointers":
        by_target = Counter()
        for row in rows:
            for engine in ENGINES:
                key = row["target"], row["function"], engine
                candidate = row[engine + "_candidate_x"]
                model = records[key]["counterexample"]
                require(model == (None if candidate == "-" else {"x": candidate}), (key, candidate, model))
                if model:
                    require(candidate in row["failing_inputs"].split(","), key)
                    by_target[key[0]] += 1
        return dict(candidates_confirmed=sum(by_target.values()), candidates_by_target=by_target)
    counts = Counter()
    for row in rows:
        key = row["variant"], row["function"], row["backend"]
        record = records[key]
        require(record["obligations"] == int(row["obligations"]) and record["code"] == row["code"]
                and (record["level"] or "") == row["level"], key)
        if row["status"] == "Proven":
            continue
        names = ("n",) if row["inputs"] == "9" else ("n", "k")
        values = literal_eval(row["witness"])
        require(record["counterexample"] == dict(zip(names, map(str, values), strict=True)), key)
        if row["status"] == "Disproven":
            replay = record["replay"]
            require(replay["arguments"] == [f"{n}u8" for n in values] and replay["outcome"] == "value"
                    and replay["value"] == row["replay"] and replay["z3_unique_result"] == row["z3_unique_result"],
                    f"{key}: recurrence replay differs from the native table")
            counts["replays_checked"] += 1
        else:
            counts["clause_candidates_checked"] += 1
    return counts


def validate_reports(name, audit, root, states, env):
    if name == "selection":
        transcript = (root / "evidence/checks.txt").read_text().splitlines()
        return dict(candidates_in_native_ranges=sum(line.startswith("  Unconfirmed candidate · x = ")
                                                    for line in transcript),
                    transcript_verdicts=sum(line.startswith(("PROVED ", "UNPROVED ")) for line in transcript))
    packets = receipt_reports(name, root, env)
    if name in ("pointers", "recurrences"):
        records = indexed_reports(name, root, states, packets=packets)
        return dict(cli_reports=len(packets), **check_compact_reports(name, root, records))
    match_receipts(name, root, packets)
    records = indexed_reports(name, root, states)
    if name == "premises":
        for engine in ENGINES:
            for fn in ("empty_assumption", "empty_requirements"):
                item = records["", fn, engine]
                require(item["status"] == "Blocked" and item["counterexample"] is None and
                        "contradictory" in item["message"], (fn, engine, item))
            for original in parse_json((audit / name / (engine + ".json")).read_text())["results"]:
                key = "", original["function"], engine
                require(records[key]["specification"] == original["specification"],
                        f"{key}: changed assumptions or clauses")
    check_candidates(name, root, records)
    isolated(name, audit, root, states)
    independent = extra_replays(name, audit, root, records, env)
    if name == "premises":
        independent["infeasible_domains"] = ["empty_assumption", "empty_requirements"]
    if name == "incremental":
        independent["candidates_in_native_table"] = sum(r["status"] == "Unknown" for r in records.values())
    outcomes = Counter(r["replay"]["outcome"] for r in records.values() if r["replay"])
    return dict(cli_reports=len(packets), replays_checked=sum(outcomes.values()), replay_outcomes=outcomes,
                **independent,
                unknown_with_candidate=sum(r["status"] == "Unknown" and
                                           bool(r["counterexample"]) for r in records.values()))
