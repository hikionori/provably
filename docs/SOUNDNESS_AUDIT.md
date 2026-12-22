# Soundness evidence

The first review is frozen at [`c8b3c4c`](https://github.com/hikionori/provably/tree/c8b3c4c3c678ba3c37c8094f2a10512e81115521/audit).
Its parent implementation is `9091d60e028cd510697bdc1bfba784790955d727`.
The 22 audit commits add only `audit/`. The separate branch
`audit/independent-soundness-review` points at the same commit. Use the
hash for historical comparisons. Keep new measurements separate.

## What was tested

Investigators started with fresh conversations, wrote synthetic safe Rust
and compared execution with independently computed mathematical results
and state transitions. The coordinator participated in implementation,
rebuilt the pinned subject and replicated findings. All investigators
shared a model family and environment. No external audit took place.

| Primary corpus | Seed | Pairs | Rust comparisons | AnTT on valid bodies | AnTT on incorrect bodies |
| --- | --- | ---: | ---: | --- | --- |
| Unsigned bytes, 25 families | `20260815` | 1,000 | 131,072,000 | 960 Proven, 40 Unknown | 1,000 Disproven |
| Signed expressions, 81 admitted pairs per body | `0x315da7` | 1,024 | 165,888 | 1,024 Proven | 1,012 Disproven, 12 InternalError |

Z3 proved the 2,024 controls and disproved the 2,024 edits. Each wrong
body violated its unchanged specification on at least one input. All
4,036 disproof witnesses matched compiled Rust. Neither path proved an
observed wrong body. The same translator feeds both engines, so they can
miss the same obligation. A finite study gives no general soundness
theorem. See the [original findings](https://github.com/hikionori/provably/blob/c8b3c4c3c678ba3c37c8094f2a10512e81115521/audit/FINDINGS.md),
[15 inventories](https://github.com/hikionori/provably/blob/c8b3c4c3c678ba3c37c8094f2a10512e81115521/audit/evidence/scope.json)
and [trust model](TRUST_MODEL.md).

## Reproduce the original baseline

Use a normal Git clone containing the base commit, x86-64 Linux, Python
3.12, rustup and the [build prerequisites](INSTALL.md). Run from the
repository root. The first checks need only Git and Python.

```bash
git fetch origin refs/heads/audit/independent-soundness-review
pin=c8b3c4c3c678ba3c37c8094f2a10512e81115521
test "$(git rev-parse FETCH_HEAD)" = "$pin" || exit 1
git worktree add --detach ../provably-baseline "$pin"
cd ../provably-baseline
git diff --exit-code 9091d60e028cd510697bdc1bfba784790955d727 HEAD -- . ':(exclude)audit/**'
python3 -I audit/check_pin.py --source-only
python3 -I audit/scorecard.py --check
bash scripts/bootstrap.sh
cargo build --workspace --locked --release
export PATH="$PWD/target/release:$PATH" CARGO_NET_OFFLINE=true
unset ANTT Z3 PROVABLY_DRIVER
python3 -I audit/smoke.py
```

The smoke exercise **expects the original defects**. On an existing
release build it took 19.9 seconds and the largest reported child peak
RSS was 132,992 KiB. The baseline ran with four CPU cores and a 16 GiB
memory limit. These are reference conditions, not measured minima.
The fresh release tree occupied about 1.5 GiB, excluding rustup and Cargo
caches. Budget additional space for those caches and temporary builds.
The two unsigned binary tables use 125 MiB together. The raw signed study
used about 9 MiB. Keep large regenerated data outside the worktree.

For the full matrices run the commands under
[unsigned regeneration and paired checks](https://github.com/hikionori/provably/blob/c8b3c4c3c678ba3c37c8094f2a10512e81115521/audit/evidence/README.md)
and [signed generation and independent parsing](https://github.com/hikionori/provably/blob/c8b3c4c3c678ba3c37c8094f2a10512e81115521/audit/algebra/README.md).
The latter saves all rows and exits 1 for 12 inconclusive outcomes at
the pin. Inspect the table and rerun those rows in isolation. The
[study index](https://github.com/hikionori/provably/blob/c8b3c4c3c678ba3c37c8094f2a10512e81115521/audit/README.md)
links each supplementary runner, including the extra i686 sysroot and
QEMU requirements. Binary hashes can differ across build paths. The
historical evidence includes tool inventories for both builds.
