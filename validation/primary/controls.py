"""Original isolated failures, exploratory reductions and scalar/array reproductions."""

import re
import shutil
import subprocess
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from itertools import product

from common import BACKENDS, indexed, module, read, require, sha, table, write_table
from compare import (
    SIGNED,
    UNSIGNED,
    captured,
    comparison,
    metadata,
    signed_tables,
    witness,
)

BYTE = range(-128, 128)
ONE_JOB = ["--no-cache", "--jobs", "1"]


def isolated(ctx):
    src = ctx.audit / "algebra/results"
    old, raw = ctx.out / "isolated-baseline", ctx.out / "isolated"
    shutil.copytree(src, old)
    ctx.script("algebra/recheck.py", old, "--raw", raw, expected=1,
               ending="12 flagged rows rechecked. 12 changed status, code or message.")
    data = (ctx.out / "algebra/compiled.bin").read_bytes()
    flags = {item["report"]["function"]: item["report"] for item in read(src / "issues.json")}
    original = indexed(table(src / "rechecks.tsv"), "function")
    current = indexed(table(old / "rechecks.tsv"), "function")
    require(len(flags) == 12 and flags.keys() == original.keys() == current.keys(), "isolated selection")
    results = []
    for name, prior in flags.items():
        case = name[1:5]
        path = raw / f"{name}.rs"
        require(sha(path) == sha(src / path.name), f"{name}: changed isolated fixture")
        require(current[name]["isolated_verdict"] == current[name]["z3_isolated"] == "Disproven", name)
        for backend in BACKENDS:
            rows = captured(ctx, raw / f"{name}.{backend}.json", path, backend, {name: "Disproven"}, ONE_JOB)
            row = rows[name]
            require(metadata(row) == metadata(prior), f"{name}: changed isolated context")
            confirm = witness(row, (SIGNED, SIGNED), *signed_tables(data, case), "i8", "i8")
            old_status = original[name]["isolated_verdict" if backend == "antt" else "z3_isolated"]
            results.append(comparison("isolated", case, row, old_status, confirm))
    write_table(ctx.out / "isolated.tsv", results)
    return dict(functions=len(flags), confirmed_replays=len(results),
                resolved_antt_errors=sum(r["old"] == "InternalError" for r in results))


def native(ctx, src, name):
    """Run the same overflow-checked compilation profiles against one unchanged source."""
    rustc = module(ctx.audit / "compile_tables.py").rustc_args(ctx.subject)
    exe = ctx.tmp / name
    outputs = []
    for flags in (["-Zmir-opt-level=0"], ["-Copt-level=3"]):
        subprocess.run([*rustc, *flags, src.name, "-o", exe], cwd=src.parent, check=True, timeout=900)
        outputs.append(subprocess.check_output([exe], cwd=src.parent, timeout=900))
    require(outputs[0] == outputs[1], f"{src}: inconsistent compiled outputs")
    return outputs[0]


def compact(text):
    return "".join(text.split())


def clauses(row, source):
    """Compare the printed clauses and signatures to the small frozen functions."""
    name = row["function"]
    head = source.split(f"pub fn {name}(")
    require(len(head) == 2, f"missing or duplicate {name}")
    spec = row["specification"]
    attributes = head[0].split("\n\n")[-1]
    for key in ("requires", "ensures"):
        markers = re.findall(r"#\[(?:provably::)?" + key + r"\((.*?)\)\]", attributes, re.S)
        require(list(map(compact, markers)) == list(map(compact, spec[key])),
                f"{name}: changed {key}")
    sorts = {"": "Unit", "bool": "Bool", "&mutu8": 'Ref(Int("u8"), true)',
             "&mut[u8;2]": 'Ref(Array(Int("u8"), 2), true)'}
    sorts.update({t: f'Int("{t}")' for t in ("i8", "u8", "u16", "i16", "usize")})
    params, result = compact(head[1].split("{", 1)[0]).split(")")
    args = []
    for param in params.split(","):
        var, ty = param.split(":")
        args.append(f"{var}: {sorts[ty]}")
    signature = f'fn {name}({", ".join(args)}) -> {sorts[result.removeprefix("->")]} [pointer width 64]'
    require(spec["signature"] == signature and spec["signed"] == (":i8" in params),
            f"{name}: changed signature")


def trial_oracle(source):
    """Parse only the conditional, literal offset and domains in the frozen 48 rows."""
    src = compact(source)
    domains = (BYTE, BYTE) if "y:i8" in src else (BYTE,)
    pre = re.findall(r"#\[provably::requires\((.*?)\)\]", src)
    if pre:
        req, = pre
        domains = {"-4<=x&&x<=4&&-4<=y&&y<=4": (SIGNED, SIGNED),
                   "y<127": (BYTE, range(-128, 127)), "x<127": (range(-128, 127),)}[req]
    post, = re.findall(r"#\[provably::ensures\(result==(.*?)\)\]", src)
    # Two syntactic spellings, x > 1 and x > (1 % 3), have the same boundary.
    match = re.fullmatch(r"\(?ifx([<>])(?:1|\(1%3\))\{([xy012])\}else\{([012])\}\)?([+-][014])?", post)
    require(match, f"unrecognized reduction {post}")
    rel, yes, no, offset = match.groups()

    def values():
        for args in product(*domains):
            x = args[0]
            take = x > 1 if rel == ">" else x < 1
            term = yes if take else no
            value = args["xy".index(term)] if term in "xy" else int(term)
            yield value + int(offset or 0)

    return domains, list(values())


def reduction_tables(ctx, folder, cases):
    """Compile the literal source of every trial once per profile, in separate modules."""
    declarations, calls = [], []
    for n, case in enumerate(cases):
        source = case["source"]
        src = folder / case["file"]
        src.write_text(source)
        domains, expected = trial_oracle(source)
        require(len(expected) == int(case["inputs"]), f"{src}: wrong input count")
        case.update(domains=domains, expected=expected)
        declarations.append(f'#[path = "{src.name}"] mod trial{n};')
        names = "xy"[:len(domains)]
        call = f'trial{n}::{case["name"]}({", ".join(names)})'
        rust = f'out.extend_from_slice(&i16::from({call}).to_le_bytes());'
        for arg, domain in reversed(list(zip(names, domains, strict=True))):
            rust = f"for {arg} in {domain.start}i8..={domain.stop - 1}i8 {{ {rust} }}"
        calls.append(rust)
    driver = folder / "compare.rs"
    driver.write_text("#![allow(unused_variables, unused_parens)]\n" + "\n".join(declarations) +
                      "\nfn main() { use std::io::Write; let mut out = Vec::<u8>::new();\n" +
                      "\n".join(calls) + "\nstd::io::stdout().write_all(&out).unwrap(); }\n")
    compiled = native(ctx, driver, "reductions")
    (folder / "compiled.bin").write_bytes(compiled)
    values = memoryview(compiled).cast("h")  # The pinned Linux x86-64 target is little-endian.
    start = 0
    for case in cases:
        expected = case["expected"]
        actual = case["actual"] = values[start:start + len(expected)]
        start += len(expected)
        first, count = "-", 0
        for args, required, observed in zip(product(*case["domains"]), expected, actual, strict=True):
            if observed != required:
                if not count:
                    first = f"{args[0]},{args[1] if len(args) == 2 else '-'},{required},{observed}"
                count += 1
        require((first, count) == (case["first_x,y,required,returned"], int(case["violations"])),
                f"{case['trial']}: native outcome changed")
    require(start == len(values), "extra reduction outputs")


def reductions(ctx):
    root = ctx.audit / "algebra/example"
    folder = ctx.out / "reductions"
    folder.mkdir()
    cases = table(root / "reduction_trials.tsv")
    require(len(indexed(cases, "trial")) == 48 and sum(int(c["inputs"]) for c in cases) == 791742,
            "incomplete reduction inventory")
    for c in cases:
        name = c["trial"].split("-")[1]
        c.update(name=name, file=f"{name}.rs", source=c["source"] + "\n", group="trials")
    examples = read(root / "results.json")
    for name in ("plain", "plus_zero", "correct"):
        ok = name == "correct"
        src = root / f"{name}.rs"
        cases.append(dict(trial=name, name="sample", file=src.name, source=src.read_text(),
                          group="examples", inputs=65536, violations=0 if ok else 255,
                          **{"first_x,y,required,returned": "-" if ok else "1,-128,2,-128"},
                          **{b: examples[name][b]["status"] for b in BACKENDS}))
    reduction_tables(ctx, folder, cases)
    for name in examples:
        require(sha(folder / f"{name}.rs") == sha(root / f"{name}.rs"), "changed example")
    message = native(ctx, root / "check.rs", "example")
    require(b"65536 input pairs per function, 255 violations" in message, "example harness failed")

    def check(case, backend):
        src, name = folder / case["file"], case["name"]
        raw = folder / f"{src.stem}.{backend}.json"
        cmd = ["cargo", "provably", "check", src.name, "--backend", backend, "--format", "json", *ONE_JOB]
        with raw.open("xb") as out:
            run = subprocess.run(cmd, cwd=folder, stdout=out, timeout=920)
        bad = bool(int(case["violations"]))
        require(run.returncode == int(bad) and src.read_text() == case["source"], f"{src}: check failed")
        wanted = {name: "Disproven" if bad else "Proven"}
        row = captured(ctx, raw, src, backend, wanted, ONE_JOB)[name]
        clauses(row, case["source"])
        if case["group"] == "examples":
            require(row["obligations"] == examples[case["trial"]][backend]["obligations"], name)
        checked = ""
        if bad:
            checked = witness(row, case["domains"], case["expected"], case["actual"], "i8",
                              "i16" if "-> i16" in case["source"] else "i8")
        return comparison(case["group"], case["trial"], row, case[backend], checked,
                          inputs=case["inputs"], violations=case["violations"], source_sha256=sha(src))

    with ThreadPoolExecutor(max_workers=ctx.workers) as pool:
        tasks = [pool.submit(check, case, b) for case in cases for b in BACKENDS]
        results = [task.result() for task in tasks]
    write_table(ctx.out / "reductions.tsv", results)
    summary = {}
    for group, total, wrong, errors in (("trials", 48, 46, 10), ("examples", 3, 2, 1)):
        subset = [r for r in results if r["study"] == group]
        require(len(subset) == 2 * total and sum(bool(r["witness"]) for r in subset) == 2 * wrong,
                f"incomplete {group}")
        require(sum(r["old"] == "InternalError" and r["new"] == "Disproven" for r in subset) == errors,
                f"wrong {group} transition")
        summary[group] = dict(functions=total, wrong_bodies=wrong, confirmed_replays=wrong * 2,
                              compiled_comparisons=sum(int(r["inputs"]) for r in subset if r["backend"] == "antt"),
                              resolved_antt_errors=errors)
    return summary


def reproduction_tables(ctx, root, folder):
    """Compile every scalar negative input and every admitted indexed-store state."""
    for src in (root / "scalars.rs", root.parent / "ownership/reduction.rs"):
        shutil.copyfile(src, folder / src.name)
    path = folder / "compare.rs"
    path.write_text("""#![allow(dead_code)]
mod scalars;
mod reduction;
fn main() {
    use std::io::Write;
    let mut out = Vec::new();
    for x in i8::MIN..=i8::MAX { out.push(scalars::roundtrip_bad(x) as u8); }
    for x in 0..=255 { out.push(u8::from(scalars::div_or_bad(x))); }
    for x in 0..=255 {
        for y in 0..=255 {
            for i in 0..2 {
                let mut p = [x, y];
                reduction::store_wrong(&mut p, i);
                out.extend_from_slice(&p);
            }
        }
    }
    std::io::stdout().write_all(&out).unwrap();
}
""")
    data = native(ctx, path, "reproductions")
    (folder / "compiled.bin").write_bytes(data)
    require(len(data) == 512 + 4 * 65536, "incomplete reduction returns")
    violations = 0
    for k, (a, b, i) in enumerate(product(UNSIGNED, UNSIGNED, range(2))):
        start = 512 + 2 * k
        expected = [a, b]
        expected[i] = 7
        violations += list(data[start:start+2]) != expected
    require(violations == 131070, "changed array-store failure count")
    return data


def reproduction_witness(row, data):
    name = row["function"]
    if name == "roundtrip_bad":
        return witness(row, (BYTE,), BYTE, memoryview(data)[:256].cast("b"), "i8", "i8")
    if name == "div_or_bad":
        return witness(row, (UNSIGNED,), [x <= 5 for x in UNSIGNED], data[256:512], "u8", "bool")
    if name != "store_wrong":
        return ""
    model = row["counterexample"]
    require(set(model) == {"p[0]", "p[1]", "i"}, model)
    a, b, i = (int(model[k]) for k in ("p[0]", "p[1]", "i"))
    require(a in UNSIGNED and b in UNSIGNED and i in (0, 1), model)
    start = 512 + 4 * (a * 256 + b) + 2 * i
    actual = list(data[start:start+2])
    required = [a, b]
    required[i] = 7
    require(len(actual) == 2 and actual != required, f"array candidate satisfies contract {model}")
    return f"p={[a,b]} i={i} required={required} returned={actual}"


def reproductions(ctx):
    root, folder = ctx.audit / "reproductions", ctx.out / "reproductions"
    ctx.script("reproductions/run.py", "--subject", ctx.subject, "--out", folder, expected=1,
               ending="Status changed from the historical baseline. Inspect the raw reports.")
    data = reproduction_tables(ctx, root, folder)
    baseline = table(root / "observed.csv")
    current = table(folder / "observed.csv")
    results = []
    for old, new in zip(baseline, current, strict=True):
        name, backend = old["function"], old["backend"]
        require((name, backend) == (new["function"], new["backend"]), "changed reproduction selection")
        array = name == "store_wrong"
        source = folder / ("reduction.rs" if array else "scalars.rs")
        goals = {name: "Disproven" if name.endswith("_bad") else "Proven"}
        if array:
            goals = {"set": "Proven", name: "Unknown"}
        omitted = set(re.findall(r"pub fn (\w+)\(", source.read_text())) - goals.keys()
        rows = captured(ctx, folder / f"{name}.{backend}.json", source, backend, goals,
                        ["--function", name, "--no-cache", "--timeout-ms", "60000"],
                        selection=name, omitted=omitted)
        for entry in rows.values():
            clauses(entry, source.read_text())
        row = rows[name]
        require(row["status"] == new["status"] and row["code"] == new["code"]
                and row["obligations"] == int(old["obligations"]) == int(new["obligations"])
                and int(new["exit"]) == int(goals[name] != "Proven"), f"{name}: reproduction metadata")
        results.append(comparison("reproductions", name, row, old["status"], reproduction_witness(row, data)))
    write_table(ctx.out / "reproductions.tsv", results)
    counts = Counter(r["new"] for r in results)
    require(counts == {"Proven": 6, "Disproven": 4, "Unknown": 2}, "reproduction verdicts")
    return dict(selections=len(results), verdicts=counts, confirmed_replays=4,
                array_inputs=131072, array_violations=131070,
                independently_checked_array_candidates=2, helper_proofs=2)
