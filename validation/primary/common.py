"""Frozen audit inputs and the local toolchain used for the primary comparison."""

import csv
import hashlib
import importlib.util
import json
import os
import shlex
import shutil
import subprocess
import sys
from pathlib import Path

AUDIT = "c8b3c4c3c678ba3c37c8094f2a10512e81115521"
BASE = "9091d60e028cd510697bdc1bfba784790955d727"
PIN = "bfd74348a94f0f257c8a5dd09c031e24a798f5be03cae2571819168052ceff0e"
BACKENDS = ("antt", "z3")
HERE = Path(__file__).resolve().parent


def require(test, detail):
    if not test:
        raise ValueError(detail)


def sha(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def fingerprint(data):
    return hashlib.sha256(json.dumps(data, sort_keys=True, separators=(",", ":")).encode()).hexdigest()


def read(path):
    def unique(fields):
        result = {}
        for k, v in fields:
            require(k not in result, f"{path}: duplicate JSON field {k}")
            result[k] = v
        return result

    return json.loads(path.read_bytes(), object_pairs_hook=unique)


def save(path, value):
    pending = path.with_suffix(".tmp")
    pending.write_text(json.dumps(value, indent=2, sort_keys=True) + "\n")
    pending.replace(path)


def table(path):
    with path.open(newline="") as stream:
        reader = csv.DictReader(stream, delimiter="\t" if path.suffix == ".tsv" else ",")
        require(reader.fieldnames and len(reader.fieldnames) == len(set(reader.fieldnames)), path)
        rows = list(reader)
    require(rows and all(None not in r and None not in r.values() for r in rows), path)
    return rows


def write_table(path, rows):
    with path.open("w", newline="") as stream:
        writer = csv.DictWriter(stream, fieldnames=rows[0].keys(), delimiter="\t", lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)


def indexed(rows, key):
    result = {}
    for row in rows:
        name = row[key]
        require(name and name not in result, f"missing or duplicate {key}: {name}")
        result[name] = row
    return result


def frozen(root):
    files = [root / n for n in ("check_pin.py", "verify_pairs.py", "test_verdicts.py",
                                "compile_tables.py", "ownership/reduction.rs")]
    for folder in ("evidence", "differential", "algebra", "reproductions"):
        files.extend(p for p in (root / folder).rglob("*") if p.is_file() and p.suffix != ".pyc")
    require(all(p.is_file() and p.resolve() == p for p in files), f"unexpected audit path under {root}")
    manifest = "".join(f"{sha(p)}  {p.relative_to(root)}\n" for p in sorted(files))
    pin = hashlib.sha256(manifest.encode()).hexdigest()
    require(pin == PIN, f"expected frozen inputs {PIN} at {AUDIT}, got {pin}")
    require(read(root / "evidence/scope.json")["subject"] == BASE, "wrong baseline subject")
    return manifest


def module(path):
    spec = importlib.util.spec_from_file_location(path.stem, path)
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


def setup(subject, tmp, receipts):
    """Select one local build, including when Cargo would prefer CARGO_HOME/bin."""
    for name in list(os.environ):
        if name.startswith(("PROVABLY_", "PYTHON", "CARGO_PROFILE_")) or name in {
            "Z3", "ANTT", "RUSTC", "RUSTC_WRAPPER", "RUSTC_WORKSPACE_WRAPPER",
            "RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS", "CARGO_BUILD_TARGET", "CARGO_TARGET_DIR",
            "CARGO_BUILD_BUILD_DIR",
        }:
            os.environ.pop(name)
    release = subject / "target/release"
    cargo = shutil.which("cargo")
    require(cargo and not (release / "cargo").exists(), f"cannot pin Cargo under {release}")
    proxy = tmp / "cargo"
    capture = [sys.executable, "-IB", str(HERE / "capture.py"), str(release / "cargo-provably"),
               str(receipts)]
    proxy.write_text('#!/bin/sh\nif [ "$1" = provably ]; then\n'
                     f'    exec {shlex.join(capture)} "$@"\nfi\n'
                     f'exec {shlex.quote(os.path.abspath(cargo))} "$@"\n')
    proxy.chmod(0o700)
    os.environ.update(PATH=f"{release}:{tmp}:{os.environ['PATH']}", TMPDIR=str(tmp),
                      CARGO_NET_OFFLINE="true", CARGO_TERM_COLOR="never",
                      PYTHONDONTWRITEBYTECODE="1", PYTHONNOUSERSITE="1", PYTHONPYCACHEPREFIX=str(tmp / "pycache"),
                      RUSTUP_TOOLCHAIN="nightly-2026-08-15", XDG_CACHE_HOME=str(tmp / "cache"))
    require(shutil.which("cargo") == str(proxy), "unexpected Cargo override")
    require(shutil.which("cargo-provably") == str(release / "cargo-provably"), "wrong CLI")


def inventory(root, subject):
    # Only the historical implementation's source pin is inapplicable to a new build.
    # Use the frozen tool and release-manifest checks unmodified.
    current = module(root / "check_pin.py").tools(subject)
    old = read(root / "evidence/subject.json")["tools"]
    for key in ("host", "toolchain", "rattle_archive_sha256", "antt_lockfile_sha256"):
        require(old[key] == current[key], f"{key} changed")
    for name in ("rustc", "cargo"):
        commit = next(line for line in old["versions"][name].splitlines() if line.startswith("commit-hash:"))
        require(commit in current["versions"][name].splitlines(), f"wrong {name} commit")
    z3 = "target/tools/z3/bin/z3"
    require(current["sha256"][z3] == old["sha256"][z3], "Z3 binary changed")
    require(any("compiled replay passed" in line for line in current["doctor"]), "doctor replay failed")
    for name in ("target/release/libprovably.rlib", "target/release/libprovably_macros.so",
                 "target/tools/provably-tools.sha256", "scripts/compiler-pins"):
        current["sha256"][name] = sha(subject / name)
    files = [subject / f for f in ("Cargo.toml", "Cargo.lock", "rust-toolchain.toml",
                                    "cli/Cargo.toml", "driver/Cargo.toml", "driver/Cargo.lock",
                                    "macros/Cargo.toml")]
    for rel in ("src", "cli/src", "driver/src", "macros/src"):
        files.extend((subject / rel).rglob("*.rs"))
    sources = {str(p.relative_to(subject)): sha(p) for p in files}
    current["subject_source_sha256"] = fingerprint(sources)
    if (subject / ".git").exists():
        current["subject_head"] = subprocess.check_output(
            ["git", "--no-replace-objects", "rev-parse", "HEAD"], cwd=subject, text=True).strip()
    return current
