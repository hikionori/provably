"""Small concrete interpreter for the fixture subset of serialized mir_data.

Cells give loans identity, even for equal contents. Each call executes the
actual child body. No summaries, logical claims or proof paths are consulted.
"""

import operator

from reference import CASES, ENDS, MARKS, PANIC, SETS, concrete, require

UNSET = object()
COMPARE = {"Eq": operator.eq, "Ne": operator.ne, "Le": operator.le,
           "Lt": operator.lt, "Gt": operator.gt, "BitAnd": operator.and_}


class Cell:
    __slots__ = ("value",)

    def __init__(self, value=UNSET):
        self.value = value

    def read(self):
        if self.value is UNSET:
            raise ValueError("read from moved or uninitialized cell")
        return self.value


def flat(values):
    for v in values:
        if isinstance(v, Cell):
            yield from flat([v.read()])
        elif isinstance(v, (list, tuple)):
            yield from flat(v)
        else:
            yield v


def args_for(name, x):
    if name in ENDS:
        return [[Cell(b) for b in x]]
    if name == "captured":
        return [Cell([Cell(b) for b in x[:2]]), *x[2:]]
    if name in SETS:
        return [Cell(x[:2]), *x[2:]]
    n = CASES[name].mutable
    return [*(Cell(b) for b in x[:n]), *x[n:]]


def execute(bodies, name, x, paths):
    calls = []
    args = args_for(name, x)
    output = invoke(bodies, name, args, calls, paths, x)
    return output, calls


def invoke(bodies, name, args, calls, paths, original):
    b = bodies[name]
    require(len(args) == b["args"], name, "argument count")
    lenders = [arg for arg in args if isinstance(arg, Cell)]
    locals_ = [Cell() for _ in b["locals"]]
    for dst, value in zip(locals_[1:], args):
        dst.value = value

    def place(p):
        c = locals_[p["local"]]
        for projection in p["projection"]:
            value = c.read()
            if projection == "Deref":
                c = value
            elif "Index" in projection:
                i = locals_[projection["Index"]].read()
                require(0 <= i < len(value), name, "index", i)
                c = value[i]
            else:
                c = value[projection["Field"]]
            require(isinstance(c, Cell), name, "not a cell", p)
        return c

    def operand(o):
        if "Const" in o:
            value, ty = o["Const"]
            if ty == "Unit":
                return None
            if ty == "Bool":
                return {"true": True, "false": False}[value]
            return int(value)
        tag, p = next(iter(o.items()))
        c = place(p)
        value = c.read()
        if tag == "Move":
            c.value = UNSET
        elif tag != "Copy":
            raise ValueError(o)
        return value

    def rhs(r):
        tag, data = next(iter(r.items()))
        if tag == "Use":
            return operand(data)
        if tag == "Ref":
            return place(data[0])
        if tag == "Aggregate" and data[0] == "array":
            return [Cell(operand(o)) for o in data[1]]
        if tag == "Cast" and data[1] == {"Int": "usize"}:
            return int(operand(data[0]))
        if tag == "Unary" and data[0] == "Not":
            return not operand(data[1])
        if tag == "Binary":
            op, left, right = data
            a, b = operand(left), operand(right)
            if op in COMPARE:
                return COMPARE[op](a, b)
            if op in ("AddWithOverflow", "SubWithOverflow"):
                # Only u8 increments and usize (64-bit) N - 1 occur here.
                value, modulus = (a + b, 256) if op == "AddWithOverflow" else (a - b, 1 << 64)
                return [Cell(value % modulus), Cell(not 0 <= value < modulus)]
        if tag == "Model" and name == "clear":
            model, ops = data
            (receiver,) = map(operand, ops)
            require(receiver is lenders[0], name, "receiver changed")
            return {"cleared": (False, False), "finish_mut": None}[model]
        raise ValueError(r)

    def record(path):
        if paths is not None:
            paths.add(tuple(path))

    header = name in MARKS or name in {"flush", "skip"}
    bb, path, step = 0, [], 0
    for _ in range(2048):  # At most 255 iterations, each at most four blocks.
        path.append(bb)
        if header and bb == 1:
            # At the first visit the prefix represents initiation. At later
            # visits it describes a full edge back to the same cut.
            record(path)
            path = [0, 1]
            i = locals_[b["local_names"].index("i")].read()
            require(step == i, name, "counter at loop header", step, i)
            if name in MARKS:
                expected = concrete(name, (original[0], step))[0][1:]
            else:
                expected = original[:2] if step == 0 else concrete(name, original)[0][1:]
            require(tuple(flat(lenders)) == expected, name, "loop state", original, step)
            step += 1
        block = b["blocks"][bb]
        for a in block["assigns"]:
            value = rhs(a["value"])
            place(a["dest"]).value = value
        term = block["term"]
        if term == "Return":
            record(path)
            return (locals_[0].read(), *flat(lenders))
        tag, data = next(iter(term.items()))
        if tag == "Goto":
            bb = data
        elif tag == "Switch":
            cond, arms, other = data
            key = str(int(operand(cond)))
            bb = dict(arms).get(key, other)
        elif tag == "Assert":
            cond, want, _, bb = data
            if operand(cond) is not want:
                record(path)
                return PANIC
        elif tag == "Call":
            target, ops, dest, bb = data
            if target == "::<builtin>::panic":
                record(path)
                return PANIC
            require(target == CASES[name].callee, name, "unexpected callee", target)
            arguments = list(map(operand, ops))
            old = tuple(flat(arguments))
            owner = lenders.index(arguments[0]) if isinstance(arguments[0], Cell) else None
            out = invoke(bodies, target, arguments, calls, None, old)
            calls.append((target, old, owner, out))
            if out == PANIC:
                record(path)
                return PANIC
            place(dest).value = out[0]
        else:
            raise ValueError(term)
    raise ValueError(f"unexpected long execution in {name}")
