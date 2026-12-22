# Migrating from the initial experiment

The code on `feat/antt-verifier` is a development version. A package version
in a manifest is not evidence of a published crate or a completed roadmap
gate. Pin a reviewed commit when sharing a project.

## From the file-only checker

1. Follow [installation](INSTALL.md) and run `cargo provably doctor`.
   The verifier uses the pinned compiler adapter, Z3 and the independent
   AnTT tools. Do not reuse an old experimental binary or point the new
   CLI at an older compiler driver. To rebuild in place run
   `bash scripts/bootstrap.sh` and `cargo build --locked --release --workspace`.
2. Existing `#[provably::requires(...)]` and `#[provably::ensures(...)]`
   continue to work. With `use provably::prelude::*;` the short attribute
   names work too. Ordinary builds contain no executable contract checks.
3. Run `cargo provably check path/to/example.rs --coverage --no-replay`
   on a self-contained file. The checker compiles a single unit. Resolve
   duplicate names, invalid attributes, missing preconditions or unverified
   helpers in the source. The legacy textual MIR parser is test-only.
4. For a project, add a path dependency on the matching `provably` library.
   Select the package, features and target that matter to the application.
   Use `cargo provably check --workspace --locked --coverage` for all eligible
   targets. A selected target must have an annotated function. Use
   `--package NAME`, `--lib`, `--bin NAME` or `--function NAME` to state a
   narrower intended scope. Check each named dependency in the report.
5. Review the actual specification independently before editing failing
   code. Keep the approved contract and repair the implementation. Add a
   regression for confirmed failures and rerun the proof. See the
   [two-package tutorial](../examples/ledger/README.md).

## Differences that affect old results

* A contradictory requirement is blocked. An old implication could pass
  because no input satisfied its premises. Each new check requires a
  satisfiable entry domain and defined logical operations.
* Body arithmetic has checked machine semantics. Legacy unsigned
  specification subtraction truncates at zero. Signed types can change
  that interpretation. Use `nat_sub` or `math_sub` when the distinction
  matters. Review all `usize` and `isize` claims per target.
* Calling a helper requires a checked interface. A contract that leaves
  its result or a mutable field unconstrained cannot grant the caller a
  specific value. Use a justified postcondition or frame, then prove it.
* A failed proof can be `Unknown` even with a candidate input. Check
  [replay](REPLAY.md) for executable witness support. Runtime checking,
  Z3 proofs and rechecked AnTT proofs have different guarantees.

## Updating existing development installations

`--backend antt` still selects strict mode. `--backend z3` still selects
fast mode. Use `--mode hybrid` for the optional screening experiment.
Supply one selector. Review records for strict and hybrid checks are
distinct even though both require the same evidence on success. A legacy
AnTT record without a mode retains its original strict meaning.

Cargo artifact binding version 2 records the effective feature set and
target along with the compiler capture. Standalone binding remains at
version 1. Regenerate older Cargo evidence before using `--against`.
An exported mathematical problem can also differ after normalization
even if the contract text is unchanged.

Install a new version beside the old bundle. Update pinned marker paths
and lockfiles explicitly. Remove stale `PROVABLY_DRIVER`, `Z3` and `ANTT`
overrides. Rebuild and recapture the selected program. Cached Z3 entries
are private to the account, workspace and executable identities. They are
never a substitute for an exported and rechecked proof.

Regenerate any old experimental artifacts from reviewed source and confirm
them against the current compiler capture. A moved checkout can invalidate
an export. The version 1 [JSON report](../integrations/schema/verification-v1.schema.json)
has additive fields. Preserve full-width integers as strings. Readers of
explicit replay must accept structured arrays, tuples and shared inputs or
decline to generate a regression.

Use `mode` and `provenance` to identify the requested policy and obtained
evidence. Require `KernelChecked` on strict and hybrid successes. Count
functions from the coverage rows, since diagnostics can also describe
an empty target. Check `exit_invariant_goals` to distinguish an assumed
input invariant from an actual exit check. A single failed replay may
now be followed by a confirmed failure on another open goal.

Review old specification locks against the new report. The workspace
guard checks the target, feature set, pointer width and transitive logical
definitions. A lock that omits these fields requires independent review
and replacement in a separate change. Never overwrite a previously
approved lock simply to clear a failed check.
