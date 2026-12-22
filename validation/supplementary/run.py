#!/usr/bin/env python3
"""Rerun every frozen supplemental oracle in a new directory, offline."""

import argparse
import csv
import json
import os
from pathlib import Path
import shlex
import shutil
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parent))
from frozen import AUDIT_COMMIT, BASE_COMMIT, ISOLATED, PIN, STUDIES, check_pin, require, sha256

NIGHTLY = "nightly-2026-08-15"
I686 = "CARGO_TARGET_I686_UNKNOWN_LINUX_GNU_"
TOOLS = (
    "target/release/cargo-provably", "target/release/libprovably.rlib",
    "driver/target/release/provably-driver", "target/tools/z3/bin/z3",
    "target/tools/antt/target/release/antt", "target/tools/antt/target/release/antt-core",
)


def environment(subject, temp):
    env = os.environ.copy()
    for key in ("Z3", "ANTT", "PROVABLY_DRIVER", "CARGO_TARGET_DIR", "CARGO_BUILD_TARGET",
                "CARGO_BUILD_BUILD_DIR", "SUPPLEMENTARY_RECEIPTS",
                "RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS", "RUSTC_WRAPPER", "RUSTC_WORKSPACE_WRAPPER",
                "CARGO_PROFILE_DEV_DEBUG_ASSERTIONS", "CARGO_INCREMENTAL", "RUSTC"):
        env.pop(key, None)
    release = subject / "target/release"
    # Cargo can prefer a plugin in CARGO_HOME/bin over PATH. Route only the
    # explicit subcommand to this subject. Leave all real Cargo builds alone.
    cargo = shutil.which("cargo", path=env["PATH"])
    require(cargo, "Missing Cargo")
    proxy = temp / "bin/cargo"
    proxy.parent.mkdir(mode=0o700)
    capture = [sys.executable, "-IB", str(Path(__file__).resolve().with_name("capture.py")),
               str(release / "cargo-provably")]
    proxy.write_text(
        '#!/bin/sh\nif [ "$1" = provably ]; then\n'
        f'  exec {shlex.join(capture)} "$@"\nfi\n'
        f'exec {shlex.quote(os.path.abspath(cargo))} "$@"\n'
    )
    proxy.chmod(0o700)
    require(not (release / "cargo").exists(), f"Unexpected Cargo override in {release}")
    env.update(PROVABLY_ROOT=str(subject), PROVABLY_RELEASE=str(release),
               PATH=f"{release}{os.pathsep}{proxy.parent}{os.pathsep}{env['PATH']}", CARGO_NET_OFFLINE="true",
               CARGO_TERM_COLOR="never", RUSTUP_TOOLCHAIN=NIGHTLY, CARGO_BUILD_JOBS="1",
               TMPDIR=str(temp), XDG_CACHE_HOME=str(temp / "cache"))
    return env


def tools(subject):
    return {name: sha256(subject / name) for name in TOOLS}


def probe(audit, env, tmp):
    runner = shlex.split(env.get(I686 + "RUNNER", ""))
    require(runner, "Source the prepared i686 env.sh as described in platform/README.md")
    flags = shlex.split(env.get(I686 + "RUSTFLAGS", ""))
    exe = tmp / "width"
    subprocess.run(["rustc", "+" + NIGHTLY, "--target", "i686-unknown-linux-gnu",
                    "-Coverflow-checks=yes", *flags, audit / "platform/width.rs", "-o", exe],
                   env=env, check=True)
    version = subprocess.check_output([*runner, "--version"], env=env, text=True)
    message = subprocess.check_output([*runner, exe], env=env, text=True)
    require("Compiled 32-bit Rust probe passed." in message, message)
    return dict(version=version.splitlines()[0], command=runner, rustflags=flags,
                sha256=sha256(Path(shutil.which(runner[0], path=env["PATH"]))), probe=message.strip())


def scripts(study, audit, out, subject):
    """Each destination is empty. Never use the original premises/ as a working tree."""
    release = subject / "target/release"
    folder = out / study
    script = audit / study / "run.py"
    if study == "replication":
        yield script, [folder / "observed"], None
    elif study == "arithmetic":
        yield script.with_name("study.py"), ["--release", release, "--out", folder,
                                             "--report", folder / "results.tsv"], None
        yield script.with_name("recheck.py"), [folder], None
    elif study == "selection":
        yield script.with_name("exercise.py"), ["--out", folder / "evidence"], None
    elif study == "generics":
        yield script, ["--subject", subject, "--out", folder], None
    elif study == "frontend":
        yield script, ["--release", release, "--out", folder], None
        for case in ISOLATED[study]:
            yield script, ["--release", release, "--out", folder / "isolated" / case, "--case", case], None
    elif study == "composition":
        yield script, [folder], None
    elif study == "ownership":
        yield script, ["--out", folder, "--raw", folder / "raw"], None
    elif study == "premises":
        folder.mkdir()
        for name in ("run.py", "sample.rs"):
            shutil.copyfile(script.with_name(name), folder / name)
        yield folder / "run.py", [], None
    else:
        folder.mkdir()
        if study == "sequences":
            args = ["--release-dir", release]
            yield script, [*args, "--out", folder], folder / "observations.tsv"
            for pair in ISOLATED[study]:
                dest = folder / "isolated" / pair
                dest.mkdir(parents=True)
                yield script, [*args, "--out", dest, "--pair", pair], dest / "observations.tsv"
        elif study == "formulas":
            yield script, ["--logs", folder / "raw"], folder / "results.csv"
        elif study == "parametric":
            yield script, ["--release-dir", release, "--keep", folder / "raw"], folder / "results.tsv"
        elif study == "incremental":
            yield script, [], folder / "observations.csv"
        elif study in ("pointers", "recurrences"):
            yield script, [], folder / "results.tsv"
        else:
            raise ValueError(study)


def exercise(study, audit, out, subject, env):
    # Selection uses the original human transcript, including cache hit annotations.
    if study != "selection":
        folder = out / "receipts" / study
        folder.mkdir(parents=True)
        env = dict(env, SUPPLEMENTARY_RECEIPTS=str(folder))
    with (out / "logs" / (study + ".txt")).open("w") as log:
        for script, args, table in scripts(study, audit, out, subject):
            # Two generators import sibling Python modules. -E and -s still disable
            # PYTHONOPTIMIZE, PYTHONPATH and the per-user site in these processes.
            flags = "-EBs" if study in ("frontend", "arithmetic") else "-IB"
            cmd = [sys.executable, flags, str(script), *map(str, args)]
            print("+", shlex.join(cmd), file=log, flush=True)
            completed = subprocess.run(cmd, cwd=out, env=env, stdout=log if table is None
                                       else subprocess.PIPE, stderr=log)
            if table is not None:
                table.write_bytes(completed.stdout)
            if completed.returncode:
                log.flush()
                detail = Path(log.name).read_text()[-1200:]
                raise ValueError(f"exit {completed.returncode} from {script}, see {log.name}\n{detail}")
    if study == "incremental":
        # The script leaves its Cargo builds and logs in a private temp folder.
        base, = Path(env["TMPDIR"]).glob("provably-incremental-*")
        for path in base.glob("*/*"):
            if path.parent.name in ("project", "compiled", "shared", "proof"):
                continue
            if path.suffix in (".json", ".txt", ".rs"):
                dst = out / study / "raw" / path.parent.name / path.name
                dst.parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(path, dst)
    # Keep generated Rust and reports, discard only the runner's own rebuildable binaries.
    for path in (out / study).glob("**/*"):
        if path.is_file() and path.name in {"oracle", "native", "driver", "libsubjects.rlib"}:
            path.unlink()


def execute(audit, subject, out, record):
    scope = check_pin(audit)
    with tempfile.TemporaryDirectory(prefix="supplementary-") as directory:
        tmp = Path(directory)
        env = environment(subject, tmp)
        record["sha256"] = tools(subject)
        record["doctor"] = subprocess.check_output(["cargo", "provably", "doctor"],
                                                    cwd=subject, env=env, text=True).splitlines()
        doctor = "\n".join(record["doctor"])
        for name in ("driver/target/release/provably-driver", "target/tools/z3/bin/z3", "target/tools/antt"):
            require(str((subject / name).resolve()) in doctor, f"Unexpected doctor tool path for {name}")
        record["rustc"] = subprocess.check_output(["rustc", "-vV"], env=env, text=True).splitlines()
        record["cargo"] = subprocess.check_output(["cargo", "-V"], env=env, text=True).strip()
        record["i686"] = probe(audit, env, tmp)
        from compare import compare, evidence_totals
        for study in STUDIES:
            print(f"Running {study}", flush=True)
            observation = {"passed": False}
            record["studies"][study] = observation
            try:
                exercise(study, audit, out, subject, env)
                observation.update(compare(study, audit, out, scope, env))
                observation["passed"] = True
                print(f"  {study} passed", flush=True)
            except (ValueError, KeyError, IndexError, TypeError, SyntaxError, csv.Error,
                    OSError, subprocess.SubprocessError) as exc:
                observation["error"] = str(exc)
                print(f"  {study} failed: {exc}", file=sys.stderr, flush=True)
            save(out, record)
        require(record["sha256"] == tools(subject), "Subject executables changed during rerun")
        check_pin(audit)
        if all(record["studies"][s]["passed"] for s in STUDIES):
            record["evidence_totals"] = evidence_totals(record["studies"])
            record["passed"] = True


def save(out, record):
    pending = out / ".summary.tmp"
    pending.write_text(json.dumps(record, indent=2, sort_keys=True) + "\n")
    pending.replace(out / "summary.json")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ("audit-root", "subject", "output"):
        parser.add_argument("--" + key, type=Path, required=True)
    options = parser.parse_args()
    subject, audit, out = [p.resolve() for p in (options.subject, options.audit_root, options.output)]
    if out.is_relative_to(audit) or out.exists():
        parser.error("--output must be a new directory outside the frozen audit")
    (out / "logs").mkdir(parents=True)
    record = dict(passed=False, studies={}, subject=str(subject), audit_root=str(audit),
                  baseline_subject=BASE_COMMIT, audit_commit=AUDIT_COMMIT, audit_sha256=PIN)
    save(out, record)
    try:
        execute(audit, subject, out, record)
    except (ValueError, OSError, subprocess.SubprocessError) as exc:
        record["error"] = str(exc)
        print(exc, file=sys.stderr)
    save(out, record)
    print(out / "summary.json")
    return 0 if record["passed"] else 1


if __name__ == "__main__":
    sys.exit(main())
