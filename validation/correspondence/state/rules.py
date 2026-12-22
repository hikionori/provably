"""Finite proof expectations for cases.rs, independent of the generated IR.

A rule names a MIR path, a kind, the ordered facts in scope and a claim.
A return lists the expected scalar and mutable observations. The names refer
to hand-written truth tables in meanings(), not the checker expression grammar.
Paths identify this pinned compiler's blocks. The separate interpreter must
actually follow them when running all inputs.
"""

from dataclasses import dataclass, field

from reference import BOOL, CASES, CHAINS, ENDS, LESSERS, MARKS, ROUTES, U8, domains

LIMIT = "i <= n"
FLAG = "* flag == (old (* flag) || i > 0)"
SET_INV = "i == 0 || flags . is_empty ()"
INDEX = "arithmetic safety: array index out of bounds"


@dataclass
class Plan:
    name: str
    entry: tuple = ()
    fresh: list = field(default_factory=list)
    goals: list = field(default_factory=list)
    returns: list = field(default_factory=list)

    def add(self, labels, domain=BOOL):
        self.fresh.extend((label, domain) for label in labels.split())

    def goal(self, path, kind, facts, claim):
        self.goals.append((tuple(path), kind, self.entry + facts, claim))

    def exit(self, path, facts, observations, *posts):
        self.returns.append((tuple(path), len(self.goals), observations, len(posts)))
        for n, claim in enumerate(posts, 1):
            self.goal(path, f"bb{path[-1]} ensures #{n}", facts, claim)

    def increment(self, path, facts):
        self.goal(path, "arithmetic safety: AddWithOverflow", facts, "safe")
        self.goal(path, f"bb{path[-1]} arithmetic safety: Add overflow", facts + ("safe",), "safe")
        return facts + ("safe", "safe")

    def descent(self, path, facts, limit):
        self.goal(path, "loop measure nonnegative", facts, "nonnegative")
        self.goal(path, f"loop decreases: {limit} - i", facts, "decreases")

    def counter(self, local, temporaries):
        # Temporary values are overwritten before use. The only admissible
        # occurrence of an integer temporary is its own machine range.
        self.add(f"loop._{local}", U8)
        bounds = ["counter_range"]
        for item in temporaries.split():
            label = "loop._" + item[1:]
            self.add(label, BOOL if item[0] == "b" else U8)
            if item[0] == "u":
                bounds.append(label)
        return tuple(bounds)


def plan(name):
    p = Plan(name)
    if name == "permit":
        p.entry = ("requires",)
        p.exit((0, 1, 3, 5), ("locked", "enabled"), ("false",), "locked_post")
        p.goal((0, 1, 2), "bb2 assertion or panic", ("locked", "disabled"), "false")
        p.exit((0, 4, 5), ("unlocked",), ("enabled",), "unlocked_post")
    elif name in CHAINS:
        p.entry = ("requires",)
        p.add("permit.result permit.result")
        check = "call permit requires #1 (enabled || ! locked)"
        p.goal((0,), check, (), "first_pre")
        middle = ("first_pre", "first_post")
        p.goal((0, 1), check, middle, "second_pre")
        p.exit((0, 1, 2), middle + ("second_pre", "second_post"), ("result",), "post")
    elif name == "replace":
        p.exit((0,), (), ("old", "new"), "true", "true")
    elif name == "flip":
        p.exit((0,), (), ("old", "new"), "true")
    elif name == "twice":
        p.add("flip.result flip.post0 flip.result flip.post0")
        p.exit((0, 1, 2), ("first_post", "second_post"), ("result", "new"), "result", "restored")
    elif name in ROUTES:
        for arm in (1, 2):
            p.add("replace.result replace.post0")
            p.exit((0, arm, 3, 4), (f"arm{arm}", f"saved{arm}", f"stored{arm}"),
                   (f"r{arm}", f"a{arm}", f"b{arm}"), f"left{arm}", f"right{arm}", f"out{arm}")
    elif name == "captured":
        p.goal((0,), f"bb0 {INDEX}", (), "true")
        p.goal((0, 1), f"bb1 {INDEX}", ("true",), "true")
        p.exit((0, 1, 2), ("true", "true"), ("other", "left", "right"), "true", "true", "true")
    elif name in MARKS:
        p.entry = ("n_range",)
        p.goal((0, 1), f"loop initiation: {LIMIT}", (), "initial_bound")
        p.goal((0, 1), f"loop initiation: {FLAG}", (), "initial_flag")
        bounds = p.counter(3, "b6 u7 u8 u9.0 b9.1 b11 u12 u14")
        p.add("loop.*_1")
        header = bounds + ("bound", "invariant")
        safe = p.increment((0, 1, 2), header + ("enter",))
        for block, arm in [(4, "continue"), (5, "fallthrough")]:
            path = (0, 1, 2, 3, block, 1)
            facts = safe + (arm,)
            p.goal(path, f"loop preservation: {LIMIT}", facts, "next_bound")
            p.goal(path, f"loop preservation: {FLAG}", facts, f"next_{arm}")
            p.descent(path, facts, "n")
        p.exit((0, 1, 6), header + ("exit",), ("counter", "flag"), "flag_post", "counter_post")
    elif name == "clear":
        p.exit((0, 1), (), (None, "false", "false"), "true")
    elif name in {"flush", "skip"}:
        p.goal((0, 1), f"loop initiation: {SET_INV}", (), "true")
        if name == "flush":
            bounds = p.counter(2, "b4 u5 u8.0 b8.1")
            routes = [((0, 1, 2, 3), ("cleared",), "after_clear")]
            exit_block = 5
        else:
            bounds = p.counter(3, "b5 u6 b8 u11.0 b11.1")
            routes = [((0, 1, 2, 5, 6), ("skip",), "after_skip"),
                      ((0, 1, 2, 3, 4, 6), ("run", "cleared"), "after_clear")]
            exit_block = 8
        p.add("loop.*_1.has_false loop.*_1.has_true clear.post0.has_false clear.post0.has_true")
        header = bounds + ("invariant",)
        for prefix, branch, restored in routes:
            safe = p.increment(prefix, header + ("enter",) + branch)
            path = prefix + (prefix[-1] + 1, 1)
            p.goal(path, f"loop preservation: {SET_INV}", safe, restored)
            p.descent(path, safe, "1")
        p.exit((0, 1, exit_block), header + ("exit",), (None, "has_false", "has_true"), "empty")
    elif name in LESSERS:
        p.entry = ("a_range", "b_range")
        p.exit((0, 1, 2, 4), ("le",), ("a",), "le", "true")
        p.exit((0, 1, 3, 4), ("gt",), ("b",), "ge", "true")
    elif name in {"byte", "signed"}:
        p.entry = ("x_range",)
        p.add(CASES[name].callee + ".result", domains(name)[0])
        p.exit((0, 1), ("result_range", "bound", "choice"), ("result",), "bound", "choice")
    elif name in ENDS:
        p.entry = ("true",)
        p.goal((0,), "arithmetic safety: SubWithOverflow", (), "true")
        p.goal((0,), "bb0 arithmetic safety: Sub overflow", ("true",), "true")
        p.goal((0, 1), f"bb1 {INDEX}", ("true", "true"), "true")
        p.exit((0, 1, 2), ("true",) * 3, ("last",), "post")
    elif name == "one":
        p.add("end::<1>.result")
        p.goal((0,), "call end::<1> requires #1 (N > 0)", (), "true")
        p.exit((0, 1), ("true", "callee_post"), ("result",), "callee_post")
    else:
        raise ValueError(name)
    return p


def measure(i, n):
    # Unsigned specification subtraction truncates at zero.
    before = max(n - i, 0)
    after = max(n - (i + 1), 0)
    return dict(counter_range=i in U8, enter=i < n, exit=i >= n,
                safe=i + 1 in U8, nonnegative=before >= 0, decreases=after < before)


def meanings(name, v):
    """Expected values even when the selected branch would be inactive."""
    if name == "permit":
        a, b = v
        promised = a and not b
        return dict(requires=a or not b, locked=b, enabled=a, disabled=not a, unlocked=not b,
                    locked_post=not promised, unlocked_post=a == promised)
    if name in CHAINS:
        a, b, c, first, result = v
        lock = {"chain": first and c, "bad_call": c, "bad_result": first and not c}[name]
        return dict(requires=not b or a, first_pre=a or not b, first_post=first == (a and not b),
                    second_pre=first or not lock, second_post=result == (first and not lock),
                    result=result, post=result == (a and not b and not c))
    if name in {"replace", "flip"}:
        return dict(old=v[0], new=v[1] if name == "replace" else not v[0])
    if name == "twice":
        old, first, middle, second, new = v
        return dict(first_post=first == old, second_post=second == middle,
                    result=first != second, new=new, restored=new == old)
    if name in ROUTES:
        a, b, first, value = v[:4]
        expected = (a, not value, b) if first else (b, a, not value)
        table = {}
        for arm in (1, 2):
            result, new = v[2 * arm + 2 : 2 * arm + 4]
            left = (arm == 1) != (name == "misroute")
            x, y = (not new, b) if left else (a, not new)
            table.update({f"arm{arm}": first == (arm == 1), f"saved{arm}": result == (a if left else b),
                          f"stored{arm}": new == value, f"r{arm}": result, f"a{arm}": x, f"b{arm}": y,
                          f"left{arm}": x == expected[1], f"right{arm}": y == expected[2],
                          f"out{arm}": result == expected[0]})
        return table
    if name == "captured":
        a, b, right, new = v
        return dict(other=a if right else b, left=a if right else new, right=new if right else b)
    if name in MARKS:
        old, n, i, flag = v
        first_flag = False if name == "bad_start" else old
        next_flag = i + 1 > (2 if name == "bad_step" else 1)
        expected = old or i + 1 > 0
        return dict(**measure(i, n), n_range=n in U8, initial_bound=0 <= n, initial_flag=first_flag == old,
                    bound=i <= n, invariant=flag == (old or i > 0), next_bound=i + 1 <= n,
                    next_continue=expected, next_fallthrough=next_flag == expected,
                    counter=i, flag=flag, flag_post=flag == (old or n > 0), counter_post=i == n,
                    **{"continue": i + 1 == 1, "fallthrough": i + 1 != 1})
    if name == "clear":
        return {}
    if name in {"flush", "skip"}:
        i, left, right, new_left, new_right = v[-5:]
        skip = name == "skip" and v[2]
        empty = not left and not right
        cleared = not new_left and not new_right
        return dict(**measure(i, 1), invariant=i == 0 or empty, skip=skip, run=not skip,
                    cleared=cleared, after_clear=i + 1 == 0 or cleared, after_skip=i + 1 == 0 or empty,
                    has_false=left, has_true=right, empty=empty)
    if name in LESSERS:
        a, b = v
        machine = domains(name)[0]
        return dict(a=a, b=b, a_range=a in machine, b_range=b in machine, le=a <= b, gt=a > b, ge=a >= b)
    if name in {"byte", "signed"}:
        x, result = v
        machine = domains(name)[0]
        bound = 250 if name == "byte" else -5
        return dict(x_range=x in machine, result_range=result in machine, result=result,
                    bound=result <= x and result <= bound, choice=result in (x, bound))
    if name in ENDS:
        return dict(last=v[-1], post=v[-1] == v[0])
    if name == "one":
        return dict(result=v[1], callee_post=v[1] == v[0])
    raise ValueError(name)
