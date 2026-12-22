"""Run the installed verifier. This adapter never decides whether a proof holds."""

from __future__ import annotations

import difflib
import json
import os
import re
import signal
import struct
import subprocess
from dataclasses import dataclass
from pathlib import Path
from typing import Any

Json = dict[str, Any]
CODES = {
    "PV0000": "Proven",
    "PV0001": "Disproven",
    "PV0002": "Unknown",
    "PV0003": "Unsupported",
    "PV0004": "Blocked",
    "PV0005": "InternalError",
    "PV0006": "Blocked",
}


class Error(Exception):
    """Verification could not be interpreted or the selected input was invalid."""


def require(condition, message: str):
    if not condition:
        raise Error(message)


def pretty(data) -> str:
    return json.dumps(data, ensure_ascii=False, indent=2, sort_keys=True) + "\n"


def parse(data: bytes) -> Json:
    def unique(pairs):
        obj = {}
        for key, value in pairs:
            require(key not in obj, f"duplicate JSON key {key!r}")
            obj[key] = value
        return obj

    def invalid(value):
        raise Error(f"invalid JSON number {value}")

    try:
        obj = json.loads(data.decode("utf-8"), object_pairs_hook=unique, parse_constant=invalid)
    except (ValueError, RecursionError) as exc:
        raise Error(f"expected UTF-8 JSON ({exc})") from exc
    require(isinstance(obj, dict), "expected a JSON object")
    return obj


def source_path(root: Path, name: object) -> Path:
    if not isinstance(name, str) or not name or "\x00" in name:
        raise Error("invalid file name")
    try:
        path = (root / name).resolve(strict=True)
    except (OSError, RuntimeError, ValueError) as exc:
        raise Error(f"cannot resolve {name!r} ({exc})") from exc
    require(path.is_relative_to(root), "input outside the workspace")
    require(path.suffix == ".rs" and path.is_file(), "expected a Rust source file")
    return path


def execute(command: list[str], root: Path, timeout: int) -> tuple[Json, int]:
    with subprocess.Popen(
        command,
        cwd=root,
        stdin=subprocess.DEVNULL,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        start_new_session=True,
    ) as child:
        try:
            out, err = child.communicate(timeout=timeout)
        except subprocess.TimeoutExpired as exc:
            # Kill the verifier's process group. Independently grouped subprocesses
            # may survive until their own timeout.
            if os.name == "posix":
                try:
                    os.killpg(child.pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass
            else:
                child.kill()
            child.communicate()
            raise Error(f"verification exceeded {timeout} s") from exc
        try:
            return parse(out), child.returncode
        except Error as exc:
            detail = err.decode("utf-8", errors="replace")[:2000]
            raise Error(f"cargo-provably exited {child.returncode} ({exc})\n{detail}") from exc


@dataclass(frozen=True)
class Run:
    report: Json
    backend: str
    target: str
    root: Path

    @property
    def results(self) -> list[Json]:
        return self.report["results"]

    @property
    def proven(self) -> bool:
        return all(item["status"] == "Proven" for item in self.results)

    def specification(self) -> Json:
        """Keep the complete contract of each declaration. Omit volatile span positions."""
        entries = {}
        for item in self.results:
            name = item["function"]
            spec = item.get("specification")
            require(
                item["status"] in {"Proven", "Disproven", "Unknown"},
                f"{name} is {item['status']}, cannot establish a baseline ({item['message']})",
            )
            require(
                isinstance(spec, dict)
                and isinstance(spec.get("signature"), str)
                and spec["signature"].strip()
                and all(
                    isinstance(spec.get(key), list)
                    and all(isinstance(part, str) for part in spec[key])
                    for key in (
                        "requires",
                        "ensures",
                        "assumes",
                        "invariants",
                        "loop_invariants",
                        "decreases",
                    )
                )
                and isinstance(spec.get("signed"), bool)
                and isinstance(spec.get("types"), dict)
                and (
                    spec["ensures"]
                    or spec["invariants"]
                    or spec.get("safety") is True
                    or (isinstance(spec.get("frames"), list) and spec["frames"])
                )
                and isinstance(item.get("assumptions"), list),
                f"missing specification or assumptions for {name}",
            )
            span = item.get("span")
            if not isinstance(span, dict):
                raise Error(f"no declaration location for {name}")
            path = source_path(self.root, span.get("file")).relative_to(self.root).as_posix()
            require(self.target in {"--workspace", path}, f"unexpected source {path}")
            # Cargo names include package, target kind, target name and module.
            key = (path, name)
            require(name, "invalid declaration identity")
            require(key not in entries, f"ambiguous declaration {name} in {path}")
            entries[key] = {
                "file": path,
                "function": name,
                "specification": spec,
                "assumptions": item["assumptions"],
            }
        return {
            "version": 1,
            "backend": self.backend,
            "target": self.target,
            "declarations": [entries[key] for key in sorted(entries)],
        }

    def guard(self, baseline: Json) -> Json:
        try:
            current = self.specification()
        except Error as exc:
            return {"status": "Unavailable", "reason": str(exc)}
        diff = "".join(
            difflib.unified_diff(
                pretty(baseline).splitlines(keepends=True),
                pretty(current).splitlines(keepends=True),
                "reviewed",
                "current",
            )
        )
        return {"status": "Changed" if diff else "Unchanged", "diff": diff}


@dataclass(frozen=True)
class Verifier:
    root: Path
    backend: str
    timeout: int
    binary: str = "cargo-provably"

    def check(self, path: Path | None) -> Run:
        """A missing path means the whole workspace, never an empty selection."""
        target = "--workspace"
        if path is not None:
            path = source_path(self.root, str(path))
            target = path.relative_to(self.root).as_posix()
            before = path.read_bytes()
        report, code = execute(
            [
                self.binary,
                "check",
                str(path) if path else target,
                "--format",
                "json",
                "--backend",
                self.backend,
                "--no-cache",
            ],
            self.root,
            self.timeout,
        )
        if path is not None:
            require(path.read_bytes() == before, "source changed during verification")
        require(
            type(report.get("schema_version")) is int and report["schema_version"] == 1,
            "unsupported verifier schema",
        )
        results = report.get("results")
        if not isinstance(results, list) or not results:
            raise Error("empty verification results")
        for row in results:
            require(
                isinstance(row, dict)
                and all(
                    isinstance(row.get(k), str) for k in ("function", "status", "message", "code")
                )
                and CODES.get(row["code"]) == row["status"],
                "invalid verification result",
            )
            if row["status"] == "Proven":
                require(row.get("backend") == self.backend, "wrong proof backend")
                require(row.get("cached") is False, "expected a fresh proof")
                require(row["function"], "missing proven function name")
                require(
                    type(row.get("obligations")) is int and row["obligations"] > 0,
                    "missing proof obligations",
                )
        run = Run(report, self.backend, target, self.root)
        require(
            code in (0, 1, 2) and run.proven == (code == 0),
            f"unexpected verifier exit {code} for these diagnostic statuses",
        )
        if run.proven:
            # The bridge never requests a partial --function selection.
            coverage = report.get("coverage")
            if not isinstance(coverage, list) or not coverage:
                raise Error("missing verification coverage")
            count = 0
            for item in coverage:
                require(
                    isinstance(item, dict)
                    and all(
                        type(item.get(k)) is int
                        for k in ("annotated", "checked", "proven", "discovered")
                    )
                    and 0 < item["annotated"] <= item["checked"] == item["proven"]
                    and isinstance(item.get("omitted"), list)
                    and item["discovered"] == item["checked"] + len(item["omitted"])
                    and (path is None or not item["omitted"]),
                    "inconsistent verification coverage",
                )
                count += item["checked"]
            require(count == len(results), "coverage and result counts disagree")
        return run


def load_lock(path: Path) -> Json:
    data = parse(path.read_bytes())
    require(
        data.get("version") == 1
        and isinstance(data.get("target"), str)
        and isinstance(data.get("declarations"), list)
        and data["declarations"],
        "invalid or empty specification baseline",
    )
    return data


# Never emit arbitrary compiler diagnostics or model strings as Rust code.
INTEGER = re.compile(r"(-?(?:0|[1-9][0-9]{0,38}))([ui])(8|16|32|64|128|size)")


def literal(value: object) -> bool:
    if value in ("true", "false"):
        return True
    if not isinstance(value, str) or not (match := INTEGER.fullmatch(value)):
        return False
    digits, kind, width = match.groups()
    # Standalone replay compiles on this host. Preserve the full decimal model.
    bits = struct.calcsize("P") * 8 if width == "size" else int(width)
    if kind == "u":
        return not digits.startswith("-") and int(digits) < 1 << bits
    return -(1 << (bits - 1)) <= int(digits) < 1 << (bits - 1)


def regression_tests(run: Run) -> str:
    require(run.target != "--workspace", "generate tests for a standalone file")
    cases = []
    for item in run.results:
        replay = item.get("replay")
        if item["status"] != "Disproven" or not replay:
            continue
        name = item["function"]
        require(re.fullmatch(r"[A-Za-z_][A-Za-z_0-9]*", name), "expected a free function")
        require(isinstance(replay, dict), "invalid replay")
        args = replay.get("arguments")
        require(
            isinstance(args, list) and all(literal(arg) for arg in args),
            "expected concrete integer or boolean arguments",
        )
        call = f"super::{name}({', '.join(args)})"
        outcome, value = replay.get("outcome"), replay.get("value")
        if outcome == "panic":
            stmt = f"let _ = {call};"
        elif outcome == "value" and literal(value):
            stmt = f'assert_ne!({call}, {value}, "reproduced the contract violation");'
        else:
            raise Error("unrecognized replay outcome")
        cases.append(f"    #[test]\n    fn regression_{name}() {{\n        {stmt}\n    }}\n")
    require(cases, "no confirmed scalar counterexample available")
    return (
        "// Compile with overflow checks. Run the verifier again for the full contract.\n"
        "#[cfg(test)]\nmod provably_regressions {\n" + "\n".join(cases) + "}\n"
    )
