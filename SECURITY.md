# Security and incorrect verification results

Provably is an experimental verifier. There is no supported stable release,
response-time commitment or safety certification. The active work is on
`feat/antt-verifier`. Record the full commit and tool versions when
reporting a problem.

## Report privately

Treat a suspected false proof, missing check, assurance downgrade or
execution of unintended code as a high priority. Stop relying on affected
results and retain the original inputs. Use GitHub's private **Report a
vulnerability** option for this repository when enabled. Otherwise, request
a private channel from the repository owner without disclosing sensitive
details. Avoid public reproducers until the maintainer has reviewed the risk.
Remove secrets, proprietary code, personal information and machine-specific
paths from reports before sharing them.

Include as much of the following as you can safely provide.

- A minimal Rust example with the unchanged specification and dependencies.
- The exact command, exit status, selection, target, features, build profile,
  cache setting and verification mode.
- The commit, `rustc -vV`, `cargo -vV`, `cargo provably doctor` and the
  hashes of the tools in use, where safe to collect.
- The JSON report including coverage, assumptions, dependency results and
  provenance. Include a trace or saved proof only after reviewing its
  contents for sensitive source and path information.
- For a suspected false proof, a concrete input satisfying the preconditions
  and type invariants, expected behavior, actual compiled return or panic,
  and a small trusted Rust test reproducing the difference. Preserve any
  original evidence before testing again with `--no-cache`.

A concrete contradiction warrants investigation even when both engines
agree. An open proof without a counterexample generally indicates a
limitation or an incomplete specification. See [result semantics](docs/VERIFICATION_MODEL.md)
for the distinction.

## Running and reviewing checks

A project build can execute build scripts and procedural macros. Standalone
replay can execute Rust by default. Cargo replay is opt-in. `--no-replay`
disables the witness harness only. Treat the CLI, proof tools, editor bridge,
extensions and project under review as executable code. Use isolated,
credential-free environments for untrusted projects and avoid exposing
private source or traces through external logs.

Use the pinned tools with the required overflow checks. Keep the workspace
and proof inputs stable for the duration of a check. Use private,
user-owned install and cache directories. Manifests and content hashes help
detect drift but cannot establish authenticity against a compromised account.
Do not rely on an untrusted artifact or cache as a certificate.

Protect the reviewed specification, workflow and verifier independently
of the proposed changes. The [guard](docs/INTEGRATIONS.md) can detect
contract drift only when the reference and enforcement code are trusted.
Recheck any affected proposals under the original contracts before accepting
a fix. Consult the [trust boundary](docs/TRUST_MODEL.md) and [known
limitations](docs/LIMITATIONS.md).
