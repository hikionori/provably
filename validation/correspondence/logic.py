"""Independent evaluator for serialized Provably IR, using mathematical integers.

Use evaluate(expr, values) for a single valuation. For many valuations of the
same expression, compile_expr checks sorts once and returns a callable. Neither
API emits or invokes solver code. A total logical quotient at zero does not
discharge the separate definedness obligation of a partial source operation.
"""

from operator import add, and_, eq, itemgetter, le, lt, mul, or_, sub


def _quotient(x, y):
    if y == 0:
        return 0
    magnitude = abs(x) // abs(y)
    return -magnitude if (x < 0) != (y < 0) else magnitude


_BINARY = {
    "Add": (int, int, add),
    "Sub": (int, int, sub),
    "NatSub": (int, int, lambda x, y: max(0, x - y)),
    "Mul": (int, int, mul),
    "Div": (int, int, _quotient),
    "Rem": (int, int, lambda x, y: x - y * _quotient(x, y)),
    "Eq": (None, bool, eq),
    "Lt": (int, bool, lt),
    "Le": (int, bool, le),
    "And": (bool, bool, and_),
    "Or": (bool, bool, or_),
}


def _compile(expr, types):
    if not isinstance(expr, dict) or len(expr) != 1:
        raise ValueError(f"expected one expression tag, got {expr!r}")
    tag, node = next(iter(expr.items()))
    if tag == "Var" and type(node) is int and 0 <= node < len(types):
        return types[node], itemgetter(node)
    if (tag == "Int" and type(node) is int) or (tag == "Bool" and type(node) is bool):
        return type(node), lambda _: node
    if tag == "Not":
        sort, operand = _compile(node, types)
        if sort is bool:
            return bool, lambda values: not operand(values)
    if tag == "Ite":
        condition, yes, no = (_compile(child, types) for child in node)
        if condition[0] is bool and yes[0] == no[0]:
            return yes[0], lambda v: yes[1](v) if condition[1](v) else no[1](v)
    if tag == "Binary":
        op, a, b = node
        if op in _BINARY:
            expected, result, function = _BINARY[op]
            left_type, left = _compile(a, types)
            right_type, right = _compile(b, types)
            if left_type == right_type and expected in (None, left_type):
                return result, lambda v: function(left(v), right(v))
    raise ValueError(f"ill-typed or unsupported expression {expr!r}")


def compile_expr(expr, types, expected=None):
    """Check an Expr under Python scalar types. Call with values of these types."""
    if any(t not in (int, bool) for t in types):
        raise ValueError(f"non-scalar input types {types!r}")
    sort, function = _compile(expr, types)
    if expected is not None and sort != expected:
        raise ValueError(f"expected {expected}, got {sort} for {expr!r}")
    return function


def evaluate(expr, values):
    """Evaluate a JSON ir::Expr with Var(i) bound to the i-th scalar in values."""
    return compile_expr(expr, tuple(map(type, values)))(values)
