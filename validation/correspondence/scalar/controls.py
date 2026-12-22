"""Deliberately corrupt copies of public traces. Each must fail for its intended reason."""

from copy import deepcopy

from compare import Comparison
from spec import check


def remove_sites(trace, indices):
    """Keep the paths, return ranges, and both problems mutually consistent."""
    keep = []
    for ret in trace["returns"]:
        start, size = ret["first_goal"], ret["goal_count"]
        ret["first_goal"] -= sum(i < start for i in indices)
        ret["goal_count"] -= sum(start <= i < start + size for i in indices)
        if ret["goal_count"]:
            keep.append(ret)
    trace["returns"] = keep
    for i in sorted(indices, reverse=True):
        for key in ("problem", "normalized"):
            del trace[key]["goals"][i]
        del trace["paths"][i]


def controls(group, case, row, native):
    detected = []

    def probe(name, reason, damage):
        trace = deepcopy(row["trace"])
        damage(trace)
        try:
            Comparison(case, trace).run(native)
        except AssertionError as err:
            check(err.args[0][0] == reason, "unexpected control failure", name, err)
            detected.append(name)
        else:
            raise AssertionError(f"missed trace corruption: {name}")

    def both(change):
        def damage(trace):
            for key in ("problem", "normalized"):
                change(trace[key])
        return damage

    def index(label):
        return next(i for i, g in enumerate(row["trace"]["problem"]["goals"]) if label in g["kind"])

    if (group, case.name) == ("originals", "route"):
        ret = min(row["trace"]["returns"], key=lambda r: len(r["path"]))
        start = ret["first_goal"]
        exit_ids = range(start, start + ret["goal_count"])
        add = index("arithmetic safety: AddWithOverflow")
        probe("missing operation guard", "site count", lambda t: remove_sites(t, [add]))
        probe("missing postcondition", "site count", lambda t: remove_sites(t, [start]))
        probe("missing early exit", "path inventory", lambda t: remove_sites(t, exit_ids))
        probe("dropped branch fact", "premise coverage",
              both(lambda p: p["goals"][start]["facts"].pop()))
        probe("spurious false premise", "premise coverage",
              both(lambda p: p["goals"][start]["facts"].append({"Bool": False})))
        probe("wrong postcondition truth", "claim",
              both(lambda p: p["goals"][start].update(claim={"Bool": False})))

        def replace_entry(p):
            p["preconditions"][-1] = {"Bool": True}

        def wrong_return(t):
            next(r for r in t["returns"] if r["first_goal"] == start)["result"] = {"Int": 2}

        def wrong_path(t):
            t["paths"][start] = [0, ret["path"][-1]]

        probe("missing assumption", "entry", both(replace_entry))
        probe("incorrect exit value", "exit value", wrong_return)
        probe("incorrect path attribution", "path inventory", wrong_path)
    if (group, case.name) == ("originals", "guarded"):
        entry = index("definedness: requires")
        probe("unguarded short circuit", "claim",
              both(lambda p: p["goals"][entry].update(claim={"Not": {
                  "Binary": ["Eq", {"Var": 0}, {"Int": 0}]}})))
    if (group, case.name) == ("originals", "checked"):
        panic = index("assertion or panic")
        probe("missing infeasible panic edge", "path inventory", lambda t: remove_sites(t, [panic]))
        probe("bad normalization on inactive claim", "normalization",
              lambda t: t["normalized"]["goals"][panic].update(claim={"Bool": True}))
    if (group, case.name) == ("originals", "permission"):
        def wrong_branch(t):
            # At (false, true, false) this leaves the result unchanged.
            t["body"]["blocks"][0]["assigns"][0]["value"]["Use"]["Copy"]["local"] = 2

        probe("wrong MIR branch operand", "source branches", wrong_branch)
    if (group, case.name) == ("originals", "classify"):
        def wrong_pattern(t):
            t["body"]["blocks"][0]["term"]["Switch"][1][0][0] = "127"

        probe("wrong signed switch pattern", "native/MIR", wrong_pattern)
    if (group, case.name) == ("mutants", "discount"):
        guard = index("arithmetic safety: SubWithOverflow")
        probe("masked underflow", "claim",
              both(lambda p: p["goals"][guard].update(claim={"Bool": True})))
    return detected
