"""Check the primary diagnostics against the original complete Z3 location inventory."""

import argparse
import re
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from common import fingerprint, indexed, read, require

# The original Z3 runs gave definitive answers in all 4,048 cases. Preserve
# the complete function -> (report span, ordered open goals) maps as digests.
# Models can change between runs. The path and clause inventory cannot.
INVENTORY = {
    "unsigned": (2000, 1478, "02e039921f11aba58bea24445bf6cef1f0abd5def623067ce56dfdc5c843e2f4"),
    "signed": (2048, 1219, "110eee16d52de6ffe1eee50ccba8f41aeaf56349f812eb051eabec7055c9d446"),
}


def locations(source, file, rows, backend, historical=False):
    # Applies only to the two fixed generators, whose flat functions have
    # no multiline signatures, closures, strings, comments or nested items.
    bodies = {}
    start, depth = None, 0
    for number, line in enumerate(source.splitlines(), 1):
        if match := re.match(r"pub fn (\w+)\(", line):
            name = match[1]
            require(not depth and name not in bodies, f"ambiguous function {name}")
            start = number
        depth += line.count("{") - line.count("}")
        if start and not depth:
            bodies[name] = (start, number)
            start = None
    require(bodies and not depth and not start, file)
    reports = indexed(rows, "function")
    require(bodies.keys() == reports.keys(), f"{file}: source coverage")
    result = {}
    for name, (first, last) in bodies.items():
        row = reports[name]
        span, goals = row["span"], row.get("open_goals", [])
        wrong = name.startswith("bad_") or name.endswith("_edit")
        require(row["status"] == ("Disproven" if wrong else "Proven") and row["backend"] == backend,
                f"{name}: verdict")
        require(span["file"] == file and first <= span["line"] <= span["end_line"] <= last,
                f"{name}: different Rust body")
        require(bool(goals) == wrong, f"{name}: missing or unexpected diagnostics")
        if not historical:
            require(row["exit_invariant_goals"] == 0, f"{name}: unexpected invariant")
        clause, = row["specification"]["ensures"]
        seen = set()
        for goal in goals:
            number = goal["index"]
            require(type(number) is int and number not in seen and 0 <= number < row["obligations"],
                    f"{name}: invalid goal number")
            seen.add(number)
            block, _, label = goal["kind"].partition(" ")
            require(re.fullmatch(r"bb[0-9]+", block) and label == f"ensures #1 ({clause})"
                    and goal["span"] == span, f"{name}: wrong postcondition location")
        result[name] = span, goals
    return result


def check(pairs, proofs, algebra, backend, historical=False):
    for group, (count, open_count, pin) in INVENTORY.items():
        if group == "unsigned":
            base = proofs / backend
            paths = [(p, pairs, p.relative_to(base).with_suffix(".rs"))
                     for p in sorted(base.glob("*/*.stdout"))]
        else:
            paths = [(p, algebra, Path(p.name.split(".")[0] + ".rs"))
                     for p in sorted(algebra.glob(f"pairs_*.{backend}.json"))]
        inventory = {}
        for path, root, rel in paths:
            chunk = locations((root / rel).read_text(), str(rel), read(path)["results"], backend, historical)
            require(inventory.keys().isdisjoint(chunk), f"duplicate function in {path}")
            inventory.update(chunk)
        require(len(inventory) == count and sum(len(g) for _, g in inventory.values()) == open_count,
                f"{group}: incomplete location inventory")
        require(fingerprint(inventory) == pin, f"{group}: span, block, goal or clause drift")
        print(backend, group, count, "function locations,", open_count, "open goals,", pin)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--pairs", type=Path, required=True)
    parser.add_argument("--proofs", type=Path, required=True)
    parser.add_argument("--algebra", type=Path, required=True)
    parser.add_argument("--historical", action="store_true", help="Reproduce pins from original Z3 reports")
    args = parser.parse_args()
    for engine in (["z3"] if args.historical else ["z3", "antt"]):
        check(args.pairs, args.proofs, args.algebra, engine, args.historical)
