"""Inventory of the supplemental studies and their immutable inputs."""

import hashlib
import importlib.util
import json
from pathlib import Path

AUDIT_COMMIT = "c8b3c4c3c678ba3c37c8094f2a10512e81115521"
BASE_COMMIT = "9091d60e028cd510697bdc1bfba784790955d727"
PIN = "dd1e41c00552af29f5d191a7fe646ec3165506d655000f97a4b65499200c53ce"
ENGINES = ("antt", "z3")
STUDIES = (
    "replication", "pointers", "frontend", "ownership", "sequences", "formulas",
    "composition", "premises", "recurrences", "incremental", "selection", "parametric",
    "generics", "arithmetic",
)
ISOLATED = {
    "frontend": ("div_or", "negative_to_unsigned", "roundtrip", "array_slice_pattern"),
    "sequences": ("keep", "sum"),
}


def require(ok, detail):
    if not ok:
        raise ValueError(detail)


def parse_json(text):
    """Duplicate keys must not silently replace a case, status or candidate."""
    def unique(items):
        obj = {}
        for name, value in items:
            require(name not in obj, f"duplicate JSON field {name}")
            obj[name] = value
        return obj

    return json.loads(text, object_pairs_hook=unique)


def sha256(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def check_pin(root):
    files = [root / f for f in ("scorecard.py", "compile_tables.py", "evidence/scope.json")]
    for name in (*STUDIES, "platform"):
        files.extend(p for p in (root / name).rglob("*")
                     if p.is_file() and p.suffix not in (".md", ".pyc"))
    manifest = "".join(f"{sha256(p)}  {p.relative_to(root)}\n" for p in sorted(files))
    actual = hashlib.sha256(manifest.encode()).hexdigest()
    require(actual == PIN, f"Expected audit {AUDIT_COMMIT} inputs {PIN}, got {actual} at {root}")
    scope = parse_json((root / "evidence/scope.json").read_text())
    require(scope["subject"] == BASE_COMMIT, "Incorrect audited subject")
    require(set(scope["studies"]) - {"algebra", "differential"} == set(STUDIES) - {"replication"},
            "Supplemental study inventory differs from scope.json")
    return scope["studies"]


def module(path):
    spec = importlib.util.spec_from_file_location(Path(path).stem, path)
    result = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(result)
    return result
