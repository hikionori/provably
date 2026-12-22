"""Join the fresh study tables to frozen rows by identity before comparing verdicts."""

from ast import literal_eval
from collections import Counter, defaultdict
import csv
import re
import shlex

from frozen import ENGINES, ISOLATED, module, parse_json, require
from witnesses import MODES, validate_reports

# The identity columns are also part of the immutable comparison. Even a change
# to one case name, build flag, witness value or admitted input count is visible.
TABLES = {
    "arithmetic": ("results.tsv", "case body"),
    "composition": ("results.csv", "variant function"),
    "formulas": ("results.csv", "group function"),
    "frontend": ("outcomes.csv", "case"),
    "generics": ("observations.csv", "case function"),
    "incremental": ("observations.csv", "stage mode"),
    "ownership": ("observations.tsv", "source function"),
    "parametric": ("results.tsv", "case variant function"),
    "pointers": ("results.tsv", "target function"),
    "recurrences": ("results.tsv", "variant function backend"),
    "replication": ("observed/statuses.tsv", "subject function backend"),
    "selection": ("evidence/results.tsv", "case"),
    "sequences": ("observations.tsv", "function"),
}


def indexed(path, columns):
    rows = {}
    with path.open(newline="") as stream:
        reader = csv.DictReader(stream, delimiter="\t" if path.suffix == ".tsv" else ",", strict=True)
        require(reader.fieldnames and len(set(reader.fieldnames)) == len(reader.fieldnames), path)
        for row in reader:
            key = tuple(row[c] for c in columns.split())
            require(None not in row and None not in row.values() and all(key), (path, key))
            require(key not in rows, f"{path}: duplicate {key}")
            rows[key] = row
    require(rows, f"{path}: empty table")
    return rows


def equal_rows(reference, current, label):
    missing = reference.keys() - current.keys()
    extra = current.keys() - reference.keys()
    require(not missing and not extra, f"{label}: missing {sorted(missing)}, unexpected {sorted(extra)}")
    for key in reference:
        before, after = reference[key], current[key]
        if before != after:
            raise ValueError(f"{label} changed {key}: {before} -> {after}")


def read_records(folder, name):
    """Separate solver choices from the independent observation for every study."""
    states = {}

    def add(group, function, engine, status):
        key = (group, function, engine)
        require(engine in ENGINES and key not in states, f"{name}: duplicate or invalid {key}")
        states[key] = status

    if name == "premises":
        doc = parse_json((folder / "results.json").read_text())
        rows = doc["cases"]
        for fn, row in rows.items():
            for engine, (status, code) in row.pop("verdicts").items():
                add("", fn, engine, status)
                row[engine + "_code"] = code
        require(not doc["summary"]["unexpected"] and not doc["summary"]["proven_discrepancies"], doc)
        return rows, states

    file, keys = TABLES[name]
    rows = indexed(folder / file, keys)
    for identity, row in rows.items():
        if name == "incremental":
            if row["mode"] not in ("compiled", "recheck"):
                engine = "z3" if row["mode"] in ("shared", "repeat", "cold", "no_cache") else "antt"
                for fn in ("step", "adjusted"):
                    add("/".join(identity), fn, engine, row.pop(fn + "_status"))
                row.pop("diagnostic")  # Status, code, cache, obligation count and evidence level remain.
        elif name == "recurrences":
            status = row.pop("status")
            add(row["variant"], row["function"], row["backend"], status)
            if status != "Proven":
                args = literal_eval(row["witness"]) if row["witness"] else ()
                width = 1 if row["inputs"] == "9" else 2
                require(isinstance(args, tuple) and len(args) == width and
                        all(x in range(9 if width == 1 else 7) for x in args), identity)
                actual, expected = int(row["actual"]), int(row["expected"])
                if status == "Disproven":
                    require(abs(actual - expected) == 1 and row["replay"] == f"{actual}u8"
                            and row["z3_unique_result"] == f"{expected}u8", identity)
                else:
                    require(actual == expected and row["first_bad_edge"] not in ("", "-")
                            and not row["replay"], identity)
            # The frozen runner validates each chosen witness on this run, including
            # changed clauses. A different valid model need not match the old one.
            for key in ("witness", "expected", "actual", "replay", "z3_unique_result", "first_bad_edge"):
                row.pop(key)
        elif name == "replication":
            add(row["subject"], row["function"], row["backend"], row.pop("status"))
            row.pop("code")
            row.pop("exit")  # Reconciled against the full invocation by validate_reports.
        else:
            for engine in ENGINES:
                if name == "frontend":
                    for suffix in ("ok", "bad"):
                        add("", row["case"] + "_" + suffix, engine, row.pop(engine + "_" + suffix))
                elif name == "pointers":
                    status = row.pop(engine + "_status")
                    add(row["target"], row["function"], engine, status)
                    code = row.pop(engine + "_code")
                    x = row.pop(engine + "_candidate_x")
                    require(code == {"Proven": "PV0000", "Unknown": "PV0002"}[status], (identity, engine))
                    bad = row["failing_inputs"]
                    require(x in bad.split(",") if bad else x == "-", (identity, engine, x, bad))
                else:
                    status = row.pop(engine)
                    if name == "selection":
                        row[engine + "_cached"] = status.endswith("*")
                        status = status.removesuffix("*")
                    if name == "ownership":
                        single = row.pop(engine + "_single")
                        require(not single or single == status, (identity, engine, single, status))
                        row[engine + "_isolated"] = bool(single)
                    if name == "arithmetic":
                        add("", "_".join(identity), engine, status)
                    elif name == "selection":
                        add(row["case"], row["function"], engine, status)
                    else:
                        add("/".join(identity[:-1]), identity[-1], engine, status)
    return rows, states


def changes(before, after):
    require(before.keys() == after.keys(), f"verdict identity mismatch {before.keys() ^ after.keys()}")
    deltas = []
    errors = []
    for key, new in after.items():
        group, fn, engine = key
        old = before[key]
        other = before.get((group, fn, "z3"))
        # The frozen rows select the known gains. This checks the exact identity
        # and intended result, independently of what the new Z3 execution says.
        required = old
        if engine == "antt" and old == "Unknown" and other == "Proven":
            required = "Proven"
        if engine == "antt" and old == "InternalError" and other in ("Disproven", "Unknown"):
            required = other
        if new == "InternalError" or new != required:
            errors.append(f"{key}: {old} -> {new}, expected {required}")
        if old != new:
            deltas.append(dict(group=group, function=fn, backend=engine, before=old, after=new))
    require(not errors, "\n".join(errors))
    return deltas


def score(scorecard, name, root):
    """Re-use the original scope.json accounting, never adding overlapping studies."""
    scorecard.HERE = root
    if name in ("generics", "parametric"):
        return scorecard.dispatch(secondary=name == "parametric")
    if name in ("ownership", "sequences", "formulas"):
        columns = {
            "ownership": ("_wrong", "runs", "violations"),
            "sequences": ("_alt", "trials", "disagreements"),
            "formulas": ("_bad", "calls", "mismatches"),
        }
        return scorecard.transitions(f"{name}/{TABLES[name][0]}", *columns[name])
    if name == "replication":
        oracle = (root / name / "observed/oracle.txt").read_text()
        rows = re.findall(r"^(\w+) calls=(\d+) violations=(\d+)$", oracle, re.M)
        require(len(rows) == 8 and len({key for key, _, _ in rows}) == 8, rows)
        return dict(subjects=7, calls=sum(int(n) for fn, n, _ in rows if fn != "set"),
                    helper_calls=int(next(n for fn, n, _ in rows if fn == "set")),
                    violations=sum(int(v) for _, _, v in rows))
    return getattr(scorecard, name)()


def selection_transcript(folder, *, current=False):
    """Validate evidence added since the audit, then compare the common text."""
    returns = indexed(folder / "evidence/returns.tsv", "case function")
    checked = {}
    case = fn = engine = None
    workspace_ids = set()
    for number, line in enumerate((folder / "evidence/checks.txt").read_text().splitlines(), 1):
        if line.startswith("["):
            case = line.split("]", 1)[0][1:]
            engine = None
        if current and line.startswith("$ cargo provably check "):
            args = shlex.split(line)
            require(args.count("--backend") == 1, (case, line))
            engine = args[args.index("--backend") + 1]
            require(engine in ENGINES, (case, engine))
        if current and line.startswith(("PROVED ", "UNPROVED ")):
            require(engine, f"{case}: verdict outside a check")
            mode, proof = MODES[engine]
            if line.startswith("UNPROVED "):
                # All 26 Unknown rows in this study have concrete Cargo candidates.
                proof = {"Unknown": "UnconfirmedCandidate", "Blocked": "Blocked",
                         "Unsupported": "Unsupported"}[line.split()[4]]
            suffix = f" · {mode} · {proof}"
            require(line.endswith(suffix), f"Wrong evidence at {case}, line {number}: {line}")
            line = line.removesuffix(suffix)
        if line.startswith("UNPROVED "):
            fn = line.split()[1]
        new_input = line.startswith("  Unconfirmed candidate · ")
        if new_input or line.startswith("  candidate "):
            require(new_input == current, f"{case}: unexpected candidate format")
            if current:
                match = re.fullmatch(r"  Unconfirmed candidate · x = (0|[1-9][0-9]*)", line)
                require(match, f"{case}: unexpected input {line}")
                candidate = {"x": match[1]}
            else:
                candidate = parse_json(line.removeprefix("  candidate "))
            require(list(candidate) == ["x"], (case, fn, candidate))
            x = int(candidate["x"])
            record = returns[case, fn]
            runs = record["observed Rust (inclusive x ranges)"]
            deltas = [int(delta) for lo, hi, delta in re.findall(r"(\d+)\.\.(\d+)=x([+-]\d+)", runs)
                      if int(lo) <= x <= int(hi)]
            require(len(deltas) == 1 and deltas[0] != int(record["contract"][1:]),
                    f"Unconfirmed Cargo witness {case}/{fn} at x={x}")
            line = "  candidate confirmed"
        # Cargo generates a workspace identifier for the intentionally unselected
        # helper. The qualified function and every diagnostic must still match.
        if case == "unselected-callee" and "<workspace>" in line:
            # This numeric ID is not zero-padded. Observed widths include 30 and 32.
            m = re.search(r"<workspace>::([0-9a-f]{1,32})::board::forward", line)
            require(m, f"unexpected workspace dependency at line {number}: {line}")
            workspace_ids.add(m[1])
            require(len(workspace_ids) == 1, f"inconsistent Cargo workspace IDs at line {number}")
            line = line[:m.start(1)] + "ID" + line[m.end(1):]
        checked[number] = line
    return checked


def expected_selection(baseline):
    """Derive the new guidance from the original 34 Cargo cases and their verdicts."""
    expected = []
    solver_success = checking = False
    unsupported = "  Check docs/SUPPORTED_RUST.md for the accepted syntax, types and operations."
    for line in baseline.values():
        if line.startswith("$ cargo "):
            checking = line.startswith("$ cargo provably check ")
            solver_success = False
        if line.startswith("PROVED ") and " · z3" in line:
            solver_success = True
        coverage = re.search(r" · \d+ proven of (\d+) checked · \d+ annotated of (\d+) functions$", line)
        if solver_success and (coverage or line.startswith("exit ")):
            expected.append("Fast mode trusts Z3 for these proofs. "
                            "Use --mode strict for independently rechecked AnTT evidence.")
            solver_success = False
        # The selection fixtures contain only requires, with no trusted assumptions.
        expected.append(line.replace(" assumptions: ", " requires · "))
        if coverage:
            omitted = int(coverage[2]) - int(coverage[1])
            require(omitted > 0, f"Unexpected selection size in {line}")
            expected.append(f"  {omitted} outside selection · use --coverage to list them")
        elif line == "  candidate confirmed":
            expected.append("  The model may describe an abstract path or call. Check the inputs in a Rust test. "
                            "Use --replay only on trusted code.")
        elif line.startswith("  unsupported or unverified callee "):
            expected.append("  Verify the named callee first. Include its package when checking a workspace. "
                            "An unverified contract cannot justify this call.")
        elif line.startswith("  expected one function named "):
            expected.append(unsupported)
        elif line == "  missing #[provably::ensures(...)]":
            expected.append("  Select an annotated target or add a postcondition to the function you want to verify.")
        elif checking and line.startswith("Consider enabling them by passing,"):
            expected.extend(("", unsupported))
    return dict(enumerate(expected, 1))


def extra_observations(name, baseline, current):
    if name == "selection":
        equal_rows(expected_selection(selection_transcript(baseline)), selection_transcript(current, current=True),
                   "selection transcript line")
        file, keys = "evidence/returns.tsv", "case function"
    elif name == "composition":
        file, keys = "inputs.csv", "variant function args"
    elif name == "replication":
        file = "observed/oracle.txt"
        equal_rows(dict(enumerate((baseline / file).read_text().splitlines(), 1)),
                   dict(enumerate((current / file).read_text().splitlines(), 1)), file)
        return
    else:
        return
    equal_rows(indexed(baseline / file, keys), indexed(current / file, keys), file)


def unknown_reasons(study, states):
    """Distinguish failed proof search on valid controls from deliberate refusals."""
    counts = {e: Counter() for e in ENGINES}
    for (group, fn, engine), status in states.items():
        if status != "Unknown":
            continue
        if engine == "antt" and states.get((group, fn, "z3")) == "Proven":
            reason = "unproved valid control"
        elif study == "recurrences":
            reason = "false invariant or ranking clause"
        elif study == "composition":
            reason = "weak helper contract" if group == "weak" else "unmet helper requirement"
        elif study == "premises":
            reason = "false proof hint"
        elif study in ("selection", "incremental", "pointers"):
            reason = "Cargo replay disabled"
        elif group in ("tick_req", "stretch/narrow"):
            reason = "invalid strengthening of inherited requirement"
        elif study in ("generics", "parametric"):
            reason = "method or generic instance outside automatic replay"
        else:
            reason = "aggregate or reference outside automatic replay"
        counts[engine][reason] += 1
    return counts


def compare(name, audit, out, scope, env):
    baseline, current = audit / name, out / name
    expected, before = read_records(baseline, name)
    fresh, after = read_records(current, name)
    equal_rows(expected, fresh, name)
    deltas = changes(before, after)
    extra_observations(name, baseline, current)
    scorecard = module(audit / "scorecard.py")
    if name != "replication":
        require(score(scorecard, name, audit) == scope[name], f"{name}: scope.json mismatch")
    result = score(scorecard, name, out)
    require(not result.get("conflicting_proofs"), result)
    if name == "selection":
        result["calls_including_dependencies"] = 253 * len(indexed(
            current / "evidence/returns.tsv", "case function"))
    isolated = []
    for case in ISOLATED.get(name, ()):
        subset, states = read_records(current / "isolated" / case, name)
        wanted = {case} if name == "frontend" else {case, case + "_alt"}
        equal_rows({k: v for k, v in fresh.items() if k[0] in wanted}, subset, f"isolated {case}")
        equal_rows({k: v for k, v in after.items() if k[1] in (
            {case + "_ok", case + "_bad"} if name == "frontend" else wanted)}, states, case)
        isolated.append(case)
    if name == "ownership":
        isolated = list(parse_json((baseline / "diagnostics.json").read_text()))
    review = validate_reports(name, audit, current, after, env)
    counts = defaultdict(Counter)
    for (_, _, backend), status in after.items():
        counts[backend][status] += 1
    open_controls = sorted("/".join(filter(None, (g, fn))) for (g, fn, e), status in after.items()
                           if e == "antt" and status == "Unknown" and after.get((g, fn, "z3")) == "Proven")
    return dict(observations=result, verdict_counts=counts, verdict_changes=deltas,
                isolated=isolated, open_antt_controls=open_controls,
                unknown_reasons=unknown_reasons(name, after), **review)


def evidence_totals(studies):
    """Count checks including repeat subjects. Never aggregate the studies' native domains."""
    totals = {key: sum(study.get(key, 0) for study in studies.values()) for key in (
        "cli_reports", "transcript_verdicts", "replays_checked", "state_candidates_confirmed",
        "paired_candidates_confirmed", "dispatch_candidates_confirmed", "clause_candidates_checked",
        "candidates_confirmed", "candidates_in_native_ranges", "candidates_in_native_table")}
    expected = dict(cli_reports=194, transcript_verdicts=126, replays_checked=734,
                    state_candidates_confirmed=14, paired_candidates_confirmed=92,
                    dispatch_candidates_confirmed=34, clause_candidates_checked=16,
                    candidates_confirmed=26, candidates_in_native_ranges=26, candidates_in_native_table=16)
    require(totals == expected, f"Unexpected evidence counts {totals}")
    changes = Counter((d["backend"], d["before"], d["after"])
                      for study in studies.values() for d in study["verdict_changes"])
    require(changes == {("antt", "Unknown", "Proven"): 25, ("antt", "InternalError", "Disproven"): 4,
                        ("antt", "InternalError", "Unknown"): 5}, f"Unexpected verdict changes {changes}")
    return totals
