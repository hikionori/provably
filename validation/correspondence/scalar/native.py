"""Build and execute the unmodified annotated fixtures using the real marker library."""

import os
import re
import subprocess
import tempfile
import tomllib
from pathlib import Path

from spec import check

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
RELEASE = ROOT / "target/release"
TOOLCHAIN = tomllib.loads((ROOT / "rust-toolchain.toml").read_text())["toolchain"]["channel"]
ENV = dict(os.environ, RUSTUP_TOOLCHAIN=TOOLCHAIN, CARGO_NET_OFFLINE="true",
           PATH=os.pathsep.join([str(RELEASE), os.environ["PATH"]]))


def literal(value, ty):
    if value is None:
        return None
    return str(value).lower() if ty == "bool" else f"{value}{ty}"


def parse(text, ty):
    if ty == "bool":
        return {"true": True, "false": False}[text]
    return int(text)


def instrument(source):
    """A second copy logs branch operands in the fixture syntax, without consulting MIR."""
    instrumented = []
    for n, line in enumerate(source.splitlines(), 1):
        def record(s):
            return f"super::observe({n}, {s})"

        if not line.startswith("#"):
            condition = re.search(r"\bif (.+?) \{", line)
            if condition:
                text = condition[1]
                replacement = " && ".join(map(record, text.split(" && ")))
                line = line[:condition.start(1)] + replacement + line[condition.end(1):]
            elif "match n {" in line:
                line = line.replace("match n", "match " + record("n"))
            elif "assert!(" in line:
                line = re.sub(r"assert!\((.+)\);", lambda m: "assert!(" + record(m[1]) + ");", line)
            elif " && " in line:
                left, right = line.split(" && ")
                line = "    " + record(left.strip()) + " && " + right
            elif "(a ||" in line:
                line = line.replace("(a ||", "(" + record("a") + " ||")
        instrumented.append(line)
    return """
thread_local! {
    static EVENTS: std::cell::RefCell<Vec<String>> = std::cell::RefCell::new(Vec::new());
}
fn observe<T: std::fmt::Display>(line: usize, value: T) -> T {
    EVENTS.with_borrow_mut(|log| log.push(format!("{line}={value}")));
    value
}
mod observed {
""" + "\n".join(instrumented) + "\n}\n"


def harness(case):
    loops = ""
    for name, ty in case.args.items():
        values = "[false, true]" if ty == "bool" else f"{ty}::MIN..={ty}::MAX"
        loops += f"for {name} in {values} {{\n"
    args = ", ".join(case.args)
    fmt = " ".join("{}" for _ in case.args)
    return loops + f"""
        let outcome = std::panic::catch_unwind(|| {case.name}({args})).ok();
        let probed = std::panic::catch_unwind(|| observed::{case.name}({args})).ok();
        assert_eq!(outcome, probed);
        let log = EVENTS.with_borrow_mut(std::mem::take).join(",");
        match outcome {{
            Some(r) => writeln!(out, "{case.name} {fmt} {{}}|{{}}", {args}, r, log),
            None => writeln!(out, "{case.name} {fmt} panic|{{}}", {args}, log),
        }}.unwrap();
    """ + "}" * len(case.args)


def compile_and_run(path, cases):
    main = """
fn main() {
    use std::io::Write;
    let mut out = std::io::BufWriter::new(std::io::stdout().lock());
    std::panic::set_hook(Box::new(|_| {}));
"""
    source = path.read_text()
    program = source + instrument(source) + main + "\n".join(map(harness, cases)) + "\n}\n"
    with tempfile.TemporaryDirectory(prefix="provably-scalar-") as tmp:
        source, binary = Path(tmp) / "driver.rs", Path(tmp) / "native"
        source.write_text(program)
        # Cargo's nightly build layout keeps dependency artifacts under build/*/*/out.
        dirs = [RELEASE / "deps", *sorted(RELEASE.glob("build/provably-macros/*/out"))]
        subprocess.run([
            "rustc", "--edition=2024", "-Coverflow-checks=yes", "-Cpanic=unwind",
            *(f"-Ldependency={d}" for d in dirs if d.is_dir()),
            "--extern", f"provably={RELEASE / 'libprovably.rlib'}", source, "-o", binary,
        ], env=ENV, cwd=tmp, timeout=120, check=True)
        output = subprocess.check_output([binary], env=ENV, cwd=tmp, timeout=120, text=True)
    lines = iter(output.splitlines())
    runs = {}
    for case in cases:
        values = []
        for inputs in case.inputs:
            result, events = next(lines).split("|")
            name, *args, outcome = result.split()
            observed = tuple(parse(v, t) for v, t in zip(args, case.args.values(), strict=True))
            check(name == case.name and observed == inputs, "native enumeration", name, args)
            values.append((None if outcome == "panic" else parse(outcome, case.result), events))
        runs[case.name] = values
    check(next(lines, None) is None, "extra native output")
    return runs
