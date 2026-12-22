"""Frozen expectations for the three-mode CLI study."""

from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SCALARS = "validation/correspondence/scalar"
LEDGER = ROOT / "examples/ledger"
MODES = ("strict", "fast", "hybrid")
HOST = "x86_64-unknown-linux-gnu"

ACCOUNT = "account::lib::account"
PAYMENTS = "payments::lib::payments"
WITHDRAW = PAYMENTS + "::withdraw"
SETTLE = ACCOUNT + "::Account::settle"
LEDGER_GOALS = {
    ACCOUNT + "::Account::open": 3,
    ACCOUNT + "::Account::available": 3,
    ACCOUNT + "::Account::reserve": 5,
    ACCOUNT + "::Account::try_reserve": 9,
    SETTLE: 6,
    WITHDRAW: 4,
}
DEPS = {
    SETTLE: [WITHDRAW],
    ACCOUNT + "::Account::try_reserve": [
        ACCOUNT + "::Account::available", ACCOUNT + "::Account::reserve",
    ],
    "recursive": ["recursive"],
    "wrap": ["::core::num::<impl u8>::wrapping_add"],
}
VALID = dict(withdraw=4, saturating=4, increment=3, cap=4)
WRONG = dict(overflow=3, wrong=4)
SCALAR_GOALS = dict(
    route=14, classify=4, quotient=5, residue=22, guarded=8, discount=8,
    magnitude=4, rescale=5, decode=1, checked=4, permission=2, floor_half=3,
    wide=5, flag=3,
)


def require(condition, detail):
    if not condition:
        raise ValueError(detail)


@dataclass(frozen=True)
class Case:
    name: str
    source: str | None
    goals: dict[str, int]
    jobs: int = 1
    extra: tuple[str, ...] = ()

    def arguments(self, work, mode, cache):
        require(mode in MODES, mode)
        if self.source is None:
            target = ["--manifest-path", str(work / "ledger/Cargo.toml"), "--workspace", "--locked"]
        else:
            parent = work if self.name == "mixed" else ROOT
            target = [str(parent / self.source)]
        return [
            "check", *target, *self.extra, "--mode", mode, "--format", "json",
            "--timings", "--coverage", "--jobs", str(self.jobs), "--timeout-ms", "30000",
            *(["--no-cache"] if cache == "off" else []),
        ]


LEDGER_CASE = Case("ledger", None, LEDGER_GOALS)
CASES = (
    Case("single", "samples/valid.rs", {"withdraw": 4}, extra=("--function", "withdraw")),
    Case("batch", f"{SCALARS}/originals.rs", SCALAR_GOALS),
    Case("batch", f"{SCALARS}/originals.rs", SCALAR_GOALS, jobs=2),
    Case("induction", "samples/induction.rs", dict(count=7, twice=15, recursive=8, count_range=13)),
    Case("wrong", "samples/invalid.rs", WRONG),
    Case("candidate", "samples/invalid.rs", WRONG, extra=("--no-replay",)),
    Case("mixed", "mixed.rs", VALID | WRONG),
    Case("partial", f"{SCALARS}/partial.rs", dict(undefined_entry=2, undefined_exit=5)),
    Case("unsupported", f"{SCALARS}/unsupported.rs", dict(wrap=0, two_masks=0, float_identity=0)),
    LEDGER_CASE,
)


def schedule(round_number):
    """Balance mode positions in blocks of three measured rounds."""
    turn = round_number - 1
    order = MODES if (turn // 3) % 2 == 0 else MODES[::-1]
    cases = list(enumerate(CASES))
    if round_number % 2 == 0:
        # Alternate which size of Rayon pool runs the scalar batch first.
        cases[1], cases[2] = cases[2], cases[1]
    for index, case in cases:
        start = (index + turn) % 3
        for mode in order[start:] + order[:start]:
            if case == LEDGER_CASE:
                if round_number % 2 == 0:
                    yield case, mode, "off"
                yield case, mode, "empty"
                yield case, mode, "repeat"
                if round_number % 2:
                    yield case, mode, "off"
            else:
                yield case, mode, "off"


def expected(case, name, edit):
    if name in WRONG:
        return "Unknown" if case.name == "candidate" else "Disproven"
    if name in ("undefined_entry", "undefined_exit") or (edit and name == WITHDRAW):
        return "Unknown"
    if name == "wrap" or (edit and name == SETTLE):
        return "Blocked"
    if name in ("float_identity", "two_masks"):
        return "Unsupported"
    return "Proven"


def check_witness(row, edit):
    name = row["function"]
    model = row["counterexample"]
    replay = row["replay"]
    if row["status"] not in ("Unknown", "Disproven"):
        require(model is None and replay is None and not row.get("open_goals"), name)
        return
    require(model and row.get("open_goals"), f"missing witness or open goals for {name}")
    if name == "overflow":
        require(model == {"n": str(2**64 - 1)}, model)
    elif name == "wrong" or name == WITHDRAW:
        balance, amount = int(model["balance"]), int(model["amount"])
        if name == "wrong":
            require(0 <= amount < balance <= 255, model)
        else:
            require(0 <= amount <= balance < 2**64, model)
            require(amount > 0 if edit == "body" else amount == 0, model)
    else:
        require(model == {"d": "0"}, model)
        require(any("definedness" in goal["kind"] for goal in row["open_goals"]), row)
    if row["status"] == "Unknown":
        require(replay is None, f"spurious confirmation for {name}")
    elif name == "overflow":
        require(replay["outcome"] == "panic" and replay["arguments"] == [model["n"] + "u64"], replay)
    else:
        require(replay["outcome"] == "value" and replay["value"] == "0u8", replay)
        require(replay["arguments"] == [model["balance"] + "u8", model["amount"] + "u8"], replay)


def check_coverage(case, coverage, rows):
    if case == LEDGER_CASE:
        require(sorted(c["target"] for c in coverage) == [ACCOUNT, PAYMENTS], coverage)
    else:
        require(len(coverage) == 1 and Path(coverage[0]["target"]).is_absolute(), coverage)
        require(coverage[0]["target"].endswith("/" + case.source), coverage)
    for target in coverage:
        prefix = target["target"] + "::" if case == LEDGER_CASE else ""
        group = [r for r in rows if r["function"].startswith(prefix)]
        omitted = sorted(set(VALID) - {"withdraw"}) if case.name == "single" else []
        size = len(group) + len(omitted)
        require(target["target_triple"] == HOST and target["pointer_width"] == 64, target)
        require(target["features"] == [] and sorted(target["omitted"]) == omitted, target)
        require(target["checked"] == len(group) and target["annotated"] == target["discovered"] == size, target)
        require(target["proven"] == sum(r["status"] == "Proven" for r in group), target)


def validate(case, mode, cache, exit_code, report, edit=""):
    """Validate all rows before accepting any timings. Preserve proof provenance."""
    require(report["schema_version"] == 1 and mode in MODES, "unexpected mode or report schema")
    goals = case.goals.copy()
    if edit:
        require(case == LEDGER_CASE and edit in ("body", "contract"), edit)
        goals[SETTLE] = 0
        if edit == "body":
            goals[WITHDRAW] = 2
    rows = report["results"]
    names = [r["function"] for r in rows]
    require(sorted(names) == sorted(goals), f"missing, extra or duplicate function in {names}")
    check_coverage(case, report["coverage"], rows)
    fast = mode == "fast"
    proof = "SolverVerified" if fast else "KernelChecked"
    provenance = {"Proven": proof, "Unknown": "UnconfirmedCandidate", "Disproven": "ConcreteCounterexample"}
    for row in rows:
        name = row["function"]
        status = expected(case, name, edit)
        require(row["status"] == status and row["provenance"] == provenance.get(status, status), row)
        require(row["mode"] == mode and row["backend"] == ("z3" if fast else "antt"), row)
        hit = fast and cache == "repeat" and status == "Proven"
        require(row["cached"] is hit, f"unexpected cache result for {name}: {row}")
        require(row["dependencies"] == DEPS.get(name, []) and row["obligations"] == goals[name], row)
        if mode == "hybrid" and goals[name]:
            screen = row["screening"]
            require(set(screen) == {"sat", "unsat", "unknown"}, screen)
            require(all(type(v) is int and v >= 0 for v in screen.values()), screen)
            require(sum(screen.values()) == goals[name], f"incomplete screening for {name}")
            require((screen["sat"] == 0) == (status == "Proven"), row)
        else:
            require(row.get("screening") is None, row)
        check_witness(row, edit)
    states = {r["status"] for r in rows}
    code = 2 if states & {"Blocked", "Unsupported"} else int(states != {"Proven"})
    require(exit_code == code, f"exit {exit_code}, expected {code}")
    for key in ("timings", "timings_us", "counts"):
        values = report[key]
        require(values and all(type(v) is int and v >= 0 for v in values.values()), key)
    counts = report["counts"]
    require(counts.keys() == report["timings_us"].keys(), "unpaired timing fields")
    require(counts["missing_driver_timing"] == 0, "incomplete driver timing")
    for phase in ("rustc_startup", "mir_extraction"):
        require(counts[phase] == len(report["coverage"]), f"missing {phase} measurement")
    # Every generated goal has a timer, even for a cached proof. Unsupported
    # controls stop before the first goal. Durations can round down to 0 us.
    require(counts["vc_generation"] == sum(goals.values()), "incorrect VC generation count")
    if fast:
        require(counts["antt"] == counts["antt_core"] == 0, counts)
    elif "Proven" in states:
        # The ledger has two dependency-ready groups. The prerequisites
        # must succeed before the two callers are eligible for a proof.
        minimum = 2 if case == LEDGER_CASE else 1
        require(counts["antt"] >= counts["antt_core"] >= minimum, counts)
    if all(r["cached"] for r in rows):
        require(counts["z3"] == 0, counts)
    elif any(r["obligations"] > 0 for r in rows):
        require(counts["z3"] > 0, counts)
    # Stable across modes, jobs, cache state and rounds. Model choices may differ.
    return {
        r["function"]: {k: r[k] for k in ("assumptions", "specification", "dependencies", "obligations")}
        for r in rows
    }
