"""Pin cargo provably to one absolute CLI and record exits discarded by legacy scripts."""

import hashlib
import json
import os
import subprocess
import sys
from pathlib import Path


def main():
    cli, folder, *args = sys.argv[1:]
    if args[:2] != ["provably", "check"]:
        os.execv(cli, [cli, *args])
    source = Path(args[2])
    name = args[args.index("--function") + 1] if "--function" in args else source.stem
    backend = args[args.index("--backend") + 1]
    prefix = Path(folder) / f"{name}.{backend}"
    before = hashlib.sha256(source.read_bytes()).hexdigest()
    run = subprocess.run([cli, *args], capture_output=True, timeout=900)
    with Path(f"{prefix}.stderr").open("xb") as stream:
        stream.write(run.stderr)
    receipt = dict(cli=cli, args=args, exit_code=run.returncode, source_sha256=before,
                   after_sha256=hashlib.sha256(source.read_bytes()).hexdigest(),
                   stdout_sha256=hashlib.sha256(run.stdout).hexdigest())
    with Path(f"{prefix}.json").open("x") as stream:
        stream.write(json.dumps(receipt) + "\n")
    sys.stderr.buffer.write(run.stderr)
    sys.stdout.buffer.write(run.stdout)
    return run.returncode


if __name__ == "__main__":
    sys.exit(main())
