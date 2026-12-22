# Provably for VS Code

Check annotated Rust files on save or run **Provably: Check Saved Rust File**. The Problems panel shows the evidence for each result, preconditions, trusted `#[assumes]` clauses and type invariants. An `UnconfirmedCandidate` remains inconclusive. Only a compiled replay can report a `ConcreteCounterexample`.

This unpublished development extension includes the language client and Python stdio server. It needs Python 3.10+, a matching `cargo-provably` that reports mode and provenance, the pinned Rust compiler adapter and Z3 in the environment launching VS Code. Bootstrap AnTT before choosing strict or hybrid mode. See the [checkout setup and trust guidance](https://github.com/hikionori/provably/blob/feat/antt-verifier/docs/INTEGRATIONS.md) for the matching revision.

Use a trusted local folder on x86-64 Linux. Cargo builds and counterexample replay may execute project code. **Do not trust an unfamiliar workspace to enable this extension.**

* Set `provably.mode` to `fast` for Z3 alone (`SolverVerified`), `strict` for an independently rechecked AnTT proof (`KernelChecked`), or `hybrid` to screen with Z3 before requiring the same kernel proof. The editor defaults to fast. The Rust CLI defaults to strict.
* Existing `provably.backend` settings of `z3` or `antt` still select fast or strict. Clear the old setting before selecting a mode. The extension skips a folder with conflicting settings.
* `provably.workspace` checks the Cargo workspace on each save. It defaults to standalone Rust input.
* Set the machine-only `provably.executable` to the absolute path of your trusted `cargo-provably` binary if VS Code lacks your shell's PATH.
* Reload after changing settings or workspace folders. Save all Rust buffers before a workspace check.

An empty Problems panel alone cannot establish that a reviewed contract was verified. Run the guarded CLI check with the independently reviewed specification before accepting a change.
