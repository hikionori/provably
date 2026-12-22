"""Compare compiled Rust, handwritten mathematics and both public JSON traces."""

import itertools
import json
import operator
import os
import subprocess
import sys
import tempfile
from collections import Counter, namedtuple
from pathlib import Path


# Each dimension specifies a machine type and an inclusive interval.
I8, U8, BOOL = ("i8", -3, 3), ("u8", 0, 5), ("bool", False, True)
M, H = -(2**127), 2**127 - 1
Case = namedtuple("Case", "source harness dims ret expected admitted inputs")
cases = {}


def add(name, dims, ret, post, body, expected, requires="", admitted=lambda *a: True):
    names = "xyzw"[:len(dims)]
    args = ", ".join(f"{k}: {t}" for k, (t, _, _) in zip(names, dims))
    bounds = [f"{a} <= {k} && {k} <= {b}" for k, (t, a, b) in zip(names, dims) if t != "bool"]
    if requires:
        bounds.append(requires)
    head = "".join(f"#[requires({c})]\n" for c in bounds) + f"#[ensures({post})]\n"
    code = f"fn {name}({args}) -> {ret} {{ {body} }}\n"
    box = [[False, True] if t == "bool" else range(a, b + 1) for t, a, b in dims]
    loops = ""
    for k, (t, a, b) in zip(names, dims):
        values = "[false,true]" if t == "bool" else f"{a}{t}..={b}{t}"
        loops += f"for {k} in {values} {{"
    call = (f'match std::panic::catch_unwind(|| {name}({",".join(names)})) '
            '{ Ok(v)=>println!("{}", v), Err(_)=>println!("panic") }')
    harness = code + loops + call + "}" * len(dims)
    assert name not in cases
    cases[name] = Case(head + code, harness, dims, ret, expected, admitted, list(itertools.product(*box)))


def q(x, y):
    if not y:
        return 0
    n = abs(x) // abs(y)
    return -n if (x < 0) != (y < 0) else n


# Exercise both multiplication orders and near misses with the wrong factor or dividend.
nz = ("y != 0", lambda x, y: y != 0)
for name, factor, rhs in [
    ("rem_left", "(x/y)*y", lambda x, y: x - q(x, y) * y),
    ("rem_right", "y*(x/y)", lambda x, y: x - q(x, y) * y),
    ("rem_factor", "(x/y)*x", lambda x, y: x - q(x, y) * x),
    ("rem_dividend", "(y/y)*y", lambda x, y: x - y),
]:
    add(name, [I8, I8], "i8", f"result == x - {factor}", "x % y", rhs, *nz)
add("opp", [U8, U8], "i8", "result == (x-y)/(y-x)", "-1", lambda x, y: -1, "x != y", lambda x, y: x != y)
add("opp_sign", [I8, I8], "i8", "result == x/(-x)", "-1", lambda x, y: -1, "x != 0", lambda x, y: x != 0)
add("opp_nat", [U8, U8], "bool", "result == ((x-y)/(y-x)==0)", "true",
    lambda x, y: True, "x < y", lambda x, y: x < y)
add("opp_nat_wrong", [U8, U8], "bool", "result == ((x-y)/(y-x)==0)", "false",
    lambda x, y: True, "x < y", lambda x, y: x < y)
add("nat_neg", [I8], "i8", "result == nat_sub(x,0)", "x", lambda x: max(0, x))
add("nat_neg_rhs", [I8, I8], "i8", "result == nat_sub(x,y)", "if x>y {x-y} else {0}",
    lambda x, y: max(0, x - y))
add("math", [U8, U8], "bool", "result == (math_sub(x,y)<0)", "x<y", lambda x, y: x < y)
add("nat", [U8, U8], "bool", "result == (x-y<0)", "x<y", lambda x, y: False)
add("nat_body", [U8, U8], "u8", "result == x-y", "x-y", lambda x, y: max(0, x - y))
add("nat_reconstruct", [I8, I8], "i8", "result == nat_sub(x,(x/y)*y)", "x%y",
    lambda x, y: max(0, x - q(x, y) * y), *nz)

# None denotes an undefined clause. Check each potential cancellation separately.
for name, post, expect in [
    ("folded", "result == 0*(x/y)", lambda x, y: None if not y else 0),
    ("same", "result == (x%y)-(x%y)", lambda x, y: None if not y else 0),
    ("branches", "result == if (x/y)>0 {0} else {0}", lambda x, y: None if not y else 0),
    ("short_if", "result == if y!=0 {0*(x/y)} else {0}", lambda x, y: 0),
    ("short_or", "y==0 || result == 0*(x%y)", lambda x, y: 0),
    ("short_imp", "implies(y!=0, result==0*(x/y))", lambda x, y: 0),
    ("short_bad", "implies(y==0, result==0*(x/y))", lambda x, y: None if not y else 0),
]:
    add(name, [I8, I8], "i8", post, "0", expect)
add("partial", [I8, I8], "i8", "result == x", "x", lambda x, y: None if not y else x, "x/y == x/y")
add("partial_ok", [I8, I8], "i8", "result == x", "x", lambda x, y: x, "y==0 || x/y==x/y")
add("strict_exists", [I8], "bool", "result == exists(0,3,|i| i==0 || x/(i-2)==0)", "true", lambda x: None)
add("ok_exists", [I8], "bool", "result == exists(0,3,|i| i==2 || x/(i-2)==0)", "true", lambda x: True)

# Union of intervals, including one missing point and endpoints at the i128 maximum.
add("gap", [U8], "bool", "result == (exists(0,3,|i| x==i) || (4<=x && x<=5))", "true", lambda x: x != 3)
add("vars", [U8, U8], "bool", "result == (x==1 || y==2)", "1<=x && x<=2", lambda x, y: x == 1 or y == 2)
add("end", [("i128", H - 2, H)], "bool", "result == (x==i128::MAX || x==i128::MAX-1)", "x>=i128::MAX-1",
    lambda x: x >= H - 1)
add("end_gap", [("i128", H - 2, H)], "bool", "result == (x==i128::MAX || x==i128::MAX-2)", "true",
    lambda x: x != H - 1)
add("min_rem", [I8], "i8", "result == i128::MIN % -1", "0", lambda x: 0)
add("min_div", [I8], "u128", "result == i128::MIN / -1", "1u128 << 127", lambda x: -M)
add("machine_rem", [("i8", -128, -120)], "i8", "result == x % -1", "x % -1", lambda x: 0)
add("machine_div", [("i8", -128, -120)], "i8", "result == x / -1", "x / -1", lambda x: -x)

# Vary the first arm so nested comparisons exercise both split and constant-table encodings.
choice = "if (if x==y {z} else {!z}) {if x<0 {1} else {2}} else {if y<=0 {3} else {4}}"
body = "if (x==y)==z {if x<0 {1} else {2}} else if y<=0 {3} else {4}"
for kind, bad in [("nested", range(5)), ("constant", [0, 4])]:
    for i in bad:
        expr = choice.replace(f"{{{i}}}", f"{{-{i}}}")
        rust = body
        if kind == "nested":
            expr = expr.replace("{1}", "{x}").replace("{-1}", "{-x}")
            rust = rust.replace("{1}", "{x}")
        post = f"({expr}) == result" if i % 2 else f"result == ({expr})"

        def expect(x, y, z, i=i, kind=kind):
            branch = (1 if x < 0 else 2) if (x == y) == z else (3 if y <= 0 else 4)
            result = x if kind == "nested" and branch == 1 else branch
            return -result if i == branch else result

        add(f"{kind}{i}", [I8, I8, BOOL], "i8", post, rust, expect)
for name, body in [("selector_ok", "if x==3 && y==3 {2} else {1}"), ("selector_bad", "1")]:
    add(name, [U8, U8], "i8", "result == if x==3 && y==3 {2} else {1}", body,
        lambda x, y: 2 if x == y == 3 else 1, "x<4 && y<4", lambda x, y: x < 4 and y < 4)

# Move each extreme product just inside or outside the signed machine bounds.
for name, (a, b, c, d) in dict(
    neg=(-2, 3, -43, 42), pos=(-8, 8, -16, 15),
    safe_neg=(-2, 3, -42, 42), safe_pos=(-7, 8, -16, 15)
).items():
    add(name, [("i8", a, b), ("i8", c, d)], "i8", "result == x*y", "x*y", lambda x, y: x * y)
for n in [5, 6]:
    add(f"square{n}", [("i8", -5, n), ("i8", -6, 5)], "i8", "result == (x-y)*(x-y)", "let d=x-y; d*d",
        lambda x, y: (x - y) ** 2)
    add(f"cube{n}", [("i8", -5, n)], "i8", "result == x*x*x", "x*x*x", lambda x: x ** 3)
add("mixed", [I8, I8], "i8", "result == (x+y)*(x-y)", "(x+y)*(x-y)", lambda x, y: (x + y) * (x - y))
add("false_poly", [I8, I8], "i8", "result == x*x + y*y", "(x+y)*(x-y)", lambda x, y: x * x + y * y)
add("simp", [I8, I8], "i8", "result == y+1", "x", lambda x, y: y + 1, "x==y", lambda x, y: x == y)

# One test beyond the split budget. Only the final branch can fail.
chain = "".join(f"if x=={k} {{{k}}} else " for k in range(-4, 4))
for name, tail in [("fallback_ok", "x"), ("fallback_bad", "-x")]:
    add(name, [("i8", -4, 4)], "i8", "result == " + chain + "{" + tail + "}", "x",
        lambda x, t=tail: -x if x == 4 and t == "-x" else x)
add("huge", [("i128", M, M), ("i128", -2, 2)], "i128", "result == x*y", "x*y", lambda x, y: x * y)
add("huge_sum", [("i128", H, H), ("i128", 1, 1)], "i128", "result == x+y", "x+y", lambda x, y: x + y)
add("dead_div", [I8, I8], "i8", "result == 0", "0*(x/y)", lambda x, y: 0)


# The trace uses total arithmetic. Guard violations are checked separately.
OPS = {
    "Le": operator.le, "Lt": operator.lt, "Eq": operator.eq,
    "And": operator.and_, "Or": operator.or_,
    "Add": operator.add, "Sub": operator.sub, "Mul": operator.mul, "Div": q,
    "NatSub": lambda a, b: max(0, a - b),
    "Rem": lambda a, b: a - q(a, b) * b,
}


def value(expr, args):
    [(kind, item)] = expr.items()
    if kind in ("Bool", "Int"):
        return item
    if kind == "Var":
        return args[item]
    if kind == "Not":
        return not value(item, args)
    if kind == "Ite":
        return value(item[1] if value(item[0], args) else item[2], args)
    assert kind == "Binary"
    op, left, right = item
    return OPS[op](value(left, args), value(right, args))


def evaluate(problem, args):
    def values(terms):
        return tuple(value(e, args) for e in terms)

    goals = [(values(g["facts"]), value(g["claim"], args)) for g in problem["goals"]]
    return values(problem["preconditions"]), goals


def typed(x, ty):
    return str(x).lower() if ty == "bool" else f"{x}{ty}"


def inspect(row, native, stats):
    name = row["function"]
    case = cases[name]
    tr = row["trace"]
    raw, norm = tr["problem"], tr["normalized"]
    assert raw["vars"] == norm["vars"] and len(case.dims) == tr["inputs"] == len(raw["vars"])
    goals = raw["goals"]
    assert len(goals) == len(norm["goals"]) == row["obligations"] == len(tr["paths"])
    stats["goals"] += len(goals)
    for i, goal in enumerate(goals):
        assert all(goal[k] == norm["goals"][i][k] for k in ("kind", "span"))
    for ret in tr["returns"]:
        i, n = ret["first_goal"], ret["goal_count"]
        assert n > 0 and tr["paths"][i:i+n] == [ret["path"]] * n

    failures = {}
    indices = set()
    for args in case.inputs:
        entry, tests = evaluate(raw, args)
        assert (entry, tests) == evaluate(norm, args), (name, args, "normalization")
        stats["assignments"] += 1
        stats["proposition pairs"] += len(entry) + sum(1 + len(facts) for facts, _ in tests)
        assert all(entry) == case.admitted(*args), (name, args, "entry")
        if not all(entry):
            continue
        stats["totalized entry"] += 1
        out, want = native[args], case.expected(*args)
        failed = {i for i, (facts, claim) in enumerate(tests) if all(facts) and not claim}
        indices.update(failed)
        assert bool(failed) == (want is None or out != want), (name, args, failed, out, want)
        results = [value(r["result"], args) for r in tr["returns"] if all(tests[r["first_goal"]][0])]
        assert results == ([] if out == "panic" else [out]), (name, args, results, out)
        if failed:
            failures[args] = out, want
            if want is None:
                assert any("definedness:" in goals[i]["kind"] for i in failed)
                stats["undefined"] += 1
            elif out == "panic":
                assert any("arithmetic safety" in goals[i]["kind"] for i in failed)
                stats["panics"] += 1
            else:
                stats["wrong returns"] += 1

    status = "Proven"
    if failures:
        status = "Unknown" if all(w is None for _, w in failures.values()) else "Disproven"
    elif name == "fallback_ok" and row["backend"] == "antt" and row["status"] == "Unknown":
        # The eighth guard exceeds the comparison split budget. Incompleteness is allowed here.
        status, indices = "Unknown", {0}
    assert status == row["status"] and not row["cached"], (name, status, row["status"], row["message"])
    stats[status] += 1
    opened = row.get("open_goals", [])
    assert {g["index"] for g in opened} == indices, (name, opened, indices)
    for g in opened:
        assert all(goals[g["index"]][k] == g[k] for k in ("kind", "span"))
    replay, model = row["replay"], row["counterexample"]
    assert (replay is not None) == (status == "Disproven")
    assert (model is not None) == bool(failures)
    if failures:
        args = tuple(json.loads(model[k]) for k, _ in raw["vars"])
        out, want = failures[args]
        if replay:
            assert replay["arguments"] == [typed(x, d[0]) for x, d in zip(args, case.dims)]
            assert replay["outcome"] == ("panic" if out == "panic" else "value")
            assert replay["value"] == (None if out == "panic" else typed(out, case.ret))
            if "z3_unique_result" in replay:
                assert replay["z3_unique_result"] == typed(want, case.ret)
                stats["unique outputs"] += 1


def run(binary, root):
    def invoke(*args, code=0):
        p = subprocess.run(args, cwd=root, capture_output=True, text=True, timeout=180)
        assert p.returncode == code, (args, p.returncode, p.stderr[-1000:], p.stdout[-1000:])
        return p.stdout

    def check(file, *opts, code=0):
        result = invoke(binary, "check", file, "--format", "json", "--trace", "--no-cache",
                        "-j", "1", *opts, code=code)
        return json.loads(result)["results"]

    source = root / "cases.rs"
    rust = "".join(c.source for c in cases.values())
    source.write_text(rust)
    (root / "oracle.rs").write_text(
        "fn main() { std::panic::set_hook(Box::new(|_| {}));" +
        "".join(c.harness for c in cases.values()) + "}")
    invoke("rustup", "run", "nightly-2026-08-15", "rustc", "--edition=2024", "-Awarnings",
           "-Coverflow-checks=yes", "oracle.rs", "-o", "oracle")
    lines = iter(invoke(root / "oracle").splitlines())
    native = {}
    for name, case in cases.items():
        native[name] = {}
        for args in case.inputs:
            line = next(lines)
            native[name][args] = "panic" if line == "panic" else json.loads(line)
    assert next(lines, None) is None

    (root / "invalid.rs").write_text("""
#[requires(if x==y {false} else {x==y})]
#[ensures(result == 0)]
fn blocked(x:i8,y:i8) -> i8 {1}
#[ensures(result == if false {x + true} else {x})]
fn malformed(x:i8) -> i8 {x}
""")
    traces = {}
    for backend in ["antt", "z3"]:
        rows = check("cases.rs", "--backend", backend, code=1)
        assert len(rows) == len(cases) and set(cases) == {r["function"] for r in rows}
        stats = Counter()
        for row in rows:
            assert row["backend"] == backend
            inspect(row, native[row["function"]], stats)
        traces[backend] = {row["function"]: row["trace"] for row in rows}
        invalid = check("invalid.rs", "--backend", backend, code=2)
        assert {r["function"]: r["status"] for r in invalid} == {
            "blocked": "Blocked", "malformed": "Unsupported"}
        print(backend, len(cases), dict(stats), flush=True)
    assert traces["antt"] == traces["z3"]

    for name in ("nested0", "constant0", "mixed"):
        bundle = root / name
        args = ["cases.rs", "--function", name]
        [row] = check(*args, "--export", bundle)
        assert row["evidence_level"] == "L5"
        problem = json.loads((bundle / "problem.json").read_text())
        assert problem == traces["antt"][name]["normalized"]
        index = json.loads((bundle / "proof-dependencies.json").read_text())
        expected = [f"provably.goal{i}" for i in range(len(problem["goals"]))]
        assert [g["name"] for g in index["goals"]] == expected
        generated = (bundle / "Lib.antt").read_text()
        if name == "mixed":
            [lemmas] = [g["strategy"]["checked_lemmas"] for g in index["goals"]
                        if "checked_lemmas" in g["strategy"]]
            assert lemmas in generated and "= omega in" in lemmas and "= grind in" in lemmas
        elif name == "constant0":
            assert " × " not in generated
        else:
            assert generated.count(" × ") == 7 * len(problem["goals"])
        invoke(binary, "recheck", bundle)
        [fresh] = check(*args, "--against", bundle)
        assert fresh["evidence_level"] == "L5"
        body = cases[name].source
        changed = body[:body.index(" { ", body.index("fn "))] + " { 0 }\n"
        source.write_text(rust.replace(body, changed))
        [different] = check(*args, "--against", bundle, code=2)
        assert different["status"] == "Blocked" and "binding mismatch" in different["message"]
        source.write_text(rust)
        print(name, "evidence and source comparisons passed", flush=True)


if __name__ == "__main__":
    if not __debug__:
        raise RuntimeError("Run with assertions enabled")
    os.environ["CARGO_NET_OFFLINE"] = "true"
    with tempfile.TemporaryDirectory() as directory:
        run(Path(sys.argv[1]).resolve(), Path(directory))
