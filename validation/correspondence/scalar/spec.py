"""A small, independently parsed contract language for the scalar fixtures."""

import operator
import re
from dataclasses import dataclass
from fractions import Fraction
from functools import cache
from itertools import product


def check(ok, *details):
    if not ok:
        raise AssertionError(details)


@cache
def bounds(ty):
    check(re.fullmatch(r"[iu](8|16|32|64|128)", ty), "machine type", ty)
    size = 1 << int(ty[1:])
    return (0, size - 1) if ty.startswith("u") else (-size // 2, size // 2 - 1)


def sort(ty):
    if ty == "bool":
        return bool
    bounds(ty)
    return int


# Left-associative binary operators, lowest precedence first.
PRECEDENCE = {
    op: i
    for i, group in enumerate(("||", "&&", "== != < > <= >=", "+ -", "* / %"), 1)
    for op in group.split()
}
BINARY = {
    "||": operator.or_, "&&": operator.and_,
    "==": operator.eq, "!=": operator.ne,
    "<": operator.lt, ">": operator.gt, "<=": operator.le, ">=": operator.ge,
    "+": operator.add, "*": operator.mul, "math_sub": operator.sub,
    "nat_sub": lambda x, y: max(x - y, 0),
}
TOKEN = re.compile(r"\w+(?:::(?:MIN|MAX))?|&&|\|\||[!<>=]=|[^\s]")


@dataclass(frozen=True)
class Expr:
    op: str
    ty: type
    args: tuple

    def value(self, env, guards, live=True):
        """Visit both branches to count guards. Mask guards under a skipped branch."""
        op = self.op
        if op == "literal":
            return self.args[0]
        if op == "identifier":
            return env[self.args[0]]
        x = self.args[0].value(env, guards, live)
        if op == "neg":
            return -x
        if op == "!":
            return not x
        if op == "if":
            yes = self.args[1].value(env, guards, live and x)
            no = self.args[2].value(env, guards, live and not x)
            return yes if x else no
        skipped = (op == "&&" and not x) or (op == "||" and x)
        y = self.args[1].value(env, guards, live and not skipped)
        if op in ("/", "%"):
            guards.append(not live or y != 0)
            # Fraction avoids both floating-point rounding and floor division.
            q = int(Fraction(x, y)) if y else 0
            return q if op == "/" else x - q * y
        return BINARY[op](x, y)


class Parser:
    """Parse just the one-line annotations used here, rejecting other constructs."""

    def __init__(self, text, names, signed):
        self.tokens = TOKEN.findall(text)
        self.names = names
        self.signed = signed

    def take(self, expected=None):
        token = self.tokens.pop(0)
        check(expected is None or token == expected, "expected", expected, token)
        return token

    def grouped(self, close):
        result = self.parse()
        self.take(close)
        return result

    def atom(self):
        token = self.take()
        if token == "(":
            return self.grouped(")")
        if token == "if":
            condition = self.grouped("{")
            yes = self.grouped("}")
            self.take("else")
            no = self.atom() if self.tokens[0] == "if" else self.block()
            check(condition.ty is bool and yes.ty == no.ty, "ill-typed conditional")
            return Expr("if", yes.ty, (condition, yes, no))
        if token == "old":
            self.take("(")
            name = self.take()
            self.take(")")
            check(name in self.names and name != "result", "old identifier", name)
            # Only by-value scalar arguments are admitted. Their names denote entry snapshots.
            return Expr("identifier", self.names[name], (name,))
        if token in ("nat_sub", "math_sub"):
            self.take("(")
            x, y = self.grouped(","), self.grouped(")")
            check(x.ty == y.ty == int, "subtraction operands")
            return Expr(token, int, (x, y))
        if token in ("!", "-"):
            x = self.atom()
            check(x.ty is (bool if token == "!" else int), "unary operand")
            return Expr("!" if token == "!" else "neg", x.ty, (x,))
        if token in ("true", "false"):
            return Expr("literal", bool, (token == "true",))
        if token.isdecimal():
            return Expr("literal", int, (int(token),))
        if "::" in token:
            ty, constant = token.split("::")
            return Expr("literal", int, (bounds(ty)[constant == "MAX"],))
        check(token in self.names, "unknown name", token)
        return Expr("identifier", self.names[token], (token,))

    def block(self):
        self.take("{")
        return self.grouped("}")

    def parse(self, minimum=1):
        x = self.atom()
        while self.tokens and PRECEDENCE.get(self.tokens[0], 0) >= minimum:
            op = self.take()
            y = self.parse(PRECEDENCE[op] + 1)
            operand = bool if op in ("&&", "||") else int
            check(x.ty == y.ty and (op in ("==", "!=") or x.ty == operand), "operands", op)
            result = bool if PRECEDENCE[op] <= 3 else int
            if op == "-":
                op = "math_sub" if self.signed else "nat_sub"
            x = Expr(op, result, (x, y))
        return x

    def predicate(self):
        expr = self.parse()
        check(not self.tokens and expr.ty == bool, "expected a clause", self.tokens)
        return expr


@dataclass
class Clause:
    kind: str
    number: int
    text: str
    line: int
    expr: Expr

    @property
    def label(self):
        return f"{self.kind} #{self.number} ({self.text})"

    @property
    def partial(self):
        return "/" in self.text or "%" in self.text

    def evaluate(self, env):
        guards = []
        value = self.expr.value(env, guards)
        # Each partial clause in the corpus contains exactly one variable divisor.
        check(len(guards) == int(self.partial), "definedness count", self.text)
        return guards, value


@dataclass
class Case:
    name: str
    args: dict
    result: str
    clauses: list
    line: int
    source: str

    @property
    def signed(self):
        return any(t.startswith("i") for t in [*self.args.values(), self.result])

    @property
    def inputs(self):
        return product(*({"bool": (False, True), "u8": range(256), "i8": range(-128, 128)}[t]
                         for t in self.args.values()))


def cases(path):
    """Read a deliberately narrow Rust fixture format, independent of verifier metadata."""
    line = 1
    for chunk in path.read_text().strip().split("\n\n"):
        lines = chunk.splitlines()
        count = next(i for i, s in enumerate(lines) if s.startswith("pub fn "))
        name, params, result = re.fullmatch(r"pub fn (\w+)\((.+)\) -> (\w+) \{", lines[count]).groups()
        args = dict(arg.removeprefix("mut ").split(": ") for arg in params.split(", "))
        case = Case(name, args, result, [], line + count, chunk)
        names = {k: sort(v) for k, v in args.items()}
        for offset, marker in enumerate(lines[:count]):
            kind, text = re.fullmatch(r"#\[provably::(requires|assumes|ensures)\((.+)\)\]", marker).groups()
            env = names | {"result": sort(result)} if kind == "ensures" else names
            expr = Parser(text, env, case.signed).predicate()
            number = 1 + sum(c.kind == kind for c in case.clauses)
            case.clauses.append(Clause(kind, number, text, line + offset, expr))
        check(any(c.kind == "ensures" for c in case.clauses), "missing postcondition", name)
        yield case
        line += len(lines) + 1
