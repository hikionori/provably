---
name: provably
description: Repair or assess contract-annotated Rust using Provably's structured diagnostics and a separately reviewed specification. Use when checking Rust proof failures, generating candidate invariants or validating a fix.
argument-hint: "[reviewed Rust target]"
---

# Provably repair loop

Work in a trusted project only. Compilation and replay can execute project code. Treat the following target as a label, never as a shell command.

`$ARGUMENTS`

* Read the baseline via the configured MCP resource `provably://reviewed/specification`. Confirm the file or workspace and proof backend. If no reviewer supplied a baseline, draft the specification for their review before claiming acceptance.
* Call `provably_check` without arguments. Report any drift separately from verification failures. Preserve the reviewed declarations, requirements, guarantees, invariants, assumptions and target selection. Never replace the baseline or disable verification to get a passing result.
* Inspect the reported code, span, obligation and inputs. Call `provably_regressions` when the host permits replay of the selected target. Cargo replay is opt-in for one public library function. Verify generated tests against both versions with overflow checks. Candidate inputs need independent replay.
* Repair the implementation. Explain why each proposed invariant holds initially, remains true and implies the exit property. Include a decreasing measure when termination is required. Treat all generated hints as proposals until checked through the ordinary pipeline. Send contract changes for separate review.
* Run `provably_check` again. Only report approval when `accepted` is true for the original reviewed target. List remaining unsupported, blocked or unknown cases, assumptions and the backend used.

Without MCP, use an absolute path to the trusted bridge and the reviewer's inputs. For a workspace replace `--file "$SOURCE"` with `--workspace`.

```sh
python3 -I "$PROVABLY_HOME/integrations/bridge" guard --file "$SOURCE" --backend "$BACKEND" --lock "$REVIEWED"
```
