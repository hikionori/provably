# Installation, compiler and measurement review

Reviewed the changes from `9091d60` through `4090f31` on Linux x86-64
with Python 3.12.14 and `nightly-2026-08-15`. Rustc and Cargo matched
the [compiler pins](../../../scripts/compiler-pins). Z3 4.15.4 and the
two AnTT executables matched the measurement build used during review.
The [new measurements](../../real_world/results/environment.json) record
their own hashes following a fresh build.

| Local check | Executable SHA-256 |
| --- | --- |
| Release CLI at `94ac9c8` | `0329c00e029cbd5c0fbd3d0d8180ff06c66d512421bea91c0ead78c7b0619a4b` |
| Debug CLI at `9cf4c77` for dispatch | `27da4feb7a9e547cd3bad4048b3c0844f303af3452fc236afc91faf444910e53` |
| Release compiler adapter | `dc8151269af91693efa4261b1c9d6a6220e99075803b46d9b8366e7df1aec833` |
| Debug CLI with `73e160a` for SARIF retest | `352610fa09c77d27f2e8c72e97f8d2cf42e79e2d513e82092467a753ae3404c9` |

## Cargo can report enabled overflow checks and compile without them

The original AnTT build guard checked only Cargo's profile booleans.
I reproduced a mismatch with a one-file package using the same release
settings as `antt-appendvec`. Run from the checkout in Bash.

```bash
(
  export PROVABLY_OFFLINE=1
  source scripts/bootstrap-env.sh
  cd "$(mktemp -d)"
  export CARGO_HOME="$PWD/home"
  mkdir src .cargo home
  printf 'fn main() {}\n' > src/main.rs
  printf '%s\n' '[workspace]' '[package]' 'name="profile-probe"' \
    'version="0.1.0"' 'edition="2024"' > Cargo.toml
  printf '%s\n' '[unstable]' 'profile-rustflags=true' \
    '[profile.release.package.profile-probe]' \
    'rustflags=["-Coverflow-checks=no"]' > .cargo/config.toml
  export CARGO_PROFILE_RELEASE_OPT_LEVEL=1 CARGO_PROFILE_RELEASE_LTO=false
  export CARGO_PROFILE_RELEASE_CODEGEN_UNITS=64
  args=(--release --config 'profile.release.overflow-checks=true'
        --config 'profile.release.package.profile-probe.debug-assertions=true')
  pinned_cargo build "${args[@]}" -Z unstable-options --unit-graph
  pinned_cargo rustc -v "${args[@]}" -- --print cfg |
    grep -E '^(overflow_checks|debug_assertions)$'
)
```

The graph showed both booleans true and the extra `rustflags` entry.
The compiler printed only `debug_assertions`. This matters for the
independent checker's arithmetic assumptions. The probe used an isolated
dummy package. After `f6ff710`, the same configuration stopped before
compilation with Cargo exit 101 and a `profile-rustflags` diagnostic.
`bash validation/install/compiler.sh` passed.

## Cargo dispatch and reported CLI digests

The original real-world runner hashed the CLI on `PATH` and invoked
`cargo provably`. To distinguish these, use two trusted CLI builds with
different help text. I used the debug build with `--verbose` and the
release build without it.

```bash
(
  export CARGO_HOME="$(mktemp -d)" CARGO_NET_OFFLINE=true
  export RUSTUP_TOOLCHAIN=nightly-2026-08-15 PATH="$PWD/target/release:$PATH"
  mkdir "$CARGO_HOME/bin"
  ln -s "$PWD/target/debug/cargo-provably" "$CARGO_HOME/bin/cargo-provably"
  command -v cargo-provably
  cargo --list -v | grep provably
  cargo provably --help | sha256sum
  "$CARGO_HOME/bin/cargo-provably" --help | sha256sum
  cargo-provably --help | sha256sum
)
```

Both listings named the release binary. The first two help digests
matched (`b360ff5b…`). The third differed (`1d2cfc9a…`). Direct dispatch
of the hashed absolute path removes this ambiguity. The observation
does not establish that any historical command used the wrong CLI.

## Independent temporary builds

The pinned Cargo accepts a separate directory for intermediates.
In the review snapshot, the two measurement runners and Cargo replay
chose temporary target directories but inherited `build.build-dir`.
This can reuse previous dependencies during a first-build trial.

```bash
(
  export RUSTUP_TOOLCHAIN=nightly-2026-08-15 CARGO_NET_OFFLINE=true
  cd "$(mktemp -d)"
  export CARGO_HOME="$PWD/home" CARGO_BUILD_BUILD_DIR="$PWD/intermediates"
  mkdir src home
  printf 'pub fn identity(x:u8)->u8 {x}\n' > src/lib.rs
  printf '%s\n' '[workspace]' '[package]' 'name="selection"' \
    'version="0.1.0"' 'edition="2024"' > Cargo.toml
  cargo generate-lockfile --offline
  for name in one two three four; do
    export CARGO_TARGET_DIR="$PWD/$name"
    if [[ $name == three || $name == four ]]; then
      export CARGO_BUILD_BUILD_DIR="$CARGO_TARGET_DIR"
    fi
    cargo check --offline --locked --lib --message-format=json
  done
  CARGO_BUILD_BUILD_DIR="$PWD/intermediates" cargo build --offline --locked \
    --lib --target-dir "$PWD/replay" --message-format=json
)
```

The four library artifacts reported `fresh` values of false, true,
false and false. The final build reported a library under `replay` and
metadata under `intermediates`. The replay path checks all artifact
filenames and rejects that combination, leaving a candidate unconfirmed.

## Counts and replay

* In a temporary dependency-free Cargo library with only
  `pub fn identity(x: u8) -> u8 { x }`, run
  `cargo provably check --mode fast --no-cache --no-replay --coverage --format sarif`.
  The target diagnostic was PV0003. The review build counted the diagnostic
  as one checked function in `runs[0].properties.checked`, while the target
  coverage and the human and JSON reports correctly showed zero. With
  `73e160a`, both this case and `--function absent` reported zero checked
  and zero proven. A valid standalone proof reported one of each.
* Conflicting application flags `RUSTFLAGS=-Coverflow-checks=no` and
  `RUSTFLAGS=-Zmir-opt-level=2` each stopped compiler capture. In a
  library and binary package, `--function identity` limited the coverage
  rows to the library even though the adapter captured both targets.
* I ran the following standalone file in strict, fast and hybrid modes
  with `--jobs 1 --trace --format json --coverage --no-cache`, once with
  and once without `--timings`. Every non-timing field matched within
  each pair. Each run proved `step`, observed `0u8` for `boundary(255)`
  and caught a panic for `overflow(255)`. The measured runs each counted
  eight goal emissions and two replay executions. An untimed strict
  `--function step --export` passed a timed strict `--against` check.

```rust
#[requires(n < 255)] #[ensures(result == n + 1)] pub fn step(n:u8)->u8 {n + 1}
#[ensures(result == n)] pub fn boundary(n:u8)->u8 {if n == 255 {0} else {n}}
#[ensures(result > n)] pub fn overflow(n:u8)->u8 {n + 1}
```

I checked all seven archives against their hashes and scanned the selected
regions for function definitions. All 154 locations matched. I inspected
the 17 proven definitions and recounted the saved tables. The source
rows give 49 lowered functions, 9 safety proofs and 17 functional
proofs from 33 attempts. The latter have 110 recorded goals, 15 L3 and
2 L4 results. The 72 command rows give 127 native tests in each main
pass and a median first success of 5,080,089 microseconds. The six
historical benchmark files each have 21 measurements. Their 11th
and 20th sorted samples match the saved medians and p95s. The nine tests
in `python3 -IB validation/performance/test_study.py` passed. I did not
compile the upstream crates, rebuild AnTT or rerun the full benchmark
matrix as part of this review.

## Follow-up

The coordinator updated the real-world runner to invoke the hashed CLI
by absolute path. Commit `68e6e3c` sets a private intermediate directory
for Cargo replay and the mode study. The real-world runner also sets
both directories. These changes cover the specific local observations.
They still assume the Cargo configuration, compiler and filesystem are
trusted and remain stable during verification.
