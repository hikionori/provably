"""Check the public JSON envelope and evidence labels for these standalone fixtures."""

import json
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
MODES = {"z3": ("fast", "SolverVerified"), "antt": ("strict", "KernelChecked")}
CODES = {"Proven": "PV0000", "Disproven": "PV0001", "Unknown": "PV0002",
         "Unsupported": "PV0003", "Blocked": "PV0004"}


def require(ok, *details):
    if not ok:
        raise AssertionError(details)


def same_trace(a, b):
    # Python container equality silently equates true with 1 and false with 0.
    return json.dumps(a, sort_keys=True) == json.dumps(b, sort_keys=True)


def read_report(text, path, names):
    def unique(fields):
        result = dict(fields)
        require(len(result) == len(fields), path, "duplicate JSON field")
        return result

    report = json.loads(text, object_pairs_hook=unique)
    require(type(report["schema_version"]) is int and report["schema_version"] == 1, path, "report schema")
    rows = report["results"]
    require(len(rows) == len(names) == len(set(names)) and {r["function"] for r in rows} == set(names),
            path, "instance coverage")
    coverage, = report["coverage"]
    expected = dict(target=str(path.relative_to(ROOT)), target_triple="x86_64-unknown-linux-gnu",
                    features=[], pointer_width=64, discovered=len(names), annotated=len(names),
                    checked=len(names), proven=sum(r["status"] == "Proven" for r in rows), omitted=[])
    require(all(type(coverage[k]) is type(v) and coverage[k] == v for k, v in expected.items()),
            path, "coverage", coverage)
    return rows


def type_name(ty):
    """Render the restricted fixture types in the report's signature notation."""
    if ty.startswith("&mut "):
        return f"Ref({type_name(ty[5:])}, true)"
    if array := re.fullmatch(r"\[bool; (\d+)\]", ty):
        return f"Array(Bool, {array[1]})"
    if re.fullmatch(r"[iu](8|16|128)", ty):
        return f'Int("{ty}")'
    return {"bool": "Bool", "()": "Unit", "f32": 'Unsupported("f32")',
            "std::collections::HashSet<bool>": 'BoolMap(Unit, "set")'}[ty]


def tokens(text):
    return re.findall(r"\w+|::|==|!=|<=|>=|&&|\|\||\S", text)


def goal_sources(name, goals, lines, span, last):
    """Pin the exit, loop condition and consecutive call locations to the fixture text."""
    first = previous_call = span["line"]
    for goal in goals:
        site, kind = goal["span"], goal["kind"]
        line, end = site["line"], site["end_line"]
        start, stop = site["column"], site["end_column"]
        require(site["file"] == span["file"] and first <= line <= end <= last
                and (line, start) <= (end, stop) and 1 <= start <= len(lines[line - 1]) + 1
                and 1 <= stop <= len(lines[end - 1]) + 1, name, "goal outside function", site)
        if " ensures #" in kind:
            # The pinned compiler places Return just after the closing brace.
            require(line == end == last and start == stop == 2, name, "exit source")
        elif kind.startswith("loop "):
            header = re.fullmatch(r"\s*while (.+) \{", lines[line - 1])
            require(header and line == end and (start - 1, stop - 1) == header.span(1),
                    name, "loop source")
        elif kind.startswith("call "):
            # Each such call has exactly one precondition in these fixtures.
            callee = kind.split()[1].split("::<")[0]
            call = re.search(rf"\b{re.escape(callee)}\(.*\)", lines[line - 1])
            require(call and previous_call < line == end and (start - 1, stop - 1) == call.span(),
                    name, "call source")
            previous_call = line


def source_metadata(path, row):
    """Read the one-line declarations and attributes, including the two generic templates."""
    name = row["function"]
    base, _, parameter = name.partition("::<")
    lines = path.read_text().splitlines()
    line, = (i for i, text in enumerate(lines, 1) if re.match(rf"pub fn {base}[(<]", text))
    head = lines[line - 1].removesuffix(" {")
    span = dict(file=str(path.relative_to(ROOT)), line=line, end_line=line, column=1, end_column=len(head) + 1)
    last = lines.index("}", line) + 1
    clauses = []
    for attribute in reversed(lines[:line - 1]):
        if not attribute.startswith("#["):
            break
        marker = re.fullmatch(r"#\[(?:provably::)?(requires|assumes|ensures|loop_invariant|decreases)"
                              r"\((.*)\)\]", attribute)
        require(marker is not None, name, "unrecognized source annotation", attribute)
        clauses.append(marker.groups())
    clauses.reverse()
    docs = [f"provably:{kind}({value})" for kind, value in clauses]
    spec = row["specification"]
    keys = {"requires", "ensures", "assumes", "invariants", "loop_invariants", "decreases"}
    for key in keys:
        kind = "loop_invariant" if key == "loop_invariants" else key
        expected = [tokens(value) for label, value in clauses if label == kind]
        require(list(map(tokens, spec[key])) == expected, name, "specification", key)
    require(row["assumptions"] == spec["requires"] + spec["assumes"], name, "assumptions")
    keys.update(("signature", "signed", "types"))
    if parameter:
        value = parameter.removesuffix(">")
        if base == "end":
            keys.add("ghosts")
            require(spec["ghosts"] == {"N": value}, name, "const parameter")
            docs.append(f"provably:ghost(N = {value})")
            head = head.replace("[bool; N]", f"[bool; {value}]")
        else:
            require(base == "lesser", name, "generic template")
            head = re.sub(r"\bT\b", value, head)
    require(set(spec) == keys and spec["types"] == {}, name, "unexpected specification fields")
    params, result = head.split("(", 1)[1].split(")")
    args = []
    for param in params.split(", "):
        label, ty = param.removeprefix("mut ").split(": ")
        args.append(f"{label}: {type_name(ty)}")
    output = type_name(result.removeprefix(" -> ") or "()")
    signature = f'fn {name}({", ".join(args)}) -> {output} [pointer width 64]'
    require(spec["signature"] == signature and spec["signed"] is ('Int("i' in signature),
            name, "reported signature")
    if row.get("trace") is not None:
        trace = row["trace"]
        body = trace["body"]
        require(body["name"] == name and body["span"] == span, name, "function source")
        require(list(map(tokens, body["docs"])) == list(map(tokens, docs)), name, "MIR annotations")
        require(type(trace["pointer_width"]) is int and trace["pointer_width"] == 64, name, "trace target")
        goal_sources(name, trace["problem"]["goals"], lines, span, last)
    return span


def check_row(row, path, backend, status, dependencies):
    """Bind the reported conclusion to the requested mode, fixture, premises and open sites."""
    name = row["function"]
    mode, proof = MODES[backend]
    provenance = {"Proven": proof, "Disproven": "ConcreteCounterexample",
                  "Unknown": "UnconfirmedCandidate"}.get(status, status)
    level = ("L4" if dependencies else "L3") if status == "Proven" else None
    require(row["status"] == status and row["code"] == CODES[status], name, "status or code")
    require(row["backend"] == backend and row["mode"] == mode and row["cached"] is False,
            name, "backend, mode or cache")
    require(row["provenance"] == provenance and row["level"] == level, name, "provenance or level")
    require(row["artifact"] is None and "evidence_level" not in row and "screening" not in row,
            name, "unexpected evidence")
    require(row["dependencies"] == dependencies, name, "dependencies")
    require(type(row["obligations"]) is int and row["obligations"] >= 0
            and type(row["exit_invariant_goals"]) is int and row["exit_invariant_goals"] == 0,
            name, "goal counts")
    rejected = status in ("Blocked", "Unsupported")
    require((row.get("trace") is None) == rejected and (row["obligations"] == 0) == rejected,
            name, "unexpected proof boundary")
    span = source_metadata(path, row)
    opened = row.get("open_goals", [])
    require(isinstance(opened, list), name, "open goal list")
    require((row["replay"] is not None) == (status == "Disproven"), name, "replay presence")
    if status in ("Unknown", "Disproven"):
        require(opened and isinstance(row["counterexample"], dict) and row["counterexample"],
                name, "missing open goal or model")
        require(all(type(g["index"]) is int and 0 <= g["index"] < row["obligations"] for g in opened),
                name, "open goal index")
        require(row["span"] in [g["span"] for g in opened], name, "open goal source")
    else:
        require(not opened and row["counterexample"] is None, name, "spurious open evidence")
        require(row["span"] == span, name, "result source")
