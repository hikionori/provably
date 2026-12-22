"""Command-line, editor and agent interfaces to the Provably JSON verifier."""

import argparse
import sys
from pathlib import Path

from lsp import Lsp
from mcp import Mcp
from transport import serve
from verification import Error, Verifier, load_lock, pretty, regression_tests, require, source_path


def run() -> int:
    parser = argparse.ArgumentParser(prog="python3 -I integrations/bridge")
    common = argparse.ArgumentParser(add_help=False)
    common.add_argument("--root", type=Path, default=Path.cwd(), help="trusted project root")
    common.add_argument("--backend", choices=("z3", "antt"), default="z3")
    common.add_argument("--timeout", type=int, default=120, help="wall time per check in seconds")
    commands = parser.add_subparsers(dest="mode", required=True)
    for name, help_text in [
        ("lsp", "serve versioned diagnostics for saved Rust documents over stdio"),
        ("mcp", "serve a fixed reviewed verification target over stdio"),
        ("snapshot", "write a new contract baseline for independent review"),
        ("guard", "compare the reviewed baseline and require a successful check"),
        ("regress", "print Rust tests for confirmed failures in a standalone file"),
    ]:
        cmd = commands.add_parser(name, parents=[common], help=help_text)
        if name == "lsp":
            cmd.add_argument(
                "--verifier", type=Path, help="absolute path to trusted cargo-provably"
            )
            cmd.add_argument(
                "--workspace", action="store_true", help="check workspace on each save"
            )
        else:
            selectors = cmd.add_mutually_exclusive_group(required=True)
            selectors.add_argument("--file", help="standalone Rust file relative to the root")
            if name != "regress":
                selectors.add_argument("--workspace", action="store_true")
        if name in ("guard", "snapshot", "mcp"):
            cmd.add_argument(
                "--lock", type=Path, required=True, help="baseline path relative to cwd"
            )
    args = parser.parse_args()
    root = args.root.resolve(strict=True)
    require(root.is_dir() and args.timeout > 0, "expected project directory and positive timeout")
    binary = "cargo-provably"
    if args.mode == "lsp" and args.verifier:
        require(args.verifier.is_absolute(), "verifier path must be absolute")
        binary = str(args.verifier)
    verifier = Verifier(root, args.backend, args.timeout, binary)
    if args.mode == "lsp":
        return serve(Lsp(verifier, args.workspace), lsp=True)
    path = source_path(root, args.file) if args.file else None
    if args.mode in ("guard", "mcp"):
        # Read before running user code. MCP clients cannot request a different target or lock.
        baseline = load_lock(args.lock)
        target = path.relative_to(root).as_posix() if path else "--workspace"
        require(baseline["target"] == target, "target differs from the reviewed baseline")
        require(
            baseline.get("backend") == args.backend, "backend differs from the reviewed baseline"
        )
        if args.mode == "mcp":
            return serve(Mcp(verifier, path, baseline), lsp=False)

    result = verifier.check(path)
    if args.mode == "regress":
        sys.stdout.write(regression_tests(result))
    elif args.mode == "snapshot":
        data = pretty(result.specification())
        with args.lock.open("x", encoding="utf-8") as out:
            out.write(data)
        print(
            f"Review {args.lock} independently. Run guard to check the implementation.",
            file=sys.stderr,
        )
    else:
        guard = result.guard(baseline)
        accepted = result.proven and guard["status"] == "Unchanged"
        sys.stdout.write(
            pretty({"accepted": accepted, "guard": guard, "verification": result.report})
        )
        return 0 if accepted else 1
    return 0


if __name__ == "__main__":
    try:
        sys.exit(run())
    except (Error, OSError, ValueError, RuntimeError) as exc:
        print(f"Provably integration failed ({exc})", file=sys.stderr)
        sys.exit(2)
