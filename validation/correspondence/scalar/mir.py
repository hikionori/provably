"""Concrete machine execution and acyclic path enumeration for this MIR fragment."""

import operator
from dataclasses import dataclass
from functools import cache

from spec import bounds, check


@cache
def width(ty):
    return int(ty[1:])


def cast(x, ty):
    """Keep the target's low bits, then interpret the bytes with its signedness."""
    bits = width(ty)
    raw = (x & ((1 << bits) - 1)).to_bytes(bits // 8, "little")
    return int.from_bytes(raw, "little", signed=ty.startswith("i"))


def scalar(ty):
    return ty.lower() if ty in ("Bool", "Unit") else ty["Int"]


def operand_type(locals_, operand):
    if "Const" in operand:
        return scalar(operand["Const"][1])
    place = operand.get("Copy", operand.get("Move"))
    ty = locals_[place["local"]]
    for p in place["projection"]:
        ty = ty["Tuple"][p["Field"]]
    return scalar(ty)


def read(slots, operand):
    if "Const" in operand:
        text, ty = operand["Const"]
        if ty == "Bool":
            return {"true": True, "false": False}[text]
        if ty == "Unit" and text == "()":
            return ()
        return int(text)
    place = operand.get("Copy", operand.get("Move"))
    value = slots[place["local"]]
    check(value is not None, "uninitialized", place)
    for field in place["projection"]:
        value = value[field["Field"]]
    # All values accessed here are Copy, including the checked-operation pair.
    return value


BINARY = {
    "Eq": operator.eq, "Ne": operator.ne, "Lt": operator.lt, "Le": operator.le,
    "Gt": operator.gt, "Ge": operator.ge, "BitAnd": operator.and_, "BitOr": operator.or_,
    "BitXor": operator.xor, "Add": operator.add, "Sub": operator.sub, "Mul": operator.mul,
}


def rvalue(types, slots, expr):
    """Return (machine value, optional arithmetic guard). A flag is not a panic."""
    if "Use" in expr:
        return read(slots, expr["Use"]), None
    if "Cast" in expr:
        x, ty = expr["Cast"]
        return cast(read(slots, x), scalar(ty)), None
    if "Unary" in expr:
        op, a = expr["Unary"]
        x, ty = read(slots, a), operand_type(types, a)
        if op == "Not":
            return (not x if ty == "bool" else cast(~x, ty)), None
        check(op == "Neg", "unary", op)
        return -x, x != bounds(ty)[0]
    op, a, b = expr["Binary"]
    x, y = read(slots, a), read(slots, b)
    if op in BINARY:
        return BINARY[op](x, y), None
    ty = operand_type(types, a)
    if op.endswith("WithOverflow"):
        value = BINARY[op.removesuffix("WithOverflow")](x, y)
        wrapped = cast(value, ty)
        return (wrapped, value != wrapped), value == wrapped
    if op in ("Shl", "Shr"):
        check(0 <= y < width(ty), "shift without successful assertion", x, y)
        return cast((x << y) if op == "Shl" else (x >> y), ty), True
    if op in ("Div", "Rem"):
        check(y != 0, "unguarded zero divisor")
        signed = ty.startswith("i")
        safe = (x, y) != (bounds(ty)[0], -1)
        check(not signed or safe, "unguarded signed overflow")
        # Python divmod rounds down. Move to the adjacent integer toward zero.
        q, r = divmod(x, y)
        if r and (x < 0) != (y < 0):
            q, r = q + 1, r - y
        return (q if op == "Div" else r), safe if signed else None
    raise ValueError(expr)


@dataclass
class Execution:
    path: tuple
    result: int | bool | None  # None denotes a panic
    guards: list
    switches: list


def execute(body, inputs):
    """Follow one machine run, independently of any proof terms or path labels."""
    types = body["locals"]
    slots = [None] * len(types)
    slots[1 : 1 + len(inputs)] = inputs
    path, bb, guards, switches = (), 0, [], []
    while True:
        check(bb not in path, "cyclic MIR", bb)
        path += (bb,)
        block = body["blocks"][bb]
        for a in block["assigns"]:
            dest = a["dest"]
            check(not dest["projection"], "projected write")
            value, guard = rvalue(types, slots, a["value"])
            slots[dest["local"]] = value
            if guard is not None:
                guards.append((path, guard))
        term = block["term"]
        if term == "Return":
            check(type(slots[0]) in (int, bool), "return place", slots[0])
            return Execution(path, slots[0], guards, switches)
        if "Goto" in term:
            bb = term["Goto"]
        elif "Switch" in term:
            operand, arms, default = term["Switch"]
            value, ty = read(slots, operand), operand_type(types, operand)
            switches.append(f"{block['span']['line']}={str(value).lower()}")
            # Compare the concrete scrutinee's bit pattern to unsigned MIR bits.
            raw = int(value) if ty == "bool" else value % (1 << width(ty))
            bb = dict(arms).get(str(raw), default)
        elif "Assert" in term:
            operand, expected, _, bb = term["Assert"]
            ok = read(slots, operand) is expected
            guards.append((path, ok))
            if not ok:
                return Execution(path, None, guards, switches)
        elif "Call" in term and term["Call"][0] == "::<builtin>::panic":
            guards.append((path, False))
            return Execution(path, None, guards, switches)
        else:
            raise ValueError(f"unexpected terminator on {path}: {term}")


def prefixes(body, bb=0, path=()):
    """Explore all successors, even when the contract excludes their executions."""
    check(bb not in path and 0 <= bb < len(body["blocks"]), "bad successor", path, bb)
    path += (bb,)
    block = body["blocks"][bb]
    yield path, block
    term = block["term"]
    if "Switch" in term:
        _, arms, default = term["Switch"]
        targets = [target for _, target in arms] + [default]
        check(len(set(targets)) == len(targets), "ambiguous path tags", term)
    elif "Assert" in term:
        targets = [term["Assert"][-1]]
    elif "Goto" in term:
        targets = [term["Goto"]]
    elif term == "Return" or ("Call" in term and term["Call"][0] == "::<builtin>::panic"):
        return
    else:
        raise ValueError(f"unsupported control flow {term}")
    for target in targets:
        yield from prefixes(body, target, path)


def safety_sites(body, path, block):
    """Inventory the compiler and operation checks in these pinned MIR shapes."""
    term = block["term"]
    for a in block["assigns"]:
        expr = a["value"]
        kind = None
        if "Unary" in expr and expr["Unary"][0] == "Neg":
            kind = "negation"
        if "Binary" in expr:
            op, left, _ = expr["Binary"]
            if op.endswith("WithOverflow"):
                kind = op
                check("Assert" in term and term["Assert"][2] == op[:3] + " overflow",
                      "missing compiler overflow check", path)
            if op in ("Shl", "Shr"):
                kind = "shift count"
            if op in ("Div", "Rem"):
                # The divisor check is already a distinct earlier MIR assertion.
                reason = "division by zero" if op == "Div" else "remainder by zero"
                before = [body["blocks"][i] for i in path[:-1]]
                assertions = [b["term"]["Assert"][2] for b in before
                              if "Assert" in b["term"] and b["span"] == a["span"]]
                check(reason in assertions, "missing zero check", path)
                if operand_type(body["locals"], left).startswith("i"):
                    check(op + " overflow" in assertions, "missing signed check", path)
                    kind = "signed division"
        if kind:
            yield "arithmetic safety: " + kind, a["span"]
    if "Assert" in term:
        yield f"bb{path[-1]} arithmetic safety: {term['Assert'][2]}", block["span"]
    if "Call" in term:
        yield f"bb{path[-1]} assertion or panic", block["span"]
