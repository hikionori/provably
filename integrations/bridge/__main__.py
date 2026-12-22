"""Command-line, editor and agent interfaces to the Provably JSON verifier."""

import argparse
import sys
from pathlib import Path

from lsp import Lsp
from mcp import Mcp
from regressions import cargo_path, generate, selected
from transport import serve
from verification import (
    BACKENDS, LEGACY_MODES, Error, Verifier, load_lock, pretty, require, source_path,
)


class Once(argparse.Action):
    """Reject ambiguous policies and targets before running a verifier."""

    def __call__(self, parser, namespace, values, option_string=None):
        if getattr(namespace, self.dest, None) is not None:
            parser.error(f"{option_string} can only be specified once")
        setattr(namespace, self.dest, self.const if self.nargs == 0 else values)


def run() -> int:
    parser = argparse.ArgumentParser(prog="python3 -I integrations/bridge")
    common = argparse.ArgumentParser(add_help=False)
    common.add_argument("--root", type=Path, action=Once, help="trusted project root")
    policy = common.add_mutually_exclusive_group()
    policy.add_argument(
        "--mode", choices=BACKENDS, action=Once, help="fast (bridge default), strict or hybrid verification"
    )
    policy.add_argument("--backend", choices=LEGACY_MODES, action=Once, help="legacy alias for fast or strict")
    common.add_argument("--timeout", type=int, action=Once, help="wall time per check in seconds (default 120)")
    commands = parser.add_subparsers(dest="action", required=True)
    for name, help_text in [
        ("lsp", "serve versioned diagnostics for saved Rust documents over stdio"),
        ("mcp", "serve a fixed reviewed verification target over stdio"),
        ("snapshot", "write a new contract baseline for independent review"),
        ("guard", "compare the reviewed baseline and require a successful check"),
        ("regress", "print Rust tests for confirmed replay failures"),
    ]:
        cmd = commands.add_parser(name, parents=[common], help=help_text)
        if name == "lsp":
            cmd.add_argument(
                "--verifier", type=Path, action=Once, help="absolute path to trusted cargo-provably"
            )
            cmd.add_argument(
                "--workspace", action=Once, nargs=0, const=True, help="check workspace on each save"
            )
        else:
            selectors = cmd.add_mutually_exclusive_group(required=True)
            selectors.add_argument("--file", action=Once, help="standalone Rust file relative to the root")
            selectors.add_argument("--workspace", action=Once, nargs=0, const=True)
            cmd.add_argument(
                "--lock",
                type=Path,
                action=Once,
                required=name != "regress",
                help="baseline path relative to cwd",
            )
        if name in ("regress", "mcp"):
            cmd.add_argument(
                "--function", action=Once, help="opt in to Cargo replay of this exact reviewed library function"
            )
    args = parser.parse_args()
    if args.timeout is None:
        args.timeout = 120
    root = (args.root or Path.cwd()).resolve(strict=True)
    require(root.is_dir() and args.timeout > 0, "expected project directory and positive timeout")
    binary = "cargo-provably"
    if args.action == "lsp" and args.verifier:
        require(args.verifier.is_absolute(), "verifier path must be absolute")
        binary = str(args.verifier)
    verifier = Verifier(root, args.mode or args.backend or "z3", args.timeout, binary)
    if args.action == "lsp":
        return serve(Lsp(verifier, bool(args.workspace)), lsp=True)
    path = source_path(root, args.file) if args.file is not None else None
    if args.action == "snapshot":
        data = pretty(verifier.check(path, replay=False).specification())
        with args.lock.open("x", encoding="utf-8") as out:
            out.write(data)
        print(
            f"Review {args.lock} independently. Run guard to check the implementation.",
            file=sys.stderr,
        )
        return 0
    if args.action == "regress" and path is None:
        require(args.function and args.lock, "Cargo replay requires --function and --lock")

    # Read before running user code. MCP clients cannot request a different target or lock.
    baseline = load_lock(args.lock) if args.lock else None
    if baseline is not None:
        target = path.relative_to(root).as_posix() if path else "--workspace"
        require(baseline["target"] == target, "target differs from the reviewed baseline")
        require(
            baseline.get("backend") == verifier.backend, "backend differs from the reviewed baseline"
        )
        require(
            baseline.get("mode", LEGACY_MODES[verifier.backend]) == verifier.mode,
            "mode differs from the reviewed baseline",
        )
    function = getattr(args, "function", None)
    if function is not None:
        if path is not None or baseline is None:
            raise Error("--function requires --workspace and --lock")
        cargo_path(function)
        selected(baseline["declarations"], function)
    if args.action == "regress":
        sys.stdout.write(generate(verifier, path, baseline, function))
        return 0
    if baseline is None:
        raise Error("missing review record")
    if args.action == "mcp":
        return serve(Mcp(verifier, path, baseline, function), lsp=False)

    result, guard = verifier.review(path, baseline)
    decision = result.decision(guard)
    sys.stdout.write(pretty(decision))
    return 0 if decision["accepted"] else 1


if __name__ == "__main__":
    try:
        sys.exit(run())
    except (Error, OSError, ValueError, RuntimeError) as exc:
        print(f"Provably integration failed ({exc})", file=sys.stderr)
        sys.exit(2)
