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
python3 -I integrations/bridge guard --file samples/valid.rs --lock integrations/valid.contracts.json
```

The bridge defaults to **Z3**. Pass `--backend antt` to request AnTT and the core recheck instead. The backend is part of the baseline. All bridge checks request `--no-cache`. The bridge rejects a successful result with missing obligations, inconsistent coverage, an unexpected backend, cached status, an unknown schema or a conflicting exit status. The [trust model](TRUST_MODEL.md) applies to both.

## 1. Establish the specification

Write contracts on compilable Rust functions. The implementation can still be incorrect. Create a candidate review record in a new file.

```sh
python3 -I integrations/bridge snapshot --file samples/invalid.rs --lock candidate.json
```

A snapshot can contain declarations from a `Disproven` or `Unknown` run. Snapshot success means only that a complete specification record was collected. Unsupported or blocked declarations, empty selections, ambiguous identities, incomplete specifications and internal errors prevent snapshotting. Existing files are never overwritten.

Inspect every declaration, including the exact input domain, preconditions, output guarantees, state invariants, termination clauses, explicit assumptions, reachable data layouts and signedness. A safety-only `#[verify]` declaration can be locked at L2. It supplies no functional postcondition. Check that the intended code is selected and inspect all entries in `verification.coverage`, including any omitted unannotated functions. The [example record](../integrations/valid.contracts.json) covers four functions in [valid.rs](../samples/valid.rs). Submit any policy change for independent review. Protect the approved file, verifier, dependencies, build settings and CI rules from changes by the implementer.

For Cargo projects, use `--workspace --root /absolute/project` in place of `--file ...`. The bridge checks the workspace's default Cargo configuration. The pattern applies to snapshot, guard and MCP. Paths in `--file` resolve under the root, which defaults to the working directory. The lock path is relative to the command's working directory. Inputs must resolve inside the root. A change of target or backend requires a separately reviewed record.

## 2. Verify a proposed fix

Give the implementer access to the reviewed specification and ask them to change the implementation. Run the guard before and after edits with the same protected record.

```sh
python3 -I integrations/bridge guard --file samples/invalid.rs --lock /review/approved.json
```

Exit 0 requires every reported function to be `Proven` and the comparison to be `Unchanged`. Exit 1 means the implementation or comparison failed. Exit 2 indicates an invalid invocation, setup error or uninterpretable result. Check the exit status before trusting any output. On a completed comparison the JSON includes `accepted`, `verification.results` and `guard`. A changed comparison contains a unified diff. An unavailable comparison explains which declaration blocked it.

For example, changing `result == x + 1` to `result >= x` can make the identity implementation pass. The guard rejects the altered guarantee even when Z3 proves it. It also catches removed and added declarations, changed assumptions and changes to a struct's fields. Verification line numbers and the implementation body are deliberately excluded from the record. The comparison checks the verifier's entire emitted specification, without trying to decide whether two formulas are equivalent. Even a strengthening may require re-review.

**Boundary.** The record is reviewable JSON. It cannot authenticate its own author or establish that the chosen configuration is the intended one. It cannot detect an omitted obligation caused by a verifier bug, a malicious tool or file races. A mutable local lock and an unprotected workflow alone cannot prevent a malicious contributor from changing the policy. Use a protected branch or a separately administered read-only copy. Review Cargo features, target selection, dependencies and tool changes separately. Keep files stable during checks.

## 3. Turn a replay into a regression test

```sh
python3 -I integrations/bridge regress --file samples/invalid.rs > regressions.rs
```

Inspect the Rust snippets before adding them as child tests of the original module in a Cargo project. Run with overflow checks, confirm the original failure, then check the repaired implementation and repeat the full guard. Keep standalone verifier inputs separate from test modules when the standalone frontend cannot parse the test harness.

Only a `Disproven` result with a concrete compiled replay can generate a test. The emitter accepts simple ASCII free-function names and typed integer or boolean literals. It preserves full-width `i128` and `u128` values and rejects out-of-range input. It never inserts solver diagnostics as source text. A panic test requires normal execution. A wrong-value test excludes the specific observed bad output for that input. Other wrong outputs can still pass that test. Candidate-only models, aggregate replays, methods and workspace test generation are outside this interface.

## Editor support

Run the stdio language server directly or configure a client to launch this command in the trusted project.

```sh
python3 -I /absolute/provably/integrations/bridge lsp --root /absolute/project --backend z3
```

By default the server treats each saved Rust document as a standalone input. Add `--workspace` for Cargo modules and workspace checks. It accepts local file URIs inside the selected root, synchronizes full text and checks the on-disk document on save. Changes clear previous diagnostics. Checks reject buffers that differ from disk. Diagnostics use versioned UTF-16 ranges, stable verifier codes, statuses, visible assumptions and candidate or replayed inputs. Workspace mode summarizes issues in other files. The custom request `provably/check` accepts a `textDocument` object with `uri` and optional `version`.

The server serializes requests. A long check can delay subsequent notifications. The default outer timeout is 120 seconds per invocation. Adjust it with `--timeout SECONDS`. Compiler or solver processes with their own process groups can outlive the outer timeout. Use separate process isolation and resource limits for untrusted projects.

To try the unpublished VS Code development extension, install its locked language client and launch a development host.

```sh
npm ci --prefix integrations --ignore-scripts --no-audit --no-fund
code --extensionDevelopmentPath="$PWD/integrations" "$PWD"
```

Open a trusted local folder with Rust files. Save a document or run **Provably: Check Saved Rust File**, then inspect **Problems**. Configure `provably.workspace` for Cargo projects and `provably.backend` for the desired proof backend. Reload after configuration or workspace-folder changes. If the editor launches with a different PATH, configure the machine-only setting `provably.executable` with the absolute path of the trusted `cargo-provably` binary. Other LSP clients can pass `--verifier /absolute/path/to/cargo-provably`. The extension does not run in untrusted workspaces. Use the guarded acceptance check for formal signoff.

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

A stdio server binds to one target, backend and reviewed record at startup. Set the host's command to `python3` and use an argument list like this one. Provide the same tool environment as the CLI.

```json
[
  "-I", "/absolute/provably/integrations/bridge", "mcp",
  "--root", "/absolute/project", "--workspace",
  "--lock", "/review/approved.json", "--backend", "z3"
]
```

* Read `provably://reviewed/specification` for the startup snapshot. Clients cannot select an arbitrary resource path, executable, backend or lock.
* Call `provably_check` with an empty argument object. Inspect the full report, assumptions and comparison. The server sets `isError` on failure. The accepted flag has the same meaning as in the guard command.
* A standalone target also provides `provably_regressions`. It rechecks the file and refuses a changed specification.
* The prompts `provably_repair`, `provably_proof` and `provably_invariant` supply the reviewed record and ask the client to propose a repair, proof step or induction argument. The host handles model interaction and edits. This server has no source-editing tool, remote model or privileged proof path. Review proposed lemmas or invariants separately if they change the baseline. Recheck every proposal through the ordinary verifier.

The bridge uses the Python standard library and newline-delimited JSON-RPC. Connecting an AI client can disclose source details, diagnostics and review records to that client. Review its data-handling policy first.

Install the [Codex skill](../integrations/skills/codex/provably/SKILL.md) in the relevant `.agents/skills/provably/` directory or the [Claude Code skill](../integrations/skills/claude/provably/SKILL.md) in `.claude/skills/provably/`. Keep the file name `SKILL.md`. Both skills make verification failure and specification drift separate review outcomes.

## Continuous integration

[Verify Provably](../.github/workflows/verify.yml) runs when pull requests are ready for review and on manual dispatches. Draft updates skip the verification job. It uses a pinned checkout with read-only repository permission, no persisted credentials and no shared build or proof cache. It bootstraps the tools, checks the sample baseline, inspects SARIF, runs the workspace, compiler adapter and integration tests, and compares two local VSIX builds without uploading them. Pull requests use the baseline from the base commit. The original repository commit predates the baseline. For that commit alone, the workflow checks the candidate file against a pinned digest and emits a warning requiring independent human review. A manual dispatch uses the selected commit.

Protect this workflow and baseline with required independent reviews. A legitimate change of policy needs a separate maintainer decision. For an existing project, replace the example file and lock with the reviewed target and use an independently pinned verifier. Never expose deployment credentials to untrusted builds.

Run the integration tests locally after tool setup.

```sh
PROVABLY_INTEGRATION=1 python3 -I -m unittest discover -s integrations/tests -v
npm ci --prefix integrations --ignore-scripts --no-audit --no-fund
node integrations/tests/extension.test.js
node integrations/tests/lsp.test.js
```

Without the environment flag, the Python suite only exercises protocol and error handling with controlled fixtures. The live tests check both proof backends, rejection of contract changes after a successful proof, a Cargo method with a state invariant, replayed test failures before a repair and passing tests afterward. The Node tests cover extension routing with a simulated host and communication with the real language server through VS Code's protocol library.
