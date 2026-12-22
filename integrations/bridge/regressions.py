"""Emit concrete Rust regression tests only after a successful compiled replay."""

from __future__ import annotations

from pathlib import Path
import re
import struct

from verification import Error, Json, Run, Verifier, candidate, pretty, require

# Never emit arbitrary compiler diagnostics or model strings as Rust code.
INTEGER = re.compile(r"(-?(?:0|[1-9][0-9]{0,38}))([ui])(8|16|32|64|128|size)")
KEYWORDS = frozenset(
    """as async await break const continue dyn else enum extern false fn for if impl in let
    loop match mod move mut pub ref return static struct trait true type unsafe use where while
    abstract become box do final gen macro override priv try typeof unsized virtual yield""".split()
)


def literal_type(value: object) -> str | None:
    if value in ("true", "false"):
        return "bool"
    if not isinstance(value, str) or not (match := INTEGER.fullmatch(value)):
        return None
    digits, kind, width = match.groups()
    # Replay runs on this host. Keep the full decimal model, including u128::MAX.
    bits = struct.calcsize("P") * 8 if width == "size" else int(width)
    if digits == "-0":
        return None
    if kind == "u":
        valid = 0 <= int(digits) < 1 << bits
    else:
        valid = -(1 << (bits - 1)) <= int(digits) < 1 << (bits - 1)
    return kind + width if valid else None


# Count every scalar and container, including a top-level shared reference.
# These bounds match the CLI's concrete replay limits.
MAX_NODES = 1024
MAX_DEPTH = 16
MAX_ARRAY = 256


def render_arguments(data: object) -> str:
    """Reconstruct expressions only from typed leaves and known constructors."""
    if not isinstance(data, list) or len(data) > MAX_NODES:
        raise Error("invalid or excessive replay argument list")
    remaining = MAX_NODES

    def render(value: object, depth: int) -> tuple[str, object]:
        nonlocal remaining
        require(depth <= MAX_DEPTH and remaining > 0, "replay argument limit exceeded")
        remaining -= 1
        if isinstance(value, str) and (kind := literal_type(value)):
            return value, kind
        if not isinstance(value, dict) or len(value) != 1:
            raise Error("expected one typed literal or replay constructor")
        [(tag, contents)] = value.items()
        if tag == "shared":
            require(depth == 0, "nested replay reference")
            expression, shape = render(contents, depth + 1)
            return "&" + expression, ("shared", shape)
        if tag not in ("array", "tuple") or not isinstance(contents, list):
            raise Error("invalid replay constructor")
        require(len(contents) <= remaining, "replay argument limit exceeded")
        if tag == "array":
            require(len(contents) <= MAX_ARRAY, "replay array length limit exceeded")
        elements = [render(part, depth + 1) for part in contents]
        body = ", ".join(text for text, _ in elements)
        shapes = tuple(shape for _, shape in elements)
        if tag == "array":
            require(all(shape == shapes[0] for shape in shapes), "inconsistent replay array types")
            return f"[{body}]", ("array", shapes)
        # The trailing comma distinguishes a one-element tuple from parentheses.
        comma = "," if len(elements) == 1 else ""
        return f"({body}{comma})", ("tuple", shapes)

    return ", ".join(render(value, 0)[0] for value in data)


def identifier(part: str) -> str:
    # rustc removes raw identifier prefixes when constructing definition paths.
    part = part.removeprefix("r#")
    require(
        re.fullmatch(r"[A-Za-z_][A-Za-z_0-9]*", part)
        and part not in {"self", "super", "crate", "Self", "_"},
        "expected an ASCII free-function path",
    )
    return "r#" + part if part in KEYWORDS else part


def cargo_path(function: str) -> str:
    parts = function.split("::")
    require(
        len(parts) >= 4
        and re.fullmatch(r"[A-Za-z_0-9][A-Za-z_0-9-]*", parts[0])
        and parts[1] == "lib",
        "expected an exact PACKAGE::lib::TARGET::PATH::FUNCTION",
    )
    parts[2] = parts[2].replace("-", "_")
    return "::" + "::".join(map(identifier, parts[2:]))


def selected(rows: list[Json], function: str) -> Json:
    matches = [row for row in rows if row.get("function") == function]
    require(len(matches) == 1, f"expected exactly one reviewed declaration of {function}")
    return matches[0]


def regression_tests(run: Run) -> str:
    cases = []
    if run.selection is not None:
        rows = [selected(run.results, run.selection)]
        target = cargo_path(run.selection)
    else:
        require(run.target != "--workspace", "Cargo replay requires a fixed function")
        rows = run.results
    for item in rows:
        replay = item.get("replay")
        if item["status"] != "Disproven" or not replay:
            continue
        if run.selection is None:
            target = "super::" + identifier(item["function"])
        name = target.split("::")[-1].removeprefix("r#")
        require(
            isinstance(replay, dict) and {"arguments", "outcome", "value"} <= replay.keys(),
            "invalid replay",
        )
        call = f"{target}({render_arguments(replay['arguments'])})"
        outcome, value = replay["outcome"], replay["value"]
        require(
            (outcome == "panic" and value is None) or (outcome == "value" and literal_type(value)),
            "unrecognized replay outcome",
        )
        if "z3_unique_result" in replay:
            expected = replay["z3_unique_result"]
            require(
                literal_type(expected)
                and (value is None or literal_type(expected) == literal_type(value))
                and value != expected,
                "invalid unique replay result",
            )
            stmt = (
                "// Z3 found a unique result for this concrete input.\n"
                f"        assert_eq!({call}, {expected});"
            )
        elif outcome == "panic":
            stmt = f"let _ = {call};"
        else:
            stmt = f'assert_ne!({call}, {value}, "reproduced the contract violation");'
        cases.append(f"    #[test]\n    fn regression_{name}() {{\n        {stmt}\n    }}\n")
    require(cases, "no confirmed counterexample with a supported replay")
    return (
        "// Compile with overflow checks. Run the verifier again for the full contract.\n"
        "#[cfg(test)]\nmod provably_regressions {\n" + "\n".join(cases) + "}\n"
    )


def generate(
    verifier: Verifier, path: Path | None, baseline: Json | None, function: str | None
) -> str:
    if path is not None and baseline is None:
        return regression_tests(verifier.check(path))
    if baseline is None:
        raise Error("Cargo replay requires --lock")
    run, guard = verifier.review(path, baseline, regression=True)
    require(guard["status"] == "Unchanged", "reviewed contracts changed or unavailable")
    if path is not None:
        return regression_tests(run)
    if function is None:
        raise Error("Cargo replay requires --function")
    # A complete check first binds the selected function to its reviewed workspace.
    # A filtered result can supply replay evidence but never approve the workspace.
    cargo_path(function)
    require(candidate(selected(run.results, function)), "no candidate for the selected function")
    replay = verifier.check(None, replay_function=function)
    for row in replay.results:
        require(
            row["function"] == function or row["status"] == "Proven",
            "unverified replay dependency",
        )
    selection = replay.specification()
    for target in selection["targets"]:
        require(target in baseline["targets"], "replay target differs from the lock")
    for item in selection["declarations"]:
        approved = selected(baseline["declarations"], item["function"])
        require(pretty(item) == pretty(approved), "replay declaration differs from the lock")
    _, guard = verifier.review(None, baseline)
    require(guard["status"] == "Unchanged", "workspace contracts changed during replay")
    return regression_tests(replay)
