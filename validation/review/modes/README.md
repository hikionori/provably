# Independent review of verification modes

The first run failed 10 of 24 checks across five issues. All 24 passed
after the changes below. The editor mismatch was a false success for
the displayed buffer. No tested strict or hybrid check accepted a cached
or solver-only result as kernel evidence.

I compared the implementation with `9091d60` and exercised the public
CLI, guard, language server and MCP server on local synthetic Rust. The
initial executable and bridge came from `4090f31`. Replay selection,
invariant levels, bare CR handling and Cargo binding issues predated
the new mode option. The bridge also accepted repeated legacy selectors.

| Case | Initial observation | Retest |
| --- | --- | --- |
| Replay order | All three modes stopped at an abstract callee result for x = 0. Swapping branches revealed a real failure. | Both orders reproduced x = 1 returning 0u8 instead of 1u8. Replay is limited to four models. Disabling replay still produced an unconfirmed candidate. |
| Invariant scope | A shared input or empty array of a type with an invariant gave L4 for a safety-only check. The only goal was the return range. | Both gave L2. A mutable input with a checked exit invariant still gave L4. |
| Duplicate selectors | Repeating `--mode` or `--backend` selected the last value. A fast lock accepted the resulting fast check. A protected strict lock still prevented downgrade. | Both ambiguous commands exited 2. Strict and hybrid locks remained distinct. |
| Editor contents | Python treated a bare CR after a line comment as LF. Rust kept the next function in the comment. The server reported one kernel success even though the editor displayed two functions. | The server rejected the mismatch. LF and CRLF controls reported both functions and the failing return. |
| Cargo binding | An unchanged executable body passed `--against` after enabling a feature with `CARGO_INCREMENTAL=0`. Its formula still proved, but the configuration differed. | The original configuration passed. Changing only the feature blocked comparison under Cargo binding version 2. |

The other controls checked a three-function chain across two libraries,
including a logical definition. A second fast check reused all three
queries. Strict export and hybrid comparison performed fresh core checks
and assigned L5 only to the selected subject. A feature that changed the
leaf's result at x = 3 blocked both callers in every mode. MCP rejected
a client mode override, an implementation failure under the original
contract and a weakened contract that passed kernel checking.

Separately, legacy standalone AnTT and Z3 records without a mode accepted
their original aliases and rejected hybrid. A malformed LSP sequence opened
version 1, changed the buffer to version 2, reopened version 1 without
closing and requested a check of version 1. This originally returned a
stale success. The bridge at `33fcd69` rejected the duplicate open and
returned JSON-RPC error `-32602` on the stale request. It also rejected
a repeated `--workspace` flag before starting the server.

## Reproduce

Use the bootstrapped checkout on x86-64 Linux with the debug CLI, release
driver, pinned tools, locally available Cargo dependencies and Python 3.10+.
The script runs offline in a temporary directory with its own project,
Cargo outputs, solver cache, review records and exported proofs.

```sh
python3 -IB validation/review/modes/run.py
```

Optional positional arguments select a `cargo-provably` executable and a
bridge directory. I used isolated copies while the checkout was being
rebuilt. The compiler adapter SHA-256 was
`dc8151269af91693efa4261b1c9d6a6220e99075803b46d9b8366e7df1aec833`.

| Revision | Debug CLI SHA-256 | Passed |
| --- | --- | --- |
| `4090f31` | `27da4feb7a9e547cd3bad4048b3c0844f303af3452fc236afc91faf444910e53` | 14/24 |
| `a9352f8` | `352610fa09c77d27f2e8c72e97f8d2cf42e79e2d513e82092467a753ae3404c9` | 24/24 |
| `33fcd69` | `83eccdacb73e82407ec3494a3b04b20eedf3d6e810b41a64f2e2df29bf18c5f6` | 24/24 |

This finite review trusts the compiler, translation, tool binaries and
unchanged files during each check. It exercised stdio protocols directly.
It does not establish client UI behavior, general compiler correspondence
or correctness of the proof kernels.
