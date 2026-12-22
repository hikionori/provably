"""Hand-written finite input domains, concrete effects and intended contracts.

This module neither reads the verifier trace nor interprets the Rust source.
A call observation records the callee, arguments, original lender (if any),
return value and mutable poststate. Arrays and sets use flattened cells.
"""

from dataclasses import dataclass
from itertools import product

BOOL = (False, True)
U8 = range(256)
I8 = range(-128, 128)
PANIC = ("panic",)
SET = "flags.has_false flags.has_true"
CHAINS = {"chain", "bad_call", "bad_result"}
ROUTES = {"route", "misroute"}
MARKS = {"mark", "bad_start", "bad_step"}
SETS = {"clear", "flush", "skip", "direct"}
LESSERS = {"lesser::<u8>", "lesser::<i8>"}
ENDS = {"end::<1>", "end::<2>"}


@dataclass(frozen=True)
class Case:
    fields: str
    status: str = "Proven"
    callee: str = ""
    mutable: int = 0

    @property
    def labels(self):
        return self.fields.split()


def inputs(name):
    return product(*domains(name))


# Exactly the concrete instances expected from checking the annotated files.
CASES = {
    "permit": Case("enabled locked"),
    "chain": Case("a b c", callee="permit"),
    "bad_call": Case("a b c", "Disproven", "permit"),
    "bad_result": Case("a b c", "Disproven", "permit"),
    "replace": Case("slot value", mutable=1),
    "route": Case("a b first value", callee="replace", mutable=2),
    "misroute": Case("a b first value", "Unknown", "replace", 2),
    "captured": Case("pair[0] pair[1] right value", mutable=2),
    "mark": Case("flag n", mutable=1),
    "bad_start": Case("flag n", "Unknown", mutable=1),
    "bad_step": Case("flag n", "Unknown", mutable=1),
    "clear": Case(SET, mutable=2),
    "flush": Case(SET, callee="clear", mutable=2),
    "skip": Case(SET + " skip", "Unknown", "clear", 2),
    "flip": Case("x", mutable=1),
    "twice": Case("x", "Unknown", "flip", 1),
    "byte": Case("x", callee="lesser::<u8>"),
    "signed": Case("x", callee="lesser::<i8>"),
    "lesser::<u8>": Case("a b"),
    "lesser::<i8>": Case("a b"),
    "end::<1>": Case("bits[0]"),
    "end::<2>": Case("bits[0] bits[1]", "Unknown"),
    "one": Case("bit", callee="end::<1>"),
    "two": Case("left right", "Blocked", "end::<2>"),
    "direct": Case(SET, "Unsupported", mutable=2),
}


def domains(name):
    if name in MARKS:
        return BOOL, U8
    domain = U8 if name in {"byte", "lesser::<u8>"} else BOOL
    if name in {"signed", "lesser::<i8>"}:
        domain = I8
    return (domain,) * len(CASES[name].labels)


def require(ok, *details):
    if not ok:
        raise AssertionError(details)


def admitted(name, x):
    if name == "permit" or name in CHAINS:
        return x[0] or not x[1]
    return any(x) if name == "direct" else True


def permit(a, b):
    return PANIC if b and not a else (a and not b,)


def concrete(name, x):
    """Expected execution, including inputs outside contract preconditions."""
    if name == "permit":
        return permit(*x), []
    if name in CHAINS:
        a, b, c = x
        first = permit(a, b)
        calls = [("permit", (a, b), None, first)]
        if first == PANIC:
            return PANIC, calls
        lock = {"chain": first[0] and c, "bad_call": c, "bad_result": first[0] and not c}[name]
        second = permit(first[0], lock)
        return second, calls + [("permit", (first[0], lock), None, second)]
    if name == "replace":
        return x, []
    if name in ROUTES:
        a, b, first, value = x
        target = int(first == (name == "misroute"))
        call = (x[target], value)
        state = [a, b]
        state[target] = not value
        return (x[target], *state), [("replace", call, target, call)]
    if name == "captured":
        a, b, right, value = x
        return ((a, a, value) if right else (b, value, b)), []
    if name in MARKS:
        old, n = x
        final = (old and name != "bad_start") if n == 0 else not (name == "bad_step" and n == 2)
        return (n, final), []
    if name in SETS:
        empty = (None, False, False)
        if name == "skip" and x[2]:
            return (None, *x[:2]), []
        return empty, [("clear", x[:2], 0, empty)] if name in {"flush", "skip"} else []
    if name == "flip":
        return (x[0], not x[0]), []
    if name == "twice":
        a = x[0]
        return (True, a), [("flip", (a,), 0, (a, not a)), ("flip", (not a,), 0, (not a, a))]
    if name in LESSERS:
        return (min(x),), []
    if name in {"byte", "signed"}:
        args = (x[0], 250) if name == "byte" else (-5, x[0])
        result = (min(args),)
        return result, [(CASES[name].callee, args, None, result)]
    if name in ENDS:
        return (x[-1],), []
    if name in {"one", "two"}:
        return (x[-1],), [(CASES[name].callee, x, None, (x[-1],))]
    raise ValueError(name)


def meets_contract(name, x, out):
    """Check the promised observation independently of how it was computed."""
    if out == PANIC:
        return False
    a = x[0]
    if name == "permit" or name in CHAINS:
        return out == (a and not any(x[1:]),)
    if name == "replace":
        return out == (x[0], x[1])
    if name in ROUTES:
        _, b, first, value = x
        return out == ((a, not value, b) if first else (b, a, not value))
    if name == "captured":
        _, b, right, value = x
        return out == ((a, a, value) if right else (b, value, b))
    if name in MARKS:
        return out == (x[1], a or x[1] > 0)
    if name in SETS:
        return any(out[1:]) == (name == "direct")
    if name == "flip":
        return out[0] == a
    if name == "twice":
        return out == (True, a)
    if name in LESSERS or name in {"byte", "signed"}:
        b = x[1] if name in LESSERS else (250 if name == "byte" else -5)
        return out[0] in (a, b) and out[0] <= a and out[0] <= b
    if name in ENDS or name in {"one", "two"}:
        return out == (a,)
    raise ValueError(name)
