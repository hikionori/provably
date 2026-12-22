"""Retain JSON check invocations, including reports the original scripts discard."""

from hashlib import sha256
import json
import os
from pathlib import Path
import subprocess
import sys


def sources(args):
    if args[2].endswith(".rs"):
        paths = [Path(args[2])]
    else:
        # The two JSON Cargo studies use a single library or one-level workspace.
        paths = [Path("Cargo.toml"), Path("Cargo.lock")]
        for pattern in ("src/*.rs", "*/Cargo.toml", "*/src/*.rs"):
            paths.extend(Path.cwd().glob(pattern))
    return {str(p.resolve().relative_to(Path.cwd())): sha256(p.read_bytes()).hexdigest() for p in paths}


def main():
    cli, *args = sys.argv[1:]
    destination = os.environ.pop("SUPPLEMENTARY_RECEIPTS", None)
    if not destination or args[:2] != ["provably", "check"]:
        os.execv(cli, [cli, *args])
    folder = Path(destination)
    # The frozen drivers run checks serially. Exclusive opens catch a collision.
    prefix = folder / f"{len(list(folder.glob('*.json'))):03d}"
    before = sources(args)
    run = subprocess.run([cli, *args], capture_output=True)
    record = dict(cli=cli, args=args, cwd=str(Path.cwd()), exit_code=run.returncode,
                  before=before, after=sources(args))
    for suffix, data in (("stdout", run.stdout), ("stderr", run.stderr)):
        with prefix.with_suffix("." + suffix).open("xb") as stream:
            stream.write(data)
        record[suffix + "_sha256"] = sha256(data).hexdigest()
    with prefix.with_suffix(".json").open("x") as stream:
        stream.write(json.dumps(record, sort_keys=True) + "\n")
    sys.stderr.buffer.write(run.stderr)
    sys.stdout.buffer.write(run.stdout)
    return run.returncode


if __name__ == "__main__":
    sys.exit(main())
