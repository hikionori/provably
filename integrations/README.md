# Provably for VS Code

Check annotated Rust files on save with the local Provably command. **Provably: Check Saved Rust File** also runs a check. The Problems panel shows proof failures, candidacy or replay of counterexamples, and declared assumptions.

This unpublished development extension includes the language client and Python stdio server. It needs Python 3.10+, `cargo-provably`, the pinned Rust compiler adapter and Z3 in the environment launching VS Code. Select AnTT only after bootstrapping that backend. Use the [checkout setup and trust guidance](https://github.com/hikionori/provably/blob/feat/antt-verifier/docs/INTEGRATIONS.md) for the matching revision.

Use a trusted local folder on x86-64 Linux. Cargo builds and counterexample replay may execute project code. **Do not trust an unfamiliar workspace to enable this extension.**

* `provably.backend` selects `z3` (default) or `antt`.
* `provably.workspace` checks the Cargo workspace on each save. It defaults to standalone Rust input.
* Set the machine-only `provably.executable` to the absolute path of your trusted `cargo-provably` binary if VS Code lacks your shell's PATH.
* Reload after changing settings or workspace folders. Save all Rust buffers before a workspace check.

An empty Problems panel alone cannot establish that a reviewed contract was verified. Run the guarded CLI check with the independently reviewed specification before accepting a change.
