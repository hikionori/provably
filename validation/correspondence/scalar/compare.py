"""Match a complete finite execution table to the two serialized IR problems."""

import json
from collections import Counter, defaultdict

from logic import compile_expr
from mir import execute, prefixes, safety_sites, scalar
from native import ROOT, literal, parse
from spec import bounds, check, sort

VERDICTS = {"originals": "Proven", "mutants": "Disproven", "partial": "Unknown"}


def compact(text):
    return "".join(text.split())


def unique_result(case, args):
    """Find the allowed machine result for a replay using only the parsed source contract."""
    env = dict(zip(case.args, args, strict=True))
    clauses = [c for c in case.clauses if c.kind == "ensures"]
    if case.result == "bool":
        candidates = (False, True)
    elif case.result == "u128":
        # This equality has exactly one integer solution. Its result type is too
        # large to enumerate. Refuse a new wide contract until it has its own rule.
        check(case.name == "wide" and [compact(c.text) for c in clauses] == ["result+n==u128::MAX"],
              "unexpected wide contract")
        candidates = (bounds("u128")[1] - env["n"],)
    else:
        lo, hi = bounds(case.result)
        check(hi - lo < 65536, "unhandled result domain", case.result)
        candidates = range(lo, hi + 1)
    allowed = []
    for candidate in candidates:
        env["result"] = candidate
        if all(all(guards) and truth for guards, truth in (clause.evaluate(env) for clause in clauses)):
            allowed.append(candidate)
    check(len(allowed) <= 1, "ambiguous replay specification", case.name, args)
    return literal(allowed[0], case.result) if allowed else None


def model_inputs(case, model):
    check(set(model) == set(case.args), "model labels", model)
    args = tuple(parse(model[n], t) for n, t in case.args.items())
    check(model == {n: str(v).lower() for n, v in zip(case.args, args, strict=True)},
          "model literals", model)
    return args


def check_replay(case, args, value, replay):
    check(replay["arguments"] == [literal(v, t) for v, t in zip(args, case.args.values(), strict=True)],
          "replay arguments")
    check(replay["outcome"] == ("panic" if value is None else "value") and
          replay["value"] == literal(value, case.result), "replay result", args, replay)
    expected = unique_result(case, args)
    check(replay.get("z3_unique_result") == expected and
          ("z3_unique_result" in replay) == (expected is not None), "replay expectation", args, replay)


def metadata(path, case, row):
    trace = row["trace"]
    body, spec = trace["body"], row["specification"]
    check(trace["version"] == 1 and trace["inputs"] == body["args"] == len(case.args),
          "trace version/arity")
    check(case.name == body["name"] == row["function"] and body["error"] is None, "subject")
    check(body["span"]["file"] == str(path.relative_to(ROOT)) and body["span"]["line"] == case.line,
          "source", case.name, body["span"])
    check(body["arg_names"] == list(case.args), "argument order")
    check([scalar(t) for t in body["locals"][:1 + len(case.args)]] ==
          [case.result, *case.args.values()], "machine types")
    check(spec["signed"] is case.signed, "subtraction mode")
    docs = [f"provably:{c.kind}({c.text})" for c in case.clauses]
    check(list(map(compact, docs)) == list(map(compact, body["docs"])), "MIR annotations")
    for kind in ("requires", "assumes", "ensures"):
        clauses = [compact(c.text) for c in case.clauses if c.kind == kind]
        check(clauses == list(map(compact, spec[kind])), "report annotations", kind)
    assumptions = [compact(c.text) for c in case.clauses if c.kind != "ensures"]
    check(assumptions == list(map(compact, row["assumptions"])), "reported entry conditions")


class Inventory:
    """Derive the required sites from MIR and source, before consulting any goal."""

    def __init__(self, case, trace):
        body = trace["body"]
        expected = defaultdict(list)
        returns = {}
        safety = Counter()
        for c in case.clauses:
            if c.kind != "ensures" and c.partial:
                expected[()].append(("definedness: " + c.label, body["span"], c.line))
        for path, block in prefixes(body):
            for label, span in safety_sites(body, path, block):
                expected[path].append((label, span, span["line"]))
                safety[path] += 1
            if block["term"] == "Return":
                returns[path] = len(expected[path])
                for c in case.clauses:
                    if c.kind == "ensures":
                        for prefix in (["definedness: ", ""] if c.partial else [""]):
                            name = f"bb{path[-1]} {prefix}{c.label}"
                            expected[path].append((name, block["span"], c.line))

        goals = trace["problem"]["goals"]
        indices = defaultdict(list)
        for i, path in enumerate(trace["paths"]):
            indices[tuple(path)].append(i)
        check(len(goals) == len(trace["paths"]) and indices.keys() == expected.keys(),
              "path inventory", indices.keys() ^ expected.keys())
        self.lines = [None] * len(goals)
        self.safety = {}
        for path, sites in expected.items():
            ids = indices[path]
            check(len(sites) == len(ids), "site count", path, len(sites), len(ids))
            for i, (kind, span, line) in zip(ids, sites):
                goal = goals[i]
                check(compact(goal["kind"]) == compact(kind) and goal["span"] == span,
                      "site binding", i, kind, span, goal)
                self.lines[i] = line
            self.safety[path] = ids[:safety[path]]

        self.entry = indices.get((), [])
        self.exit = {}
        self.values = {}
        types = [sort(t) for t in case.args.values()]
        for ret in trace["returns"]:
            path = tuple(ret["path"])
            check(path in returns, "extra or repeated return", path)
            check(ret["poststate"] == [], "unexpected scalar poststate", path)
            ids = indices[path][returns.pop(path):]
            first = ret["first_goal"]
            check(ids == list(range(first, first + ret["goal_count"])), "exit range", path)
            self.exit[path] = ids
            self.values[path] = compile_expr(ret["result"], types, sort(case.result))
        check(not returns, "missing exit", returns)


class Formulas:
    """Intern repeated predicates. Evaluate even facts and claims on dead paths."""

    def __init__(self, case, trace):
        raw, normalized = trace["problem"], trace["normalized"]
        types = [sort(t) for t in case.args.values()]
        variables = [[name, "Bool" if ty == "bool" else "Int"] for name, ty in case.args.items()]
        check(raw["vars"] == normalized["vars"] == variables, "variable binding")
        self.raw, self.norm = [], []
        self.changed = self.occurrences = 0
        index = {}

        def bind(a, b):
            self.occurrences += 1
            self.changed += int(a != b)
            key = json.dumps((a, b), sort_keys=True)
            if key not in index:
                index[key] = len(index)
                self.raw.append(compile_expr(a, types, bool))
                self.norm.append(compile_expr(b, types, bool))
            return index[key]

        self.pre = [bind(a, b) for a, b in zip(raw["preconditions"], normalized["preconditions"], strict=True)]
        self.goals = []
        for a, b in zip(raw["goals"], normalized["goals"], strict=True):
            check((a["kind"], a["span"]) == (b["kind"], b["span"]), "normalized goal identity")
            facts = [bind(x, y) for x, y in zip(a["facts"], b["facts"], strict=True)]
            self.goals.append((facts, bind(a["claim"], b["claim"])))

    def evaluate(self, inputs):
        raw = [f(inputs) for f in self.raw]
        norm = [f(inputs) for f in self.norm]
        check(raw == norm, "normalization", inputs, raw, norm)
        return raw


class Comparison:
    def __init__(self, case, trace):
        self.case = case
        self.body = trace["body"]
        self.sites = Inventory(case, trace)
        self.ir = Formulas(case, trace)
        self.requires = [c for c in case.clauses if c.kind != "ensures"]
        self.ensures = [c for c in case.clauses if c.kind == "ensures"]
        self.hits = Counter()
        self.fails = Counter()
        self.counts = Counter()
        self.violations = {}
        self.returns = Counter()

    def observe(self, inputs, native):
        rust, switches = native
        run = execute(self.body, inputs)
        check(type(run.result) is type(rust) and run.result == rust, "native/MIR", inputs, rust, run)
        check(",".join(run.switches) == switches, "source branches", inputs, switches, run)
        self.counts["switches"] += len(run.switches)
        self.counts["typed"] += 1
        values = self.ir.evaluate(inputs)
        env = dict(zip(self.case.args, inputs, strict=True))
        total = [True for x in inputs if type(x) is int]  # typed integer domains
        partial, guards = [], []
        for clause in self.requires:
            checks, value = clause.evaluate(env)
            (partial if checks else total).append(value)
            guards.extend(checks)
        check([values[i] for i in self.ir.pre] == total + partial, "entry", inputs)
        # Partial clauses cannot justify their own definedness.
        active = dict(zip(self.sites.entry, guards, strict=True)) if all(total) else {}
        if not all(active.values()):
            self.counts["undefined_entry"] += 1
        if all(total) and all(partial) and all(guards):
            self.counts["admitted"] += 1
            self.body_checks(inputs, rust, run, active, env)
        elif rust is None:
            self.counts["excluded_panics"] += 1

        for i, (facts, claim) in enumerate(self.ir.goals):
            reached = all(values[f] for f in facts)
            check(reached == (i in active), "premise coverage", inputs, run.path, i, active)
            if reached:
                self.hits[i] += 1
                check(values[claim] is active[i], "claim", inputs, run.path, i, active[i])
                if not values[claim]:
                    self.fails[i] += 1
        failed = [i for i, ok in active.items() if not ok]
        if failed:
            self.violations[inputs] = (failed, rust)

    def body_checks(self, inputs, rust, run, active, env):
        # A failed operation guard suppresses later proof obligations. Concrete MIR
        # still computes a wrapped result and tests its overflow flag in Assert.
        previous, offset = None, 0
        for path, ok in run.guards:
            offset = offset + 1 if path == previous else 0
            previous = path
            active[self.sites.safety[path][offset]] = ok
            if not ok:
                check(rust is None, "rejected successful execution", inputs, path)
                self.counts["panic"] += 1
                return
        check(rust is not None, "unrepresented panic", inputs)
        check(self.sites.values[run.path](inputs) == rust, "exit value", inputs, run.path, rust)
        self.returns[run.path] += 1
        env["result"] = rust
        post, defined = [], True
        for clause in self.ensures:
            guards, truth = clause.evaluate(env)
            post.extend([*guards, truth])
            defined &= all(guards)
        active.update(zip(self.sites.exit[run.path], post, strict=True))
        if not defined:
            self.counts["undefined_exit"] += 1
        elif not all(post):
            self.counts["wrong_value"] += 1

    def run(self, native):
        for inputs, rust in zip(self.case.inputs, native, strict=True):
            self.observe(inputs, rust)
        check(self.counts["admitted"] > 0, "empty domain")
        check(sum(self.returns.values()) + self.counts["panic"] == self.counts["admitted"],
              "unfinished executions")
        # Off-by-one domain probes are IR-only, never native inputs.
        for i, t in enumerate(self.case.args.values()):
            if t == "bool":
                continue
            lo, hi = bounds(t)
            for x in (lo - 1, hi + 1):
                probe = list(next(self.case.inputs))
                probe[i] = x
                values = self.ir.evaluate(probe)
                range_id = sum(v != "bool" for v in list(self.case.args.values())[:i])
                check(not values[self.ir.pre[range_id]], "range boundary", probe)
                check(not any(all(values[f] for f in facts) for facts, _ in self.ir.goals),
                      "out-of-domain activation", probe)

    def verdict(self, group, row):
        check(not row["cached"] and row["obligations"] == len(self.ir.goals), "fresh verdict")
        expected = VERDICTS[group]
        check(bool(self.fails) == (group != "originals"), "unexpected concrete outcome", group)
        check(row["status"] == expected, "backend outcome", expected, row["status"], row["message"])
        opened = [g["index"] for g in row.get("open_goals", [])]
        check(sorted(opened) == sorted(self.fails), "open goals", opened, self.fails)
        for entry in row.get("open_goals", []):
            goal = row["trace"]["normalized"]["goals"][entry["index"]]
            check(entry["span"] == goal["span"] and entry["kind"] == goal["kind"], "open site")
        if expected == "Proven":
            check(row["counterexample"] is None and row["replay"] is None, "spurious witness")
            return
        args = model_inputs(self.case, row["counterexample"])
        check(args in self.violations, "unconfirmed model", args)
        failures, value = self.violations[args]
        check(opened[0] in failures and row["span"] == row["open_goals"][0]["span"],
              "wrong witness goal", args)
        replay = row["replay"]
        if group == "partial":
            check(replay is None and self.counts["undefined_entry"] + self.counts["undefined_exit"] == 1,
                  "partial contract should not replay")
            return
        check_replay(self.case, args, value, replay)
