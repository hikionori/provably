# Changelog

## Unreleased · experimental verifier

The Cargo manifests carry a development version. This entry records work
on `feat/antt-verifier`. No package, editor extension or release has been
published. See [migration](docs/MIGRATION.md) and [current limits](docs/LIMITATIONS.md).

### From the original file checker

- Capture typed MIR, contracts and compiler identities through a pinned
  adapter. Analyze supported local files, Cargo libraries and binaries,
  workspace calls and selected concrete instances.
- Check machine arithmetic, path safety, postconditions, dependency
  contracts, state invariants and induction for the
  [documented subset](docs/SUPPORTED_RUST.md). Block contradictory entries
  and callers with failed dependencies.
- Produce human, JSON and SARIF results, per-target coverage, replayed
  counterexamples where possible and recheckable AnTT evidence. Provide
  local LSP, MCP, VS Code and review tools.
- Install a versioned local bundle with a pinned compiler adapter, AnTT,
  Z3 and a copy of the marker library. Use the
  [quickstart](QUICKSTART.md) for a new project.

### Stabilization since the frozen soundness review

- Keep strict AnTT verification as the default. Add `--mode fast` for
  solver-only evidence and `--mode hybrid` for solver screening followed
  by mandatory AnTT proofs on success. Preserve the previous backend flags.
- Normalize mathematical goals after the executor has emitted safety
  checks. Add checked conditional proofs and signed product bounds.
  Recognize specific refusal diagnostics from the pinned AnTT build.
  Preserve unexpected kernel and tool failures.
- On eligible failures, continue to another open goal after an inconclusive
  replay, subject to the [witness budget](docs/REPLAY.md). Explain expected
  and observed values, expose premises with `--verbose` and record
  generated paths and normalized problems with `--format json --trace`.
- Report proof provenance separately from the property level. Count
  checked exit invariant obligations. Exclude target-level diagnostics
  from SARIF checked-function totals.
- Bind Cargo proof comparison to the effective feature set and target,
  isolate replay build directories and serialize local cache writes with
  cleanup. Reject ambiguous mode selectors and stale editor requests.
- Check compiler and solver behavior during bootstrap and diagnosis.
  Test a valid proof and a deliberately failing compiled example in doctor.
  Expose process counts and phase timings with `--timings`.
- Preserve the [original audit](docs/SOUNDNESS_AUDIT.md) separately.
  Add independent [correspondence checks](validation/correspondence/README.md),
  [real project measurements](docs/REAL_WORLD_EVALUATION.md) and
  [mode comparisons](docs/BENCHMARKS.md).

### Compatibility

Rebuild the compiler adapter with the CLI. Regenerate Cargo proof bundles
from reviewed source for the new binding. Review any changes to normalized
formulas and stored proof indices. Update clients to read mode and provenance,
and review new hybrid records separately. Existing Rust contract syntax
keeps its arithmetic interpretation.
