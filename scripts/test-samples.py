"""Exercise every standalone demonstration with both proof backends."""

import argparse
import json
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SAMPLES = ROOT / "samples"
VIOLATIONS = {"overflow": "panic", "wrong": "value"}


def require(ok, detail):
    if not ok:
        raise RuntimeError(detail)


def verify(binary, source, names, backend):
    context = f"{source} ({backend})"
    failures = VIOLATIONS if source == "invalid.rs" else {}
    result = subprocess.run(
        [
            binary, "check", f"samples/{source}", "--backend", backend,
            "--format", "json", "--no-cache", "--timeout-ms", "90000",
        ],
        cwd=ROOT,
        capture_output=True,
        text=True,
        timeout=360,
        check=False,
    )
    require(result.stdout, f"{context} returned no report. {result.stderr}")
    data = json.loads(result.stdout)
    rows = data["results"]
    require(data["schema_version"] == 1, context)
    require(sorted(r["function"] for r in rows) == names, f"{context} selection changed")
    summary = {}
    for row in rows:
        name = row["function"]
        want = "Disproven" if name in failures else "Proven"
        detail = f'{context} {name} received {row["status"]}. {row["message"]}'
        require(row["status"] == want, detail)
        require(row["backend"] == backend and row["cached"] is False, detail)
        require(row["obligations"] > 0, detail)
        if name in failures:
            require(row["replay"]["outcome"] == failures[name], detail)
            require(row["counterexample"] and row["open_goals"], detail)
        else:
            require(row["replay"] is None and row["counterexample"] is None, detail)
            require("open_goals" not in row and row["level"] in ("L2", "L3", "L4"), detail)
        # Solvers need not choose the same witness. Both must have checked
        # the same entry assumptions, declarations, dependencies and goals.
        summary[name] = {
            key: row[key]
            for key in ("status", "level", "obligations", "assumptions", "dependencies", "specification")
        }
    require(result.returncode == (1 if failures else 0), f"{context} exit {result.returncode}")
    (coverage,) = data["coverage"]
    for key in ("checked", "discovered", "annotated"):
        require(coverage[key] == len(names), f"{context} incomplete {key} coverage")
    require(not coverage["omitted"], f"{context} omitted functions")
    require(coverage["proven"] == len(names) - len(failures), f"{context} wrong proof count")
    return summary, coverage


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", default="cargo-provably", help="Verifier executable on PATH or absolute path")
    binary = parser.parse_args().binary
    files = json.loads((SAMPLES / "expected.json").read_text(encoding="utf8"))
    actual = {p.relative_to(SAMPLES).as_posix() for p in SAMPLES.rglob("*.rs")}
    require(actual == set(files), f"Update the reviewed sample list for {actual ^ set(files)}")
    require(files.get("invalid.rs") == sorted(VIOLATIONS), "missing negative sample")
    count = goals = proved = 0
    for source, names in files.items():
        require(names and names == sorted(set(names)), f"Invalid sample identities in {source}")
        z3 = verify(binary, source, names, "z3")
        antt = verify(binary, source, names, "antt")
        require(z3 == antt, f"Backend reports disagree for {source}")
        rows, coverage = antt
        obligations = sum(row["obligations"] for row in rows.values())
        print(f"{source}  {len(rows)} functions  {obligations} goals", flush=True)
        count += len(rows)
        goals += obligations
        proved += coverage["proven"]
    print(f"Both backends checked {len(files)} files and {goals} goals per backend. "
          f"{proved} proven, {count - proved} replayed violations.")


if __name__ == "__main__":
    main()
