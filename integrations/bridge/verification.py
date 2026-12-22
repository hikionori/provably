"""Run the installed verifier. This adapter never decides whether a proof holds."""

from __future__ import annotations

import difflib
import json
import os
import signal
import subprocess
from dataclasses import dataclass
from pathlib import Path
from typing import Any

Json = dict[str, Any]
BACKENDS = {"fast": "z3", "strict": "antt", "hybrid": "antt"}
LEGACY_MODES = {"z3": "fast", "antt": "strict"}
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
    mode: str
    target: str
    root: Path
    selection: str | None = None

    @property
    def backend(self) -> str:
        return BACKENDS[self.mode]

    @property
    def results(self) -> list[Json]:
        return self.report["results"]

    @property
    def proven(self) -> bool:
        return all(item["status"] == "Proven" for item in self.results)

    def decision(self, guard: Json) -> Json:
        return {
            "accepted": self.proven and guard["status"] == "Unchanged",
            "mode": self.mode,
            "guard": guard,
            "verification": self.report,
        }

    def validate_dependencies(self):
        rows = {row["function"]: row for row in self.results}
        require(len(rows) == len(self.results), "ambiguous declaration identity")
        for name, row in rows.items():
            dependencies = row.get("dependencies")
            if row["status"] == "Proven":
                require("open_goals" not in row, f"open obligation reported on a proof of {name}")
                require(
                    isinstance(dependencies, list)
                    and all(
                        isinstance(dep, str) and dep in rows and rows[dep]["status"] == "Proven"
                        for dep in dependencies
                    ),
                    f"unverified or missing dependency for {name}",
                )
            specification = row.get("specification")
            if not isinstance(specification, dict) or "definitions" not in specification:
                continue
            definitions = specification["definitions"]
            require(isinstance(definitions, dict), f"invalid logical definitions in {name}")
            # Definitions use crate-local names. Dependencies are qualified
            # with the exact package, target kind and target in Cargo reports.
            prefix = ""
            if self.target == "--workspace":
                prefix = "::".join(name.split("::", 3)[:3]) + "::"
            for local, definition in definitions.items():
                callee = prefix + local
                require(
                    isinstance(dependencies, list)
                    and callee in dependencies
                    and callee in rows
                    and isinstance(definition, dict)
                    and isinstance(definition.get("expression"), str)
                    and definition["expression"].strip()
                    and isinstance(definition.get("spec"), dict)
                    and definition["spec"].get("pure") is True
                    and pretty(definition["spec"]) == pretty(rows[callee].get("specification")),
                    f"unbound or inconsistent logical definition {callee} in {name}",
                )

    def configurations(self) -> list[Json]:
        """Validate each compiler target separately. Lock only stable selection data."""
        coverage = self.report.get("coverage")
        if not isinstance(coverage, list) or not coverage:
            raise Error("missing verification coverage")
        cargo = self.target == "--workspace"
        groups: dict[str, dict[str, str]] = {}
        for row in self.results:
            name = row["function"]
            key = self.target
            if cargo:
                parts = name.split("::", 3)
                require(len(parts) == 4 and all(parts), f"unqualified Cargo function {name}")
                key = "::".join(parts[:3])
            group = groups.setdefault(key, {})
            group[name] = row["status"]
        targets = []
        for item in coverage:
            require(
                isinstance(item, dict)
                and isinstance(item.get("target"), str)
                and isinstance(item.get("target_triple"), str)
                and item["target_triple"]
                and type(item.get("pointer_width")) is int
                and item["pointer_width"] in (16, 32, 64)
                and all(
                    type(item.get(k)) is int
                    for k in ("annotated", "checked", "proven", "discovered")
                )
                and all(
                    isinstance(item.get(k), list)
                    and all(isinstance(s, str) and s for s in item[k])
                    and len(set(item[k])) == len(item[k])
                    for k in ("omitted", "features")
                ),
                "invalid verification coverage",
            )
            key = item["target"]
            if not cargo:
                key = source_path(self.root, key).relative_to(self.root).as_posix()
            group = groups.pop(key, {})
            require(
                group
                and len(group) == item["checked"]
                and sum(status == "Proven" for status in group.values()) == item["proven"]
                and 0 <= item["annotated"] <= item["discovered"]
                and (self.selection is not None or 0 < item["annotated"] <= item["checked"])
                and item["discovered"] == item["checked"] + len(item["omitted"])
                and not set(group).intersection(item["omitted"])
                and (cargo or not item["omitted"]),
                f"inconsistent verification coverage for {key}",
            )
            targets.append(
                {
                    "target": key,
                    "target_triple": item["target_triple"],
                    "features": sorted(item["features"]),
                    "pointer_width": item["pointer_width"],
                }
            )
        require(not groups, "missing target in verification coverage")
        return sorted(targets, key=lambda target: target["target"])

    def specification(self, *, comparing: bool = False) -> Json:
        """Keep the complete contract of each declaration. Omit volatile span positions."""
        entries = {}
        for item in self.results:
            name = item["function"]
            spec = item.get("specification")
            require(
                item["status"] in {"Proven", "Disproven", "Unknown"}
                # A failed dependency can block its caller. Compare its exact
                # declaration to a protected record, but never bootstrap one.
                or (comparing and item["code"] == "PV0004"),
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
        targets = self.configurations()
        record: Json = {
            "version": 1,
            "backend": self.backend,
            "mode": self.mode,
            "target": self.target,
            "declarations": [entries[key] for key in sorted(entries)],
        }
        if self.target == "--workspace":
            record["targets"] = targets
        return record

    def guard(self, baseline: Json) -> Json:
        try:
            require(self.selection is None, "a filtered check cannot validate a workspace")
            current = self.specification(comparing=True)
            # Legacy records identify exactly one mode per backend. In particular,
            # an AnTT record without a mode never authorizes hybrid verification.
            if "mode" not in baseline and LEGACY_MODES[self.backend] == self.mode:
                del current["mode"]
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
    selector: str
    timeout: int
    binary: str = "cargo-provably"

    @property
    def mode(self) -> str:
        return LEGACY_MODES.get(self.selector, self.selector)

    @property
    def backend(self) -> str:
        return BACKENDS[self.mode]

    @property
    def proof(self) -> str:
        return "SolverVerified" if self.mode == "fast" else "KernelChecked"

    def validate_evidence(self, row: Json, replay_allowed: bool):
        """Require the requested assurance on every row, including dependencies."""
        status = row["status"]
        require(
            row.get("mode") == self.mode,
            f"missing or incorrect verification mode (expected {self.mode})",
        )
        require(row.get("backend") == self.backend, "wrong proof backend")
        require(row.get("cached") is False, "expected a fresh check")
        require(
            row.get("artifact") is None and "evidence_level" not in row,
            "unexpected evidence artifact on an ordinary check",
        )
        spec = row.get("specification")
        require(
            isinstance(spec, dict)
            and all(
                isinstance(spec.get(k), list) and all(isinstance(v, str) for v in spec[k])
                for k in ("requires", "assumes", "invariants")
            )
            and row.get("assumptions") == spec["requires"] + spec["assumes"],
            f"missing specification or inconsistent assumptions for {row['function']}",
        )
        model, replay = row.get("counterexample"), row.get("replay")
        if model is not None:
            require(
                status in {"Unknown", "Disproven"}
                and isinstance(model, dict)
                and all(isinstance(value, str) for value in model.values()),
                "unexpected or malformed counterexample",
            )
        expected = status
        if status == "Proven":
            expected = self.proof
        elif status == "Disproven":
            expected = "ConcreteCounterexample"
            require(
                replay_allowed
                and model is not None
                and isinstance(replay, dict)
                and isinstance(replay.get("arguments"), list)
                and "value" in replay
                and (
                    (replay.get("outcome") == "panic" and replay["value"] is None)
                    or (replay.get("outcome") == "value" and isinstance(replay["value"], str))
                ),
                "no confirmed counterexample from an authorized replay",
            )
        elif candidate(row):
            expected = "UnconfirmedCandidate"
        require(replay is None or status == "Disproven", "unexpected replay on unconfirmed result")
        require(status == "Proven" or row.get("level") is None, "unexpected level on a non-proof")
        require(
            row.get("provenance") == expected,
            f"missing or incorrect provenance (expected {expected})",
        )

        # Hybrid checks can stop before screening, e.g. on a blocked dependency.
        # UNKNOWN screen answers are allowed if the kernel still checked all goals.
        screened = self.mode == "hybrid" and (status == "Proven" or model is not None)
        if "screening" in row or screened:
            screen = row.get("screening")
            counts = ("sat", "unsat", "unknown")
            require(
                self.mode == "hybrid"
                and isinstance(screen, dict)
                and all(type(screen.get(k)) is int and screen[k] >= 0 for k in counts)
                and type(row.get("obligations")) is int
                and sum(screen[k] for k in counts) == row["obligations"]
                and (status != "Proven" or screen["sat"] == 0),
                "missing or inconsistent hybrid screening",
            )

    def check(
        self, path: Path | None, *, replay: bool | None = None, replay_function: str | None = None
    ) -> Run:
        """Preserve the CLI default unless replay is explicitly disabled or requested."""
        options = []
        if replay_function is not None:
            require(path is None and replay is None, "incompatible replay options")
            options = ["--replay", "--function", replay_function]
        elif replay is True:
            require(path is not None, "Cargo replay requires a fixed function")
            options = ["--replay"]
        elif replay is False:
            options = ["--no-replay"]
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
                "--backend" if self.selector in LEGACY_MODES else "--mode",
                self.selector,
                "--no-cache",
                *options,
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
            self.validate_evidence(
                row,
                (path is not None and replay is not False) or replay_function == row["function"],
            )
            if row["status"] == "Proven":
                require(row["function"], "missing proven function name")
                require(row.get("level") in ("L2", "L3", "L4"), "unknown static assurance level")
                require(
                    type(row.get("obligations")) is int and row["obligations"] > 0,
                    "missing proof obligations",
                )
        run = Run(report, self.mode, target, self.root, replay_function)
        run.validate_dependencies()
        expected = 0 if run.proven else 1
        if any(row["status"] in {"Blocked", "Unsupported", "InternalError"} for row in results):
            expected = 2
        require(
            code == expected,
            f"unexpected verifier exit {code} for these diagnostic statuses",
        )
        if run.proven:
            run.configurations()
        return run

    def review(
        self, path: Path | None, baseline: Json, *, regression: bool = False
    ) -> tuple[Run, Json]:
        """Preflight contracts before executing a candidate. Compare again after replay."""
        run = self.check(path, replay=False)
        guard = run.guard(baseline)
        if (
            path is not None
            and guard["status"] == "Unchanged"
            and any(candidate(row) for row in run.results)
        ):
            # Only the locked standalone regression action opts into product inputs.
            run = self.check(path, replay=True if regression else None)
            guard = run.guard(baseline)
        return run, guard


def candidate(row: Json) -> bool:
    return row["status"] == "Unknown" and isinstance(row.get("counterexample"), dict)


def load_lock(path: Path) -> Json:
    data = parse(path.read_bytes())
    require(
        type(data.get("version")) is int
        and data["version"] == 1
        and isinstance(data.get("target"), str)
        and isinstance(data.get("declarations"), list)
        and data["declarations"]
        and all(isinstance(item, dict) for item in data["declarations"]),
        "invalid or empty specification baseline",
    )
    return data
