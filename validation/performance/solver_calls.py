"""Count real Z3 inputs for the same failed i8 remainder on two release builds."""

import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parent))
from cases import require, ROOT
from run import digest

SOURCE = "validation/correspondence/scalar/mutants.rs"
WRAPPER = """#!/bin/sh
set -eu
[ "$#" -eq 2 ] && [ "$1" = -in ] && [ "$2" = -smt2 ] || exit 2
query=$(mktemp "$INPUTS/z3.XXXXXX")
cat > "$query"
printf '%s\\n' "$query" >> "$INPUTS/order"
exec "$MEASURED_Z3" "$@" < "$query"
"""


def measure(build, baseline):
    binary = build / "target/release/cargo-provably"
    solver = build / "target/tools/z3/bin/z3"
    driver = build / "driver/target/release/provably-driver"
    with tempfile.TemporaryDirectory() as tmp:
        folder = Path(tmp)
        wrapper = folder / "z3"
        wrapper.write_text(WRAPPER)
        wrapper.chmod(0o700)
        env = dict(os.environ, PROVABLY_DRIVER=str(driver), CARGO_NET_OFFLINE="true",
                   Z3=str(wrapper), MEASURED_Z3=str(solver), INPUTS=tmp)
        proc = subprocess.run(
            [binary, "check", SOURCE, "--function", "residue", "--backend", "z3",
             "--no-cache", "--format", "json", "-j", "1"],
            env=env, cwd=ROOT, capture_output=True, timeout=180,
        )
        require(proc.returncode == 1 and not proc.stderr, proc.stderr[:300])
        row, = json.loads(proc.stdout)["results"]
        require(row["function"] == "residue" and row["backend"] == "z3"
                and row["status"] == "Disproven" and row["obligations"] == 22
                and row["replay"] == dict(arguments=["-128i8", "-1i8"], outcome="panic",
                                          value=None, z3_unique_result="0i8"), row)
        queries = [Path(p).read_text() for p in (folder / "order").read_text().splitlines()]
    counts = [(s.count("(check-sat)"), s.count("(eval ")) for s in queries]
    expected = [(23, 0)] + ([(1, 0)] if baseline else []) + [(1, 2), (2, 0), (1, 0), (1, 1), (2, 0)]
    require(counts == expected, counts)
    if baseline:
        require(queries[2].startswith(queries[1]), "historical probe is different")
    require(queries[-2].startswith(queries[-3]), "expected return model changed")
    print("baseline" if baseline else "candidate", len(queries), "invocations",
          sum(n for n, _ in counts), "check-sat", sum(n for _, n in counts), "evaluations")
    return digest(solver), row["specification"], row["counterexample"], row["replay"]


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline", type=Path, required=True, help="built 9091d60 checkout")
    parser.add_argument("--subject", type=Path, default=ROOT, help="built stabilization checkout")
    args = parser.parse_args()
    before = measure(args.baseline.resolve(), True)
    after = measure(args.subject.resolve(), False)
    require(before == after, "solver, specification, arguments or compiled observation changed")
