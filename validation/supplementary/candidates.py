"""Generate Rust checks for solver inputs beyond the CLI's scalar replay support."""

import json
import re

from frozen import require


def literal(value):
    # Never splice an unchecked model string into executable Rust.
    require(isinstance(value, str) and re.fullmatch(r"-?\d+|true|false", value), value)
    return value


def pair(fn, init, args, observe="r"):
    """These frozen pairs have contracts that determine every compared result or field."""
    original = fn.removesuffix("_alt").removesuffix("_wrong")

    def call(name):
        return "{ " + init + f" let r = {name}({args}); {observe}" + " }"

    return f'assert_ne!({call(original)}, {call(fn)}, "{fn}");'


def ownership(fn, m):
    """Construct the two lender states independently and compare every observable field."""
    m = {k: literal(v) for k, v in m.items()}
    if fn == "counter_wrong":
        require(int(m["n"]) < 255, m)
        return pair(fn, f'let mut a = {m["n"]};', "&mut a", "(r, a)")
    if fn == "partial_wrong":
        arg = "Bin { first: Item { value: %s }, second: Item { value: %s } }" % (
            m["bin.first.value"], m["bin.second.value"])
        return pair(fn, "", arg, "(r.first.value, r.second.value)")
    if "x" in m:
        init = f'let (mut x, mut y) = ({m["x"]}, {m["y"]});'
        suffix = ", " + m["left"] if "left" in m else ""
        return pair(fn, init, "&mut x, &mut y" + suffix, "(r, x, y)")
    if "p.x" in m:
        init = 'let mut p = Point { x: %s, y: %s };' % (m["p.x"], m["p.y"])
        if fn in ("struct_move_wrong", "rebuild_wrong"):
            return pair(fn, init, "p")
        suffix = "".join(", " + m[k] for k in ("left", "stop") if k in m)
        return pair(fn, init, "&mut p" + suffix, "(r, p.x, p.y)")
    if "pair.0" in m:
        return pair(fn, f'let mut a = ({m["pair.0"]}, {m["pair.1"]});', "&mut a", "a")
    if "i" in m:
        require(m["i"] in ("0", "1"), m)
    if "p[0].x" in m:
        points = ["Point { x: %s, y: %s }" % (m[f"p[{j}].x"], m[f"p[{j}].y"]) for j in range(2)]
        return pair(fn, 'let mut p = [' + ", ".join(points) + '];', "&mut p, " + m["i"],
                    "p.map(|v| (v.x, v.y))")
    init = f'let mut a = [{m["data[0]"]}, {m["data[1]"]}];'
    if fn in ("frozen_index_wrong", "indexed_call_wrong", "cursor_wrong"):
        return pair(fn, init + " let mut i = " + m["i"] + ";", "&mut a, &mut i", "(r, a, i)")
    return pair(fn, init, "&mut a" + (", " + m["i"] if "i" in m else ""), "(r, a)")


def array(m, n, prefix="a"):
    return "[" + ", ".join(m[f"{prefix}[{i}]"] for i in range(n)) + "]"


def sequence(fn, m):
    """Preserve modeled entries. Only unread suffix bytes and String contents are arbitrary."""
    m = {k: literal(v) for k, v in m.items()}
    n = int(m["a.len"]) if fn in ("clear_len_alt", "trim_alt", "tail_alt", "sum_alt", "same_alt",
                                  "fallback_alt", "replace_alt", "shrink_alt", "last_alt") else 0
    i = int(m["i"]) if fn in ("read_alt", "copy_alt", "cell_alt", "replace_alt", "fallback_alt") else 0
    # Reject a model we cannot afford to materialize. Never truncate a witness.
    require(0 <= n <= 2**20, f"{fn}: unmaterialized candidate length {n}")
    require(0 <= i <= 2**64 - 1, (fn, m))
    if fn == "clear_len_alt":
        require(n > 0, m)
        return pair(fn, f'let mut a = "x".repeat({n});', "&mut a", "(r, a)")
    if fn in ("prices_alt", "take_alt", "erase_alt"):
        is_set = fn == "erase_alt"
        name, kind = ("set", "HashSet") if is_set else ("map", "HashMap")
        items = []
        for k in ("true", "false"):
            require(m[f"{name}.has_{k}"] in ("true", "false"), m)
            if m[f"{name}.has_{k}"] == "true":
                items.append(k if is_set else f'({k}, {m[f"map[{k}]"]})')
        init = f'let mut a = std::collections::{kind}::from([{", ".join(items)}]);'
        return pair(fn, init, "&mut a" + (", " + m["k"] if is_set or fn == "take_alt" else ""), "(r, a)")
    if fn == "cell_alt":
        require(i < 2 and m["j"] in ("0", "1"), m)
        cells = [f'({m[key+".0"]}, {m[key+".1"]})' for key in
                 ("a[0][0]", "a[0][1]", "a[1][0]", "a[1][1]")]
        return pair(fn, "", '[[%s, %s], [%s, %s]]' % tuple(cells) + f', {i}, {m["j"]}')
    if fn in ("read_alt", "copy_alt", "self_index_alt"):
        require(i < 2, m)
        if fn == "self_index_alt":
            require(all(m[f"a[{j}]"] in ("0", "1") for j in range(2)), m)
            return pair(fn, "", array(m, 2))
        if fn == "read_alt":
            return pair(fn, "", f'{array(m, 2)}, {i}')
        return pair(fn, f'let mut a = {array(m, 2)};', f"&mut a, {i}", "(r, a)")
    if fn == "within_alt":
        require(0 <= int(m["lo"]) <= int(m["hi"]) <= 3, m)
        return pair(fn, "", f'{array(m, 3)}, {m["lo"]}, {m["hi"]}')
    if fn in ("trim_alt", "tail_alt"):
        require(n >= 16, m)
    else:
        require({"sum_alt": n == 2, "fallback_alt": n <= 18 and (i < 16 or i >= n),
                 "same_alt": n <= 3, "replace_alt": n == 3 and i < 3,
                 "shrink_alt": n == 3, "last_alt": n <= 2}[fn], m)
    init = f"let mut a = vec!{array(m, min(n, 16))};"
    if n > 16:
        init += f" a.resize({n}, 0);"
    suffix = ""
    if fn == "same_alt":
        suffix = ", " + array(m, 2, "b")
    elif fn == "replace_alt":
        suffix = f', {i}, {m["v"]}'
    elif fn == "fallback_alt":
        suffix = f", {i}"
    return pair(fn, init, "&mut a" + suffix, "(r, a)")


def dispatch(study, group, fn, model, root):
    """Use the selected instance itself. Narrowed contracts are checked separately."""
    m = {k: literal(v) for k, v in model.items()}
    path = root / group / "subject.rs" if study == "generics" else root / "raw" / group / "sample.rs"
    require(re.fullmatch(r"[\w<>:, ]+", fn), fn)
    x = 0 if group in ("interval_changed", "corner/wide_first") else int(m["self" if "self" in m else "x"])
    args = str(x)
    if group == "tick_changed":
        require(x < 5, m)
        expected = x + 1
    elif group == "interval_changed":
        a, b = int(m["x.lo"]), int(m["x.hi"])
        require(a <= b, m)
        args = "Interval { lo: %d, hi: %d }" % (a, b)
        expected = b
    elif group == "corner/wide_first":
        args = f'[{array(m, 3, "a[0]")}, {array(m, 3, "a[1]")}]'
        expected = int(m["a[1][2]"] == "true")
    elif group.startswith("stretch/"):
        require(x <= 100, m)
        expected = x + 2 if group == "stretch/inherent" else 2 * x
    elif group == "norm/negative":
        expected = abs(x)
    elif group == "axis/swap":
        c, r = map(int, re.findall(r"\d+", fn))
        expected = r * x + c
    else:
        y = int(m["y"])
        args = f"{x}, {y}"
        if group == "remainder/quotient":
            require(y and (x, y) != (-128, -1), m)
            expected = (-1 if x < 0 else 1) * (abs(x) % abs(y))
        elif group == "gap/tie":
            require(-60 <= y <= x <= 60, m)
            expected = x - y
        else:
            expected = {"maximum_changed": max, "minimum/larger": min}[group](x, y)
    return ('{ mod case { include!(' + json.dumps(str(path), ensure_ascii=False) + '); pub fn check() { '
            + f'assert_ne!({fn}({args}) as i128, {expected}, "{group} {fn}");'
            + ' } } case::check(); }')
