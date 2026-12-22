# Review contracts and verify a repair

The integration tools run the same installed `cargo-provably` as the CLI. They read its version 1 JSON report. None of the editor, model or protocol components can establish a proof.

Start in a trusted checkout on x86-64 Linux with Python 3.10 or newer. Cargo can execute build scripts and macros. Counterexample replay executes the compiled program. Keep the toolchain, PATH, verification configuration and sources under review. Isolate untrusted builds from credentials, other work and writable shared caches.

```sh
bash scripts/bootstrap.sh
cargo build --workspace --locked
export PATH="$PWD/target/debug:$PATH"
export ANTT="$PWD/target/tools/antt"
export Z3="$PWD/target/tools/z3/bin/z3"
export PROVABLY_DRIVER="$PWD/driver/target/release/provably-driver"
cargo provably doctor
python3 -I integrations/bridge guard --file samples/valid.rs --mode fast --lock integrations/valid.contracts.json
```

## Choose a verification mode

Specify each policy, target, root, lock and verifier path at most once.
Repeated selectors fail before invoking the verifier. Saved documents must
match the on-disk file. The LSP accepts UTF-8 with an optional byte-order
mark and LF or CRLF line endings. It rejects a bare carriage return because
Rust can treat it as part of a line comment.

The bridge and editor keep **fast** as their default for compatibility. The Rust CLI defaults to **strict**. Set the mode explicitly on `snapshot`, `guard`, `regress`, `lsp` and `mcp` to make the intended assurance clear.

| Mode | Successful provenance | What the verifier checks |
| --- | --- | --- |
| `--mode fast` | `SolverVerified` | Z3 checks entry feasibility and refutes every negated goal. |
| `--mode strict` | `KernelChecked` | Z3 checks feasibility. AnTT proves all goals and its core checker rechecks the proofs. |
| `--mode hybrid` | `KernelChecked` | Z3 additionally screens the goals for failures. Success still requires all the strict checks, even if screening was inconclusive. |

The legacy options `--backend z3` and `--backend antt` select fast and strict respectively. Choose one selector per invocation. New snapshots record both the mode and its backend. Existing records without a mode retain their original meaning. A legacy AnTT record only authorizes strict checks. Switching to hybrid needs a separately reviewed record.

All bridge checks request `--no-cache` and require a current verifier that reports `mode` and `provenance` for every result. The bridge rejects missing or inconsistent evidence, cached results, unexpected artifacts and conflicting exit statuses. Success requires positive obligation counts, verified dependencies, consistent target coverage and a recognized static level. See the [verification model](VERIFICATION_MODEL.md#modes-and-proof-provenance) and [trust model](TRUST_MODEL.md).

## Read the verifier report

The [version 1 JSON Schema](../integrations/schema/verification-v1.schema.json) describes `cargo provably check --format json` output. The report contains one result per checked function, coverage by target and optional timings. Diagnostic locations are one-based Unicode code points. Counterexample values are decimal or Boolean strings, preserving full integer precision even in clients that use floating-point JSON numbers.

Read each result’s `mode`, `backend`, `provenance` and `level` together. Hybrid uses `backend: "antt"` even when screening found a candidate and proof search never ran. `UnconfirmedCandidate` is always `Unknown`. `ConcreteCounterexample` requires `Disproven` and the compiled replay. A successful L2 check covers safety only. Inspect `specification.requires` and explicit `specification.assumes` clauses separately. Both restrict the input domain and appear together in `assumptions`. External callers must satisfy those clauses and applicable type invariants.

When a backend leaves obligations open, `open_goals` gives each function-local zero-based index, reason and compiler span. These are unresolved implications. Only a concrete replay can establish `Disproven`. SARIF uses exclusive end positions when rustc supplies a nonempty source range. A proven result carries its semantic scope in `level`. Successful AnTT export and fresh artifact comparison add `evidence_level: "L5"` and the artifact path for that function. Dependencies checked in the same invocation have separate reports and are not bundled into this certificate.

| Code | Status | What to do |
| --- | --- | --- |
| PV0000 | Proven | Check level, assumptions, selected target and omitted functions. |
| PV0001 | Disproven | Inspect the compiled replay and turn it into a regression test. |
| PV0002 | Unknown | Review the failed obligation. A candidate input alone confirms no Rust failure. |
| PV0003 | Unsupported | Inspect the rejected construct or target selection. |
| PV0004 | Blocked | Resolve the unverified dependency, missing tool or proof mismatch. |
| PV0005 | InternalError | Preserve the input and tool output for investigation. |
| PV0006 | Blocked | Reconcile contradictory input conditions. |

The CLI exits 0 for complete success on the selected targets, 1 for negative or inconclusive results, and 2 when a blocked, unsupported or internal failure occurs. Use `cargo provably explain PV0002` for a code explanation. Argument or process failures can leave stdout empty. Reject missing or malformed reports and never infer success from an empty diagnostic list. Consumers should accept additive metadata and compare the entire emitted specification, including unfamiliar fields. Schema validation checks the shape of a report. It cannot authenticate a proof, verify numerical limits or compare the target and reviewed policy.

## 1. Establish the specification

Write contracts on compilable Rust functions. The implementation can still be incorrect. Create a candidate review record in a new file.

```sh
python3 -I integrations/bridge snapshot --file samples/invalid.rs --mode strict --lock candidate.json
```

A snapshot records declarations even when the implementation fails. It requests `--no-replay`, so candidate inputs stay unconfirmed during review. Cargo may still execute build scripts and macros. Snapshot success means only that a complete specification record was collected. Unsupported or blocked declarations, empty selections, ambiguous identities, incomplete specifications and internal errors prevent snapshotting. Existing files are never overwritten.

Inspect every declaration, including the exact input domain, preconditions, output guarantees, state invariants, termination clauses, explicit assumptions, reachable data layouts and signedness. A safety-only `#[verify]` declaration can be locked at L2. It supplies no functional postcondition. Check that the intended code is selected and inspect all entries in `verification.coverage`, including any omitted unannotated functions. The [example record](../integrations/valid.contracts.json) covers four functions in [valid.rs](../samples/valid.rs). Submit any policy change for independent review. Protect the approved file, verifier, dependencies, build settings and CI rules from changes by the implementer.

For Cargo projects, use `--workspace --root /absolute/project` in place of `--file ...`. The bridge checks the workspace's default Cargo configuration. The pattern applies to snapshot, guard and MCP. Paths in `--file` resolve under the root, which defaults to the working directory. The lock path is relative to the command's working directory. Inputs must resolve inside the root. A change of target or mode requires a separately reviewed record.

A workspace record binds each selected package, target kind and library or binary name to its resolved Cargo features, compiler target triple and pointer width. For example, changing the default feature set or switching an x86-64 workspace to i686 will change the comparison even when every function still passes. Reorderings of feature names or targets do not cause a difference. An older workspace record without the `targets` section requires an independently reviewed migration. Generate a separate candidate on the trusted original revision, review the new metadata and protect the approved record before accepting implementation changes. Standalone records omit the Cargo `targets` section.

## 2. Verify a proposed fix

Give the implementer access to the reviewed specification and ask them to change the implementation. Run the guard before and after edits with the same protected record.

```sh
python3 -I integrations/bridge guard --file samples/invalid.rs --mode strict --lock /review/approved.json
```

Exit 0 requires every reported function to be `Proven` in the reviewed mode and the comparison to be `Unchanged`. Exit 1 means the implementation or comparison failed. Exit 2 indicates an invalid invocation, setup error or uninterpretable result. Check the exit status before trusting any output. On a completed comparison the JSON includes `accepted`, `mode`, `verification.results` and `guard`. A changed comparison contains a unified diff. An unavailable comparison explains which declaration blocked it.

The guard first checks without replay. If the standalone file still matches and the verifier found a candidate, it reruns with the CLI's default scalar replay and compares the declarations again. A blocked caller can still be compared to an existing record when the verifier reports its complete specification. It cannot pass the guard. Workspace guards keep replay off.

For example, changing `result == x + 1` to `result >= x` can make the identity implementation pass. The guard rejects the altered guarantee even when the verifier proves it. It also catches removed and added declarations, changed assumptions and changes to a struct's fields. Verification line numbers and the implementation body are deliberately excluded from the record. The comparison checks the verifier's entire emitted specification, without trying to decide whether two formulas are equivalent. Even a strengthening may require re-review.

For a [logical call](../samples/pure.rs) such as `crate::next(x)`, the lock includes the defining expression and the complete referenced specification in `specification.definitions.next`. The bridge resolves the crate-local key against the caller's exact Cargo target and checks the matching dependency and declaration in the current report. A caller cannot pass the guard if a logical callee is absent, unproven or has a different specification.

**Boundary.** The record is reviewable JSON. It cannot authenticate its own author or establish that the chosen configuration is the intended one. It cannot detect an omitted obligation caused by a verifier bug, a malicious tool or file races. A mutable local lock and an unprotected workflow alone cannot prevent a malicious contributor from changing the policy. Use a protected branch or a separately administered read-only copy. The record omits build scripts, Cargo.lock, arbitrary environment flags, transitive dependency configuration and unannotated function bodies. Review these inputs and tool changes separately. Keep files stable during checks.

## 3. Turn a replay into a regression test

For a standalone file, `regress` requests a test for each confirmed failure. With `--lock`, it checks the file using `--no-replay` first. Only an unchanged specification with a candidate triggers a second check with `--replay`. It compares the declarations again before printing any Rust. Omitting the lock runs standalone verification immediately with the CLI's default scalar replay and no policy comparison.

```sh
python3 -I integrations/bridge regress --file samples/invalid.rs --mode strict --lock /review/approved.json
```

For a Cargo library, copy the **entire** function identity from the reviewed workspace record. For example, this command targets the public function `next` in module `ledger` of the `bank_app` library.

```sh
python3 -I integrations/bridge regress --root /absolute/project --workspace --mode strict \
  --lock /review/workspace.json --function bank-app::lib::bank_app::ledger::next
```

The Cargo command requires a protected workspace lock. It checks the entire workspace without replay and requires a candidate for that exact function. It then asks the verifier to build and run the selected host library with `--replay`. The bridge compares every declaration in the filtered result to the protected record and repeats the full workspace comparison before printing the test. A filtered report cannot approve the workspace. Keep the checkout stable for all three invocations. A malicious build or a race between checks remains outside this protection.

Only a `Disproven` result confirmed by compiled replay can generate a test. The emitter accepts simple ASCII free-function paths. Methods, private Cargo functions, binaries, cross-target replay and aggregate return values are unsupported.

### Reconstruct the arguments

The default standalone replay handles integer and Boolean arguments. Both locked regression commands also support fixed arrays, tuples, unit and an immutable reference to an entire argument. Editor checks and ordinary guards use scalar replay for standalone files and disable replay in Cargo workspaces.

Each entry of `replay.arguments` is a typed literal string or an object with exactly one key. Arrays and tuples can nest. Only a top-level argument can use `shared`. For example, this list describes a borrowed array, a pair and unit.

```json
[{"shared": {"array": ["7u8", "13u8"]}}, {"tuple": ["1u8", "-32768i16"]}, {"tuple": []}]
```

The emitter reconstructs the call from those values and supplies the Rust punctuation itself.

```rust
super::adjusted(&[7u8, 13u8], (1u8, -32768i16), ())
```

An empty tuple becomes `()` and a singleton retains its comma, as in `(7u8,)`. The emitter rejects unknown constructors, extra keys, nested references, mutable references, inconsistent array element types and out-of-range literals. Exact integer checks include the boundaries of `i128` and `u128`. No diagnostic text or arbitrary expression becomes Rust code. The result fields `value` and `z3_unique_result` remain scalar, with `value` set to `null` for a panic.

Each array has at most 256 elements. Each argument starts at depth zero. Descending into an array element, tuple field or shared reference adds one level, up to a maximum depth of 16. The emitter counts all scalars, arrays, tuples and references across a call and rejects more than 1,024 nodes. The JSON Schema checks the constructor shapes and depth. Consumers generating code must also enforce the combined budget, element types and numeric ranges.

### Read the generated assertion

When the contract determines a single valid output for the replayed arguments, the verifier can supply `replay.z3_unique_result`. The emitter uses `assert_eq!` for this value. For example, a contract requiring `result == x + 1` for `x == 7` on a `u8` function yields

```rust
assert_eq!(::bank_app::ledger::next(7u8), 8u8);
```

To establish uniqueness, the verifier binds the concrete inputs and creates a fresh result of the declared machine type. It asks Z3 for a result satisfying the input assumptions and every defined postcondition, then checks feasibility and rules out a distinct result. It uses no implementation path facts. Undefined postconditions cannot establish a wrong return value. This optional diagnostic uses Z3 even when the selected proof backend is AnTT. It supplies no kernel proof.

If the output is ambiguous, impossible, unchecked or unavailable, the emitter only requires normal execution for a panic or excludes a specific wrong return value with `assert_ne!`. Other wrong results may still pass these fallback tests. Review each snippet and keep the guard as the acceptance criterion.

Add the standalone snippets as child tests of their original module. Put the Cargo snippet in `tests/regressions.rs` in the selected library package. Run `CARGO_PROFILE_TEST_OVERFLOW_CHECKS=true cargo test --locked --test regressions` there, confirm the original failure and test the repair. Finally, rerun the full guard. Keep standalone verifier inputs separate from test modules when the standalone frontend cannot parse the test harness.

## Editor support

Run the stdio language server directly or configure a client to launch this command in the trusted project.

```sh
python3 -I /absolute/provably/integrations/bridge lsp --root /absolute/project --mode fast
```

By default the server treats each saved Rust document as a standalone input. Add `--workspace` for Cargo modules and workspace checks. It accepts local file URIs inside the selected root, synchronizes full text and checks the on-disk document on save. Changes clear previous diagnostics. Checks reject buffers that differ from disk. Diagnostics use versioned UTF-16 ranges, stable verifier codes, statuses, visible assumptions, type invariants and candidate or replayed inputs. A workspace check updates all open Rust documents with their own source locations and versions. The active document also summarizes problems in other modules. Save every open Rust buffer before checking. Stale versions cannot replace a newer synchronized buffer. The custom request `provably/check` accepts a `textDocument` object with `uri` and optional `version`.

The server serializes requests. A long check can delay subsequent notifications. The default outer timeout is 120 seconds per invocation. Adjust it with `--timeout SECONDS`. Compiler or solver processes with their own process groups can outlive the outer timeout. Use separate process isolation and resource limits for untrusted projects.

To try the unpublished VS Code development extension, install its locked language client and launch a development host.

```sh
npm ci --prefix integrations --ignore-scripts --no-audit --no-fund
code --extensionDevelopmentPath="$PWD/integrations" "$PWD"
```

Open a trusted local folder with Rust files. Save a document or run **Provably: Check Saved Rust File**, then inspect **Problems**. Informational diagnostics show each success with the mode, evidence, level, preconditions and any trusted `#[assumes]` clauses. A replay diagnostic includes the observed return or panic. Each diagnostic carries `data.mode` and `data.provenance` when the verifier supplied a result.

Set `provably.workspace` for Cargo projects and `provably.mode` to `fast`, `strict` or `hybrid`. The legacy `provably.backend` setting still works by itself. Clear it before setting a mode. The extension skips folders with both settings selected. Reload after configuration or workspace-folder changes. If the editor launches with a different PATH, configure the machine-only setting `provably.executable` with the absolute path of the trusted `cargo-provably` binary. Other LSP clients can pass `--verifier /absolute/path/to/cargo-provably`. The extension does not run in untrusted workspaces. Use the guarded acceptance check for formal signoff.

### Build a local VSIX

Use Node 22 or newer, npm and Python 3.10+. The build tools have a separate lockfile. These commands install the packaging tools, produce a Linux x86-64 development archive and compare two independent clean builds.

```sh
npm ci --prefix integrations/packaging --ignore-scripts --no-audit --no-fund
python3 -I integrations/packaging/build.py --check
```

The output is `target/provably-dev-0.1.0-linux-x64.vsix`. Use **Extensions → Install from VSIX** for local installation. The build uses esbuild and the official VS Code extension manager to package the JavaScript client, Python bridge and license notices. It excludes the Rust compiler, verification tools, test files and packaging dependencies. It performs no signing or publishing.

The archive builder normalizes the timezone, permissions and modification time. Its default `SOURCE_DATE_EPOCH` is `1704067200`. Pin the same inputs, Node, npm and epoch for comparisons across machines. Two equal local builds only demonstrate repeatability in that environment.

An optional extension-host test requires the unpacked Linux VS Code distribution, Xvfb, xauth and the same tool environment as the verifier. It installs the archive into an isolated profile and runs the extension in a private virtual display. Its temporary workspace contains only the supplied demonstration code. The test grants trust to this scratch workspace for that process. It verifies two replay diagnostics, edits the test file and checks the saved result.

```sh
python3 -I integrations/packaging/smoke.py /path/to/VSCode-linux-x64 target/provably-dev-0.1.0-linux-x64.vsix
```

## MCP and agent skills

A stdio server binds to one target, mode and reviewed record at startup. Set the host's command to `python3` and use an argument list like this one. Provide the same tool environment as the CLI.

```json
[
  "-I", "/absolute/provably/integrations/bridge", "mcp",
  "--root", "/absolute/project", "--workspace",
  "--lock", "/review/approved.json", "--mode", "strict"
]
```

* Read `provably://reviewed/specification` for the startup snapshot. Clients cannot select an arbitrary resource path, executable, mode or lock.
* Call `provably_check` with an empty argument object. Inspect every result’s provenance, assumptions, dependencies and comparison. The server sets `isError` on failure. The accepted flag has the same meaning as in the guard command.
* A standalone target also provides `provably_regressions`, which uses the same locked replay procedure and argument types as `regress`. To expose this tool for one Cargo function, the host must add `"--function", "bank-app::lib::bank_app::ledger::next"` at startup. It executes compiled project code and takes no client-supplied arguments. Clients cannot change the selected function. The ordinary `provably_check` call continues to check the entire workspace without Cargo replay.
* The prompts `provably_repair`, `provably_proof` and `provably_invariant` supply the reviewed record and ask the client to propose a repair, proof step or induction argument. The host handles model interaction and edits. This server has no source-editing tool, remote model or privileged proof path. Review proposed lemmas or invariants separately if they change the baseline. Recheck every proposal through the ordinary verifier.

The bridge uses the Python standard library and newline-delimited JSON-RPC. Connecting an AI client can disclose source details, diagnostics and review records to that client. Review its data-handling policy first.

Install the [Codex skill](../integrations/skills/codex/provably/SKILL.md) in the relevant `.agents/skills/provably/` directory or the [Claude Code skill](../integrations/skills/claude/provably/SKILL.md) in `.claude/skills/provably/`. Keep the file name `SKILL.md`. Both skills make verification failure and specification drift separate review outcomes.

## Continuous integration

[Verify Provably](../.github/workflows/verify.yml) runs when pull requests are ready for review and on manual dispatches. Draft updates skip the verification job. It uses a pinned checkout with read-only repository permission, no persisted credentials and no shared build or proof cache. It bootstraps the tools, checks the sample baseline, inspects SARIF, runs the workspace, compiler adapter and integration tests, and compares two local VSIX builds without uploading them. Pull requests use the baseline from the base commit. The original repository commit predates the baseline. For that commit alone, the workflow checks the candidate file against a pinned digest and emits a warning requiring independent human review. A manual dispatch uses the selected commit.

Protect this workflow and baseline with required independent reviews. A legitimate change of policy needs a separate maintainer decision. For an existing project, replace the example file and lock with the reviewed target and use an independently pinned verifier. Never expose deployment credentials to untrusted builds.

Run the integration tests locally after tool setup.

```sh
rustup target add i686-unknown-linux-gnu --toolchain nightly-2026-08-15
PROVABLY_INTEGRATION=1 python3 -I -m unittest discover -s integrations/tests -v
npm ci --prefix integrations --ignore-scripts --no-audit --no-fund
node integrations/tests/extension.test.js
node integrations/tests/lsp.test.js
```

Without the environment flag, the Python suite only exercises protocol and error handling with controlled fixtures. The architecture switch subtest requires the i686 standard library. The live tests check all three modes, rejection of contract changes after a successful proof, a Cargo method with a state invariant, standalone and Cargo regression tests before and after a repair, and rejection of a second wrong implementation when a unique result is known. The Node tests cover extension routing with a simulated host and communication with the real language server through VS Code's protocol library.

Run the optional schema compatibility tests with `python3 -I integrations/schema/test_reports.py -v` in an environment with `jsonschema==4.26.0`. They validate all six statuses against Draft 2020-12, including a deliberately failed solver process, an AnTT export, and malformed mutations. The bridge itself does not require the validator package.
