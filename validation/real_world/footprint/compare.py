#!/usr/bin/env python3
"""Compare optimized library objects from the fixed offline source cohort."""

import argparse
import csv
import hashlib
import os
import re
import struct
import subprocess
import sys
import tempfile
import tomllib
from pathlib import Path

sys.dont_write_bytecode = True
STUDY = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(STUDY))
from cohort import CONTRACTS, PROJECTS  # noqa: E402
from prepare import inventory, render, unpack  # noqa: E402
from run import CARGO_HOME, HOST, NIGHTLY, ROOT, require  # noqa: E402

RUSTC_COMMIT = "d453bdd8f092d099bc336f0bda4163f809ad18e0"


def build(directory, command):
    """Keep ordered, named, nonempty executable sections and possible location records."""
    subprocess.run(command, cwd=directory, check=True)
    path = directory / "lib.o"
    raw = path.read_bytes()
    table = subprocess.check_output(["readelf", "-SW", path], text=True)
    code, locations = [], []
    for row in table.splitlines():
        match = re.match(r"^\s*\[\s*[1-9]\d*\]\s+(.+)", row)
        if not match:
            continue
        name, kind, _, offset, size, _, flags, *_ = match[1].split()
        start, length = int(offset, 16), int(size, 16)
        if "X" in flags and length:
            require(kind == "PROGBITS" and start + length <= len(raw), row)
            code.append((name, raw[start:start + length]))
        elif name.startswith(".data.rel.ro.") and length == 24:
            locations.append(start)
    require(".text " in table, f"Unexpected section table in {path}")
    return raw, code, locations


def contract_symbols(name, path):
    # Only the 33 proposed functional contracts have this symbol census.
    with (STUDY / "results/cases.tsv").open() as stream:
        targets = {row["function"] for row in csv.DictReader(stream, delimiter="\t")
                   if row["project"] == name and int(row["contract_attrs"])}
    require(len(targets) == len(CONTRACTS[name]), f"{name} contract inventory drift")
    prefix = name.replace("-", "_") + "::"
    listing = subprocess.check_output(["nm", "-CS", "--defined-only", path], text=True)
    # GNU nm spells inherent methods as <crate::Type>::method. Preserve trait names.
    symbols = {
        re.sub(r"^<([\w:]+)>::", r"\1::", symbol.replace(prefix, ""))
        for size, symbol in re.findall(r"^\S+ +(\S+) +[tT] +(.+)$", listing, flags=re.M)
        if prefix in symbol and int(size, 16)
    }
    return targets & symbols


def blank_attributes(directory, sources, count):
    """Preserve line numbers and collect expected (path length, old line, new line)."""
    moves = set()
    for file, original in sources.items():
        path = directory / "src" / file
        lines = path.read_text().splitlines(keepends=True)
        old = 0
        for new, line in enumerate(lines, 1):
            if line.lstrip().startswith("#[provably::"):
                lines[new - 1] = "\n"
                count -= 1
            else:
                old += 1
                moves.add((len("src/" + file), old, new))
        require(old == len(original.splitlines()), file)
        path.write_text("".join(lines))
    require(count == 0, "Wrong control line count")
    return moves


def check_locations(original, marked, offsets, moves):
    # Pinned x86-64 layout of a caller location: &str, u32 line, u32 column.
    # Reconstruct the entire object by changing only expected line fields.
    require(len(original) == len(marked), "Object length changed")
    adjusted = bytearray(original)
    changed = 0
    for start in offsets:
        length, old = struct.unpack_from("<QI", original, start + 8)
        new, = struct.unpack_from("<I", marked, start + 16)
        if old != new:
            require((length, old, new) in moves, f"Unexpected line change {old} -> {new}")
            struct.pack_into("<I", adjusted, start + 16, new)
            changed += 1
    require(adjusted == marked, "Other object bytes changed, inspect the compiler output")
    return changed


def sensitivity(directory, command, code):
    path = directory / "src/lib.rs"
    source = path.read_text()
    require(source.count("value - div * 100") == 1, "Missing itoa control site")
    path.write_text(source.replace("value - div * 100", "value - div * 99"))
    _, mutant, _ = build(directory, command)
    before, = [data for section, data in code if "divmod100" in section]
    after, = [data for section, data in mutant if "divmod100" in section]
    require(len(before) == len(after) and before != after, "Missed same-size itoa mutation")
    return sum(a != b for a, b in zip(before, after, strict=True))


def measure(name, directory, cache, rustc, extern):
    manifest, metadata = unpack(name, cache, directory)
    sources, sites = inventory(name, directory)
    flags = [rustc, "--crate-name", name.replace("-", "_"), "--edition", metadata["edition"],
             "--crate-type=lib", "--emit=obj", "-Copt-level=3", "-Ccodegen-units=1",
             "-Cembed-bitcode=no", "-Zthreads=1", "-Adead-code", "src/lib.rs", "-o", "lib.o"]
    for feature in tomllib.loads(manifest).get("features", {}).get("default", []):
        flags.extend(["--cfg", f'feature="{feature}"'])

    for mode in ("optimized", "retained"):
        command = flags + (["-Clink-dead-code=yes"] if mode == "retained" else [])
        render(name, directory, sources, sites, "original")
        original, code, locations = build(directory, command)
        symbols = contract_symbols(name, directory / "lib.o")
        control = "-"
        if mode == "retained":
            require(code and len(symbols) == len(CONTRACTS[name]), f"{name} missed targets")
            if name == "itoa":
                control = sensitivity(directory, command, code)

        # render always restores the pristine bodies, including after the mutation.
        _, effort = render(name, directory, sources, sites, "contract")
        marked, marked_code, _ = build(directory, command + extern)
        require(code == marked_code, f"{name} {mode} executable sections changed")
        moves = blank_attributes(directory, sources, effort["attributes"])
        blank, _, _ = build(directory, command)
        require(marked == blank, f"{name} {mode} line-matched objects differ")
        changes = check_locations(original, marked, locations, moves)
        yield [name, mode, len(sites), effort["attributes"], len(CONTRACTS[name]), len(symbols),
               len(code), sum(len(data) for _, data in code), changes, control,
               hashlib.sha256(original).hexdigest(), hashlib.sha256(marked).hexdigest()]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cache", type=Path, default=CARGO_HOME / "registry/cache")
    parser.add_argument("--release", type=Path, default=ROOT / "target/release",
                        help="Trusted release build containing libprovably.rlib and its dependencies")
    args = parser.parse_args()
    os.environ["LC_ALL"] = "C"
    rustc = subprocess.check_output(["rustup", "which", "--toolchain", NIGHTLY, "rustc"],
                                    text=True).strip()
    version = subprocess.check_output([rustc, "-vV"], text=True)
    require(f"host: {HOST}" in version and f"commit-hash: {RUSTC_COMMIT}" in version, version)
    release = args.release.resolve(strict=True)
    marker = (release / "libprovably.rlib").resolve(strict=True)
    extern = ["--extern", f"provably={marker}"]
    for path in [release / "deps", *sorted(release.glob("build/provably-macros/*/out"))]:
        if path.is_dir():
            extern.extend(["-L", f"dependency={path}"])
    rows = []
    for name in PROJECTS:
        with tempfile.TemporaryDirectory(prefix="provably-object-") as tmp:
            rows.extend(measure(name, Path(tmp).resolve(), args.cache, rustc, extern))
    writer = csv.writer(sys.stdout, delimiter="\t", lineterminator="\n")
    writer.writerow(["project", "mode", "sites", "attributes", "contracts", "contract_symbols",
                     "exec_sections", "exec_bytes", "shifted_lines", "mutant_changed_bytes",
                     "original_sha256", "contract_and_blank_sha256"])
    writer.writerows(rows)


if __name__ == "__main__":
    main()
