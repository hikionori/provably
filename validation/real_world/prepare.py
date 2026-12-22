"""Build isolated offline test crates from immutable, reviewed Cargo archives."""

import hashlib
import io
import json
import re
import shutil
import tarfile
import tomllib
from pathlib import Path

from cohort import CONTRACTS, PROJECTS, REWRITES, rewrite

HERE = Path(__file__).resolve().parent
FUNCTION = re.compile(r"^( *)(?:pub(?:\(crate\))? )?(?:const |unsafe )?fn (\w+)")
WRAPPERS = {
    "regex-syntax": "#![no_std]\nextern crate alloc;\npub mod utf8;\n",
    "serde_json": (
        "mod lexical { pub(crate) mod exponent; }\n"
        "#[cfg(test)] mod upstream;\n#[cfg(test)] mod boundaries;\n"
    ),
}


def archive(name, cache):
    project = PROJECTS[name]
    key = f"{name}-{project.version}.crate"
    for path in sorted(cache.glob(f"*/{key}")) + [cache / key]:
        if path.is_file():
            data = path.read_bytes()
            if hashlib.sha256(data).hexdigest() != project.sha256:
                raise ValueError(f"Archive checksum mismatch for {path}")
            return data
    raise FileNotFoundError(f"Missing {key} in {cache}. See docs/REAL_WORLD_EVALUATION.md")


def unpack(name, cache, directory):
    """Copy only regular files needed for the library and selected tests."""
    project = PROJECTS[name]
    prefix = f"{name}-{project.version}/"
    with tarfile.open(fileobj=io.BytesIO(archive(name, cache)), mode="r:gz") as tar:
        def read(path):
            return tar.extractfile(prefix + path).read()

        package = tomllib.loads(read("Cargo.toml").decode())["package"]
        origin = json.loads(read(".cargo_vcs_info.json"))
        for member in tar:
            path = member.name.removeprefix(prefix)
            if not member.isfile() or path == member.name:
                continue
            if path.startswith("LICENSE") or path == "README.md":
                pass
            elif name in WRAPPERS:
                if path == "tests/lexical/exponent.rs":
                    path = "src/upstream.rs"
                elif path not in {"src/" + f for f in project.regions}:
                    continue
            elif not path.startswith(("src/", "tests/")):
                continue
            dest = directory / path
            if not dest.resolve().is_relative_to(directory):
                raise ValueError(f"Invalid archive path {path}")
            dest.parent.mkdir(parents=True, exist_ok=True)
            dest.write_bytes(tar.extractfile(member).read())

    if name in WRAPPERS:
        (directory / "src/lib.rs").write_text(WRAPPERS[name])
    smoke = HERE / "native" / (name + ".rs")
    if smoke.exists():
        dest = "src/boundaries.rs" if name == "serde_json" else "tests/boundaries.rs"
        (directory / dest).parent.mkdir(exist_ok=True)
        shutil.copyfile(smoke, directory / dest)
    if package["name"] != name or package["version"] != project.version:
        raise ValueError(f"Wrong package for {name}")
    edition = package.get("edition", "2015")
    manifest = (
        f'[package]\nname = "{name}"\nversion = "{project.version}"\n'
        f'edition = "{edition}"\npublish = false\n[workspace]\n'
    )
    # There are no runtime dependencies in these configurations. Include the
    # features used in the selected library source, without optional crates.
    manifest += {
        "anstyle": '[features]\ndefault = ["std"]\nstd = []\n',
        "utf8parse": "[features]\ndefault = []\nnightly = []\n",
        "itoa": "[features]\nno-panic = []\n",
    }.get(name, "")
    notices = sorted(p.name for p in directory.glob("LICENSE*"))
    if not notices:
        raise ValueError(f"Missing license notices for {name}")
    metadata = dict(
        version=project.version,
        archive=f"https://static.crates.io/crates/{name}/{name}-{project.version}.crate",
        archive_sha256=project.sha256, repository=package["repository"],
        edition=edition, license=package["license"], notices=notices, **origin,
    )
    return manifest, metadata


def inventory(name, directory):
    """Line ranges are hand-reviewed for these exact files, not a Rust parser."""
    project = PROJECTS[name]
    sources = {}
    sites = {}
    for file, ranges in project.regions.items():
        source = (directory / "src" / file).read_text()
        sources[file] = source
        lines = source.splitlines()
        for lo, hi in ranges:
            for line in range(lo, hi + 1):
                match = FUNCTION.match(lines[line - 1])
                if match:
                    indent, fn = match.groups()
                    end = lines.index(indent + "}", line) + 1
                    if end > hi:
                        raise ValueError(f"Out-of-range function {file}:{line}")
                    sites[file, line] = (fn, end)
    if len(sites) != project.count or not CONTRACTS[name].keys() <= sites.keys():
        raise ValueError(f"Changed cohort for {name}")
    return sources, sites


def render(name, directory, sources, sites, phase):
    """Rebuild from pristine text every time. Return the line map and effort."""
    line_map = {}
    annotations = changed = added = 0
    for file, original in sources.items():
        source = original
        if phase == "rewrite" and file == REWRITES[name]:
            source = rewrite(name, original)
            before, after = original.splitlines(), source.splitlines()
            changed += sum(x != y for x, y in zip(before, after))
            for line in after[len(before):]:
                if line.startswith("#[provably::"):
                    annotations += 1
                elif line.strip():
                    added += 1
        lines = []
        for number, line in enumerate(source.splitlines(keepends=True), start=1):
            key = file, number
            if key in sites:
                attrs = []
                if phase == "first" and number in PROJECTS[name].first_lines:
                    attrs = CONTRACTS[name][key]
                elif phase == "marker":
                    attrs = ["verify"]
                elif phase in ("contract", "rewrite"):
                    attrs = CONTRACTS[name].get(key, ["verify"])
                indent = FUNCTION.match(line)[1]
                lines.extend(f"{indent}#[provably::{attr}]\n" for attr in attrs)
                annotations += len(attrs)
                line_map[file, len(lines) + 1] = key
            lines.append(line)
        output = "".join(lines)
        if phase != "rewrite":
            restored = re.sub(r"^ *#\[provably::.*\]\n", "", output, flags=re.M)
            if restored != original:
                raise ValueError(f"Unexpected structural edit in {name}/{file}")
        (directory / "src" / file).write_text(output)
    return line_map, dict(attributes=annotations, replaced=changed, added=added)
