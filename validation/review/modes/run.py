"""Independent local checks of assurance labels, selection and failure discovery."""

import json
import os
import subprocess
import sys
from pathlib import Path
from tempfile import TemporaryDirectory

ROOT = Path(os.environ.get("PROVABLY_ROOT", Path(__file__).resolve().parents[3])).resolve()
CLI = Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else ROOT / "target/debug/cargo-provably"
BRIDGE = Path(sys.argv[2]).resolve() if len(sys.argv) > 2 else ROOT / "integrations/bridge"
MODES = {"fast": "SolverVerified", "strict": "KernelChecked", "hybrid": "KernelChecked"}
FAILURES = []


def expect(condition, label):
    print("PASS" if condition else "FAIL", label, flush=True)
    if not condition:
        FAILURES.append(label)


def run(*cmd, data=None):
    return subprocess.run(cmd, capture_output=True, input=data, timeout=120)


def verify(mode, *args):
    proc = run(CLI, "check", "--mode", mode, "--format", "json", "--timings", "-j1", *args)
    assert proc.stdout, proc.stderr
    doc = json.loads(proc.stdout)
    rows = {r["function"].split("::")[-1]: r for r in doc["results"]}
    assert len(rows) == len(doc["results"]) > 0
    for row in rows.values():
        assert row["mode"] == mode
        assert row["backend"] == ("z3" if mode == "fast" else "antt")
        assert mode == "hybrid" or "screening" not in row
        if row["status"] == "Proven":
            assert row["provenance"] == MODES[mode] and row["obligations"] > 0
            if mode == "hybrid":
                assert row["screening"]["sat"] == 0
                assert sum(row["screening"].values()) == row["obligations"]
        else:
            assert row["level"] is None and "evidence_level" not in row
        assert mode == "fast" or not row["cached"]
    return proc.returncode, rows, doc


def standalone():
    Path("calls.rs").write_text("""\
#[derive(Verify)] #[invariant(self.n > 0)] pub struct Token { n: u8 }
#[verify] pub fn empty(t: [Token; 0]) -> u8 { 0 }
#[verify] pub fn shared(t: &Token) -> u8 { 0 }
#[ensures(result == true)] pub fn keep(t: &mut Token) -> bool { true }
#[ensures(result <= 1)] pub fn weak(x: u8) -> u8 { 0 }
#[ensures(result == x)]
pub fn first(x: u8) -> u8 { if x == 0 { weak(x) } else if x == 1 { 0 } else { x } }
#[ensures(result == x)]
pub fn second(x: u8) -> u8 { if x == 1 { 0 } else if x == 0 { weak(x) } else { x } }
""")
    for mode in MODES:
        code, rows, _ = verify(mode, "calls.rs", "--trace")
        assert code == 1 and rows["weak"]["status"] == "Proven", rows
        for key in ("empty", "shared"):
            goals = rows[key]["trace"]["normalized"]["goals"]
            assert len(goals) == 1 and goals[0]["kind"].endswith("checked return domain")
        expect(
            [rows[k]["level"] for k in ("empty", "shared", "keep")] == ["L2", "L2", "L4"],
            f"{mode} distinguishes assumptions from exit obligations",
        )
        expect(
            all(
                rows[k]["provenance"] == "ConcreteCounterexample"
                and rows[k]["counterexample"] == {"x": "1"}
                and rows[k]["replay"]["value"] == "0u8"
                and rows[k]["replay"]["z3_unique_result"] == "1u8"
                for k in ("first", "second")
            ),
            f"{mode} replays both branch orders",
        )
    code, rows, _ = verify("hybrid", "calls.rs", "--function", "first", "--no-replay")
    expect(
        code == 1
        and rows["first"]["provenance"] == "UnconfirmedCandidate"
        and rows["first"]["screening"]["sat"] == 2
        and rows["first"]["replay"] is None,
        "disabling replay keeps the model unconfirmed",
    )


def bridge():
    command = [sys.executable, "-IB", BRIDGE]
    flags = ["--file", "line.rs", "--lock", "fast.lock"]
    path = Path("line.rs").resolve()
    good = "#[ensures(result == 1)] pub fn ok() -> u8 {1}\n"
    path.write_text(good)
    assert run(*command, "snapshot", *flags, "--mode", "fast").returncode == 0
    assert json.loads(Path("fast.lock").read_bytes())["mode"] == "fast"
    for option, first, last in (("--mode", "strict", "fast"), ("--backend", "antt", "z3")):
        check = run(*command, "guard", *flags, option, first, option, last)
        expect(check.returncode == 2 and not check.stdout, f"duplicate {option} rejected")

    flags = ["--file", "line.rs", "--lock", "hybrid.lock"]
    assert run(*command, "snapshot", *flags, "--mode", "hybrid").returncode == 0
    expect(
        run(*command, "guard", *flags, "--backend", "antt").returncode == 2,
        "strict and hybrid locks stay distinct",
    )
    calls = [
        {"method": "initialize", "params": {"protocolVersion": "2025-11-25"}},
        {
            "method": "tools/call",
            "params": {"name": "provably_check", "arguments": {"mode": "fast"}},
        },
        {"method": "tools/call", "params": {"name": "provably_check", "arguments": {}}},
    ]
    data = b"".join(
        json.dumps(dict(jsonrpc="2.0", id=i, **call)).encode() + b"\n"
        for i, call in enumerate(calls, 1)
    )
    for source, accept, status, evidence in (
        (good, True, "Unchanged", "KernelChecked"),
        (good.replace("{1}", "{0}"), False, "Unchanged", "ConcreteCounterexample"),
        (good.replace("==", "<=").replace("{1}", "{0}"), False, "Changed", "KernelChecked"),
    ):
        path.write_text(source)
        proc = run(*command, "mcp", *flags, "--mode", "hybrid", data=data)
        assert proc.returncode == 0, proc.stderr
        _, refused, answer = map(json.loads, proc.stdout.splitlines())
        response = answer["result"]["structuredContent"]
        expect(
            "error" in refused
            and answer["result"]["isError"] is not accept
            and response["accepted"] is accept
            and response["guard"]["status"] == status
            and response["verification"]["results"][0]["provenance"] == evidence,
            f"MCP fixed hybrid target {status} / {evidence}",
        )

    # A bare CR in a Rust line comment is different from LF. A text-mode
    # universal newline reader can accidentally hide the second function.
    wrong = "#[ensures(result == 1)] pub fn wrong() -> u8 {0}\n"
    disk = good + "// next"
    document = {"uri": path.as_uri(), "version": 1}
    requests = [
        {"id": 1, "method": "initialize", "params": {}},
        {
            "method": "textDocument/didOpen",
            "params": {
                "textDocument": {
                    **document,
                    "languageId": "rust",
                    "text": disk + "\n" + wrong,
                }
            },
        },
        {"id": 2, "method": "provably/check", "params": {"textDocument": document}},
    ]
    data = b""
    for request in requests:
        packet = json.dumps({"jsonrpc": "2.0", **request}).encode()
        data += f"Content-Length: {len(packet)}\r\n\r\n".encode() + packet
    for separator in ("\n", "\r\n", "\r"):
        path.write_bytes((disk + separator + wrong).encode())
        proc = run(*command, "lsp", "--mode", "hybrid", data=data)
        assert proc.returncode == 0, proc.stderr
        response = json.loads(proc.stdout.rsplit(b"\r\n\r\n", 1)[1])["result"]
        if separator == "\r":
            expect(not response["proven"] and "error" in response, "LSP rejects bare CR mismatch")
        else:
            expect(
                not response["proven"]
                and response["results"] == 2
                and b"ConcreteCounterexample" in proc.stdout,
                f"LSP checks both rows for {separator!r}",
            )


def workspace():
    Path("Cargo.toml").write_text('[workspace]\nmembers = ["app", "helper"]\nresolver = "3"\n')
    for name in ("app", "helper"):
        Path(name, "src").mkdir(parents=True)
        dependency = 'helper = { path = "../helper" }' if name == "app" else ""
        Path(name, "Cargo.toml").write_text(f"""\
[package]
name = "{name}"
version = "0.1.0"
edition = "2024"
[features]
profiling = []
fault = []
[dependencies]
provably = {{ path = {json.dumps(str(ROOT))} }}
{dependency}
""")
    Path("app/src/main.rs").write_text("""\
#[provably::ensures(result == x)] pub fn stable(x: u8) -> u8 { x }
fn main() {}
""")
    Path("app/src/lib.rs").write_text("""\
#[provably::ensures(result == x)] pub fn entry(x: u8) -> u8 { helper::relay(x) }
""")
    Path("helper/src/lib.rs").write_text("""\
#[provably::pure] #[provably::ensures(result == x)]
pub fn identity(x: u8) -> u8 { if cfg!(feature="fault") && x == 3 { 0 } else { x } }
#[provably::ensures(result == crate::identity(x))] pub fn relay(x: u8) -> u8 { identity(x) }
""")
    selection = ["--workspace", "--lib", "--function", "entry"]
    for hits in (False, True):
        code, rows, doc = verify("fast", *selection)
        assert code == 0 and set(rows) == {"entry", "identity", "relay"}, rows
        assert rows["entry"]["function"] == "app::lib::app::entry"
        assert rows["entry"]["dependencies"] == ["helper::lib::helper::relay"]
        assert rows["relay"]["dependencies"] == ["helper::lib::helper::identity"]
        definition = rows["relay"]["specification"]["definitions"]["identity"]
        assert definition["spec"] == rows["identity"]["specification"]
        expect(
            all(row["cached"] == hits for row in rows.values())
            and doc["counts"]["z3"] == (0 if hits else 3),
            f"fast cache hit = {hits}",
        )
    for mode, action in (("strict", "--export"), ("hybrid", "--against")):
        code, rows, doc = verify(mode, *selection, action, "chain")
        expect(
            code == 0
            and set(rows) == {"entry", "identity", "relay"}
            and [k for k, r in rows.items() if r.get("evidence_level") == "L5"] == ["entry"]
            and doc["counts"]["cache_lookup"] == 0
            and doc["counts"]["antt_core"] >= 3,
            f"{mode} checks full closure, L5 only on selected subject",
        )
    for mode in MODES:
        extra = [] if mode == "fast" else ["--against", "chain"]
        code, rows, _ = verify(mode, *selection, "--features", "helper/fault", *extra)
        expect(
            code == 2
            and rows["identity"]["provenance"] == "UnconfirmedCandidate"
            and rows["identity"]["counterexample"] == {"x": "3"}
            and all(rows[k]["status"] == "Blocked" for k in ("entry", "relay")),
            f"{mode} changed dependency blocks both callers",
        )
    # Without incremental compilation an executable can lack both SVH and rmeta.
    target = ["-p", "app", "--bin", "app", "--function", "stable"]
    code, _, doc = verify("strict", *target, "--export", "unit")
    assert code == 0 and doc["coverage"][0]["features"] == []
    assert verify("strict", *target, "--against", "unit")[0] == 0
    code, rows, doc = verify("strict", *target, "--features", "profiling", "--against", "unit")
    assert doc["coverage"][0]["features"] == ["profiling"]
    expect(
        code == 2
        and rows["stable"]["status"] == "Blocked"
        and "binding mismatch" in rows["stable"]["message"],
        "Cargo feature binding",
    )


if __name__ == "__main__":
    with TemporaryDirectory() as temp:
        scratch = Path(temp)
        os.environ.update(
            PATH=f"{CLI.parent}{os.pathsep}{os.environ['PATH']}",
            PROVABLY_DRIVER=str(ROOT / "driver/target/release/provably-driver"),
            ANTT=str(ROOT / "target/tools/antt"),
            Z3=str(ROOT / "target/tools/z3/bin/z3"),
            CARGO_INCREMENTAL="0",
            CARGO_NET_OFFLINE="true",
            CARGO_BUILD_JOBS="1",
            CARGO_TARGET_DIR=str(scratch / "target"),
            CARGO_BUILD_BUILD_DIR=str(scratch / "target"),
            XDG_CACHE_HOME=str(scratch / "cache"),
        )
        project = scratch / "project"
        project.mkdir()
        original = Path.cwd()
        try:
            os.chdir(project)
            standalone()
            bridge()
            workspace()
        finally:
            os.chdir(original)
    if FAILURES:
        raise SystemExit(f"{len(FAILURES)} review checks failed")
