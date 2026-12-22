"""Pair every expected proof observation with the emitted raw and normalized IR."""

import json
from collections import defaultdict
from itertools import product

from logic import compile_expr
from reference import (BOOL, CASES, ENDS, I8, LESSERS, MARKS, PANIC, ROUTES, SETS, U8,
                       admitted, domains, meets_contract, require)
from rules import meanings, plan


def support(node):
    if isinstance(node, dict):
        if "Var" in node:
            yield node["Var"]
        else:
            yield from support(next(iter(node.values())))
    elif isinstance(node, list):
        for child in node:
            yield from support(child)


def fringe(domain):
    if domain == BOOL:
        return domain
    return range(domain.start - 1, domain.stop + 1)


def ty(domain):
    if domain == BOOL:
        return "Bool"
    return {"Int": "i8" if domain == I8 else "u8"}


def signature(name, body):
    """Check Rust-level types too. The proof sort Int loses signedness."""
    args = list(map(ty, domains(name)))
    fields = CASES[name].labels
    if name in SETS:
        args[:2] = [{"Ref": [{"BoolMap": ["Unit", "set"]}, True]}]
        fields[:2] = ["flags"]
    elif name == "captured":
        args[:2] = [{"Ref": [{"Array": ["Bool", 2]}, True]}]
        fields[:2] = ["pair"]
    elif name in ENDS:
        args = [{"Array": ["Bool", len(args)]}]
        fields = ["bits"]
    else:
        for i in range(CASES[name].mutable):
            args[i] = {"Ref": [args[i], True]}
    result = "Unit" if name in SETS else "Bool"
    if name in LESSERS or name in {"byte", "signed"}:
        result = args[0]
    elif name in MARKS:
        result = ty(U8)
    require(body["error"] is None and body["name"] == name, name, "body identity")
    require(body["args"] == len(args) and body["arg_names"] == fields, name, "parameter names")
    require(body["locals"][:len(args) + 1] == [result, *args], name, "signature")
    return result


def model_values(name, row):
    model = row["counterexample"]
    if model is None:
        return None
    labels = CASES[name].labels
    require(set(model) == set(labels), name, "model labels", model)
    values = tuple({"true": True, "false": False}[model[label]] if d == BOOL else int(model[label])
                   for label, d in zip(labels, domains(name), strict=True))
    for label, value, domain in zip(labels, values, domains(name), strict=True):
        require(model[label] == str(value).lower() and value in domain, name, "model literal", label)
    return values


def check(row, observed_paths):
    name, trace = row["function"], row["trace"]
    spec, case = plan(name), CASES[name]
    body = trace["body"]
    result = signature(name, body)
    require(trace["version"] == 1 and trace["pointer_width"] == 64, name, "trace schema")
    require(trace["inputs"] == len(case.labels), name, "input count")
    require(row["obligations"] == len(spec.goals), name, "obligation count")
    expected_paths = [g[0] for g in spec.goals]
    require(list(map(tuple, trace["paths"])) == expected_paths, name, "proof paths")
    require(observed_paths <= set(expected_paths), name, "missing concrete path", observed_paths)
    for path in expected_paths:
        require(any(p[:len(path)] == path for p in observed_paths), name, "unseen proof path", path)

    slots = list(zip(case.labels, domains(name), strict=True)) + spec.fresh
    var_types = [bool if domain == BOOL else int for _, domain in slots]
    labels = [[key, "Bool" if domain == BOOL else "Int"] for key, domain in slots]
    # Only the named loop counter is live among the non-reference loop
    # locals. Prove independence of overwritten temporaries syntactically.
    dead = {i for i, (key, _) in enumerate(slots)
            if key.startswith("loop._") and i != len(case.labels)}
    dead_keys = {slots[i][0]: i for i in dead}
    zero = [sort() for sort in var_types]
    expressions = {}

    def observe(symbol, expr, expected=bool):
        key = symbol, json.dumps(expr, sort_keys=True), expected
        if key in expressions:
            return
        evaluate = compile_expr(expr, var_types, expected)
        used = set(support(expr))
        if symbol in dead_keys:
            i = dead_keys[symbol]
            require(used == {i}, name, "temporary range dependency", symbol)
            values = zero.copy()
            for value in fringe(U8):
                values[i] = value
                require(evaluate(values) == (value in U8), name, "temporary range", symbol, value)
        else:
            require(not used & dead, name, "stale loop temporary", symbol)
            expressions[key] = evaluate

    for stage in ("problem", "normalized"):
        p = trace[stage]
        require(p["vars"] == labels, name, stage, "variable layout", p["vars"])
        require(len(p["preconditions"]) == len(spec.entry), name, stage, "entry count")
        for key, expr in zip(spec.entry, p["preconditions"], strict=True):
            observe(key, expr)
        require(len(p["goals"]) == len(spec.goals), name, stage, "goal count")
        for j, (goal, rule) in enumerate(zip(p["goals"], spec.goals, strict=True)):
            path, kind, facts, claim = rule
            actual = goal["kind"]
            if " ensures #" in kind:
                clause = int(kind.rsplit("#", 1)[1]) - 1
                kind += f" ({row['specification']['ensures'][clause]})"
            require(actual == kind, name, stage, j, "kind", actual, kind)
            block = body["blocks"][path[-1]]
            span = block["assigns"][0]["span"] if kind.startswith("arithmetic safety:") else block["span"]
            require(goal["span"] == span, name, stage, j, "source span")
            require(len(goal["facts"]) == len(facts), name, stage, j, "fact count")
            for key, expr in zip(facts, goal["facts"], strict=True):
                observe(key, expr)
            observe(claim, goal["claim"])

    require(len(trace["returns"]) == len(spec.returns), name, "return count")
    for ret, (path, first, observations, count) in zip(trace["returns"], spec.returns, strict=True):
        require(tuple(ret["path"]) == path and ret["first_goal"] == first
                and ret["goal_count"] == count, name, "return coverage", path)
        output, *post = observations
        require([k for k, _ in ret["poststate"]] == case.labels[:case.mutable], name, "poststate labels")
        if result == "Unit":
            require(output is None and ret["result"] is None, name, "unit return")
        else:
            observe(output, ret["result"], bool if result == "Bool" else int)
        for key, (_, expr) in zip(post, ret["poststate"], strict=True):
            observe(key, expr)

    # For a fixed scope, the truth of the path condition controls all of
    # its goals. Every constituent fact is also checked in isolation above.
    groups = defaultdict(list)
    for j, (_, _, facts, claim) in enumerate(spec.goals):
        groups[tuple(k for k in facts if k not in dead_keys)].append((j, claim))
    live = [(i, d) for i, (_, d) in enumerate(slots) if i not in dead]
    values = zero.copy()
    tests = [(key, fn) for (key, _, _), fn in expressions.items()]
    active = [0] * len(spec.goals)
    failures = [0] * len(spec.goals)
    model = model_values(name, row)
    witnessed = set()
    n = 0
    for v in product(*(fringe(d) for _, d in live)):
        n += 1
        for (i, _), value in zip(live, v, strict=True):
            values[i] = value
        expected = meanings(name, v)
        expected.update(true=True, false=False)
        for key, fn in tests:
            actual = fn(values)
            if actual != expected[key]:
                raise AssertionError((name, key, v, "IR", actual, "expected", expected[key]))
        for facts, goals in groups.items():
            if all(map(expected.__getitem__, facts)):
                for index, claim in goals:
                    active[index] += 1
                    if not expected[claim]:
                        failures[index] += 1
                        if v[:len(case.labels)] == model:
                            witnessed.add(index)

    bad = [i for i, count in enumerate(failures) if count]
    inactive = [i for i, count in enumerate(active) if not count]
    # This one syntactic panic edge is excluded by the callee's requires.
    require(inactive == ([1] if name == "permit" else []), name, "vacuous goals", inactive)
    require(bool(bad) == (case.status != "Proven"), name, "reference verdict", bad)
    require([g["index"] for g in row.get("open_goals", [])] == bad, name, "open goals", bad)
    for g in row.get("open_goals", []):
        original = trace["problem"]["goals"][g["index"]]
        require(g["kind"] == original["kind"] and g["span"] == original["span"], name, "open goal identity")
    require(bool(witnessed) == bool(bad) == (model is not None), name, "model does not witness an open goal")
    if bad:
        # All open goals in these fixtures yield a model. The CLI retains the
        # first candidate for abstract failures. Confirmed cases have one goal.
        require(bad[0] in witnessed and row["span"] == row["open_goals"][0]["span"],
                name, "wrong witness goal")

    changed = sum(a != b for a, b in zip(trace["problem"]["goals"], trace["normalized"]["goals"], strict=True))
    return dict(goals=len(spec.goals), returns=len(spec.returns), paths=len(set(expected_paths)),
                valuations=n, open=bad, rewritten=changed)


def concrete_returns(name, trace):
    """Bind fresh call values and final loop-header cells to an actual run."""
    problem = trace["problem"]
    types = [bool if t == "Bool" else int for _, t in problem["vars"]]
    blank = [t() for t in types]
    branches = {}
    for ret in trace["returns"]:
        outputs = [ret["result"], *(expr for _, expr in ret["poststate"])]
        functions = [compile_expr(expr, types) if expr is not None else lambda _: None for expr in outputs]
        facts = problem["goals"][ret["first_goal"]]["facts"]
        branches[tuple(ret["path"])] = functions, [compile_expr(f, types, bool) for f in facts]

    def compare(x, out, events, paths):
        if out == PANIC:
            return
        (exit_path,) = paths.intersection(branches)
        functions, conditions = branches[exit_path]
        values = blank.copy()
        values[:len(x)] = x
        if name in MARKS:
            values[len(x)] = x[1]
            values[-1] = out[1]
        elif name in {"flush", "skip"}:
            values[len(x)] = 1
            values[-4:-2] = out[1:]
            if events:
                values[-2:] = events[0][3][1:]
        elif events:
            # The two syntactic route arms have distinct fresh result pairs.
            offset = len(x) + (2 if name in ROUTES and not x[2] else 0)
            observed = [v for _, _, _, call in events for v in call]
            values[offset:offset + len(observed)] = observed
        require(len(values) == len(types), name, "fresh variable bindings")
        actual = tuple(fn(values) for fn in functions)
        require(actual == out, name, x, "return IR disagrees with concrete run", actual, out)
        # A broken loop invariant can make the actual final state unavailable
        # at the arbitrary cut. The open initiation or preservation obligation
        # is checked separately, including executions that later recover.
        loop = name in MARKS or name in {"flush", "skip"}
        reachable = admitted(name, x) and (not loop or meets_contract(name, x, out))
        require(all(f(values) for f in conditions) == reachable, name, x, "exit facts")

    return compare
