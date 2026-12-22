"""Build a local VSIX from a clean staging directory. No publish or login step."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import zipfile

TOOLS = Path(__file__).resolve().parent
CLIENT = TOOLS.parent
TARGET = CLIENT.parent / "target"
VSCE = TOOLS / "node_modules/.bin/vsce"
ESBUILD = TOOLS / "node_modules/.bin/esbuild"


def notices(directory: Path):
    # Retain the license and notice files of every bundled runtime dependency.
    packages = json.loads((directory / "package-lock.json").read_text())["packages"]
    with (directory / "THIRD_PARTY_NOTICES.txt").open("w", encoding="utf-8") as out:
        for name, metadata in sorted(packages.items()):
            if not name or metadata.get("dev"):
                continue
            module = directory / name
            licenses = sorted(
                file
                for file in module.iterdir()
                if file.name.lower().startswith(("license", "notice"))
            )
            if not licenses:
                raise SystemExit(f"Review the license for {name} before bundling")
            print(f"{name} {metadata['version']}\n", file=out)
            for license_file in licenses:
                print(license_file.read_text(encoding="utf-8"), file=out)


def build(directory: Path, archive: Path):
    directory.mkdir()
    for filename in ["package.json", "package-lock.json", "README.md"]:
        shutil.copyfile(CLIENT / filename, directory / filename)
    shutil.copyfile(CLIENT / "extension.js", directory / "entry.js")
    shutil.copyfile(CLIENT.parent / "LICENSE", directory / "LICENSE")
    shutil.copyfile(TOOLS / ".vscodeignore", directory / ".vscodeignore")
    (directory / "bridge").mkdir()
    for file in (CLIENT / "bridge").glob("*.py"):
        shutil.copyfile(file, directory / "bridge" / file.name)

    # Never package a checkout's mutable node_modules or local Python caches.
    subprocess.run(
        ["npm", "ci", "--omit=dev", "--ignore-scripts", "--no-audit", "--no-fund"],
        cwd=directory,
        check=True,
    )
    notices(directory)
    subprocess.run(
        [
            ESBUILD,
            "entry.js",
            "--bundle",
            "--minify",
            "--keep-names",
            "--platform=node",
            "--target=node18",
            "--external:vscode",
            "--legal-comments=inline",
            "--outfile=extension.js",
        ],
        cwd=directory,
        check=True,
    )
    subprocess.run(
        [VSCE, "package", "--no-dependencies", "--target", "linux-x64", "--out", archive],
        cwd=directory,
        check=True,
    )
    with zipfile.ZipFile(archive) as package:
        names = set(package.namelist())
        required = {
            "extension.vsixmanifest",
            "extension/extension.js",
            "extension/package.json",
            "extension/bridge/__main__.py",
            "extension/bridge/lsp.py",
            "extension/THIRD_PARTY_NOTICES.txt",
            "extension/LICENSE.txt",
        }
        if required - names or package.testzip():
            raise SystemExit(f"Invalid extension archive. Missing entries {required - names}")
        excluded = (
            "extension/tests/",
            "extension/packaging/",
            "extension/node_modules/",
            "extension/entry.js",
        )
        if any(name.startswith(excluded) or name.endswith(".pyc") for name in names):
            raise SystemExit("Unexpected build-only files in extension")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="compare two independent builds")
    args = parser.parse_args()
    if not VSCE.is_file() or not ESBUILD.is_file():
        parser.error(
            "install build tools with npm ci --prefix integrations/packaging --ignore-scripts"
        )
    manifest = json.loads((CLIENT / "package.json").read_text(encoding="utf-8"))
    name = f"{manifest['name']}-{manifest['version']}-linux-x64.vsix"
    os.environ.update(TZ="UTC", LC_ALL="C.UTF-8")
    os.environ.setdefault("SOURCE_DATE_EPOCH", "1704067200")
    os.umask(0o022)
    TARGET.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=TARGET) as temp:
        work = Path(temp)
        archive = work / name
        build(work / "client", archive)
        if args.check:
            other = work / "second.vsix"
            build(work / "other", other)
            if archive.read_bytes() != other.read_bytes():
                raise SystemExit("VSIX builds differ")
        print(hashlib.sha256(archive.read_bytes()).hexdigest(), TARGET / name)
        archive.replace(TARGET / name)


if __name__ == "__main__":
    main()
