# Using Provably on seven published Rust projects

**A good starting point is a small numeric helper with an explicit domain.**
For example, both proof backends checked `itoa`’s optimized division by 100
for all inputs from 0 through 9,999. The public formatting path still uses
unsafe code. In this study **17 of 154 source functions** had a functional
proof with attributes alone. All seven projects had at least one such helper.
Every project also had unsupported or blocked functions.

[Source outcomes](../validation/real_world/results/cases.tsv) ·
[Command measurements](../validation/real_world/results/runs.tsv) ·
[Tool and input hashes](../validation/real_world/results/environment.json) ·
[Contracts and selection](../validation/real_world/cohort.py) ·
[Optimized code comparison](../validation/real_world/footprint/README.md)

## How the sample was chosen

We chose a convenience sample from this checkout's locked dependencies.
It includes seven distinct, permissively licensed upstream projects available
in the offline Cargo cache, covering formatting, parsers, ranges, numeric
conversion and string algorithms. The files had to build with the standard
library in isolation or in their own small crate. The sample favors small
libraries and excludes application infrastructure, third-party runtime
dependencies and asynchronous code. The rates describe these files only.

The unit is a handwritten production function or method, including private
helpers, generic templates, unsafe functions and trait implementations.
The list includes **all** such definitions in the regions below. Trait
declarations without bodies, closures, macro-generated implementations,
derives and tests have no separate source row. A closure inside a selected
function can still cause rejection. The [loader](../validation/real_world/prepare.py)
checks SHA-256 before reading a `.crate`, keeps the license notices in the
private copy and checks the expected function count. No upstream source
files are vendored here. All seven archives’ checksums also appear in [Cargo.lock](../Cargo.lock).

| Project and release | Included source under `src/`, inclusive lines | Cargo test subject | License notices |
| --- | --- | --- | --- |
| [anstyle 1.0.15](https://crates.io/crates/anstyle/1.0.15) | `color.rs` 1–643 | Complete library with `std` | [MIT](https://docs.rs/crate/anstyle/1.0.15/source/LICENSE-MIT) or [Apache-2.0](https://docs.rs/crate/anstyle/1.0.15/source/LICENSE-APACHE) |
| [clap_lex 1.1.2](https://crates.io/crates/clap_lex/1.1.2) | `lib.rs` 1–526 | Complete library, including unselected `ext.rs` | [MIT](https://docs.rs/crate/clap_lex/1.1.2/source/LICENSE-MIT) or [Apache-2.0](https://docs.rs/crate/clap_lex/1.1.2/source/LICENSE-APACHE) |
| [itoa 1.0.19](https://crates.io/crates/itoa/1.0.19) | `lib.rs` 1–114, 217–254, 328–472 and `u128_ext.rs` 1–22 | Complete library with default configuration | [MIT](https://docs.rs/crate/itoa/1.0.19/source/LICENSE-MIT) or [Apache-2.0](https://docs.rs/crate/itoa/1.0.19/source/LICENSE-APACHE) |
| [regex-syntax 0.8.12](https://crates.io/crates/regex-syntax/0.8.12) | `utf8.rs` 1–454 | Complete UTF-8 module with `alloc` in a `no_std` wrapper | [MIT](https://docs.rs/crate/regex-syntax/0.8.12/source/LICENSE-MIT) or [Apache-2.0](https://docs.rs/crate/regex-syntax/0.8.12/source/LICENSE-APACHE) |
| [serde_json 1.0.157](https://crates.io/crates/serde_json/1.0.157) | `lexical/exponent.rs` 1–50 | Complete exponent module in a minimal `lexical` wrapper | [MIT](https://docs.rs/crate/serde_json/1.0.157/source/LICENSE-MIT) or [Apache-2.0](https://docs.rs/crate/serde_json/1.0.157/source/LICENSE-APACHE) |
| [strsim 0.11.1](https://crates.io/crates/strsim/0.11.1) | `lib.rs` 1–755 | Complete library | [MIT](https://docs.rs/crate/strsim/0.11.1/source/LICENSE) |
| [utf8parse 0.2.2](https://crates.io/crates/utf8parse/0.2.2) | `lib.rs` 24–92 and `types.rs` 1–100 | Complete library | [MIT](https://docs.rs/crate/utf8parse/0.2.2/source/LICENSE-MIT) or [Apache-2.0](https://docs.rs/crate/utf8parse/0.2.2/source/LICENSE-APACHE) |

All selected modules compile as complete files. The ranges control marker
placement. A generated manifest preserves package name, version and edition
and omits optional and development dependencies, examples, benchmarks and
build scripts. The two wrappers are study scaffolding. These runs make no
claims about other modules, configurations or any entire published crate.
The package archives retain the full notices listed above.

## What passed

**Unmodified Rust.** Each temporary crate has a control run without
a Provably dependency or annotations in its source. Rust tests pass. A Cargo
verification request reports PV0003 and exits 2 for each unannotated target,
with zero checked functions. That is seven target-level errors, separate
from the 154 function results below.

**Safety markers.** We add a path dependency and a single
`#[provably::verify]` per function. The same compiler adapter used by the
CLI makes an independent Cargo capture with checked arithmetic and
`-Zmir-opt-level=0`. A function counts as *lowered* if all of its marked
compiler bodies have no extraction error. Later stages can still reject
its types, return value, calls or expressions. The adapter lowered 49/154 (31.8%).
Nine of those had L2 safety proofs, 5.8% of all functions.

**Functional contracts.** After inspecting the marker diagnostics, we wrote
postconditions for 33 functions across all seven projects. We targeted
helpers with clear input/output behavior, aggregate returns and several
hard cases such as enum casts, external traits and callers of unmodeled
methods. We retained the other 121 safety markers. Removing all added
attributes reproduces the original source exactly. No proof uses
`#[assumes]`. The two backends agreed on the original bodies. Across the
17 proven contracts, each backend discharged 110 obligations. Fifteen proofs were
L3 and two were L4, the checks of `into_ansi` and `is_ascii` with their
local dependencies.

The three failure counts in each cell give Unsupported, Blocked and
Unknown in that order. Both passes use the same source denominator.

| Project | Inspected | Lowered | Safety proofs | Safety failures | Functional attempts | Functional proofs | Failures after contracts |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| anstyle | 53 | 22 | 5 | 35 / 13 / 0 | 11 | 7 | 33 / 13 / 0 |
| clap_lex | 34 | 11 | 0 | 26 / 8 / 0 | 3 | 1 | 26 / 7 / 0 |
| itoa | 10 | 2 | 0 | 9 / 1 / 0 | 3 | 1 | 8 / 1 / 0 |
| regex-syntax | 21 | 8 | 3 | 15 / 3 / 0 | 8 | 5 | 13 / 3 / 0 |
| serde_json | 3 | 3 | 1 | 0 / 2 / 0 | 3 | 1 | 0 / 2 / 0 |
| strsim | 29 | 1 | 0 | 28 / 0 / 1 | 3 | 1 | 28 / 0 / 0 |
| utf8parse | 4 | 2 | 0 | 4 / 0 / 0 | 2 | 1 | 3 / 0 / 0 |
| **Total** | **154** | **49** | **9** | **117 / 27 / 1** | **33** | **17** | **111 / 26 / 0** |

Marker-only totals were 9 Proven, 117 Unsupported, 27 Blocked and 1 Unknown.
The contract run proved 17/154 (11.0%), including 8 functions that already
had safety proofs. Eight aggregate returns needed a postcondition and one
arithmetic helper needed an input bound. One L2 success, `AnsiColor::is_bright`,
became Unsupported when its proposed contract used an enum cast. The
contract run had zero Unknown. Neither phase produced a Disproven result
or InternalError. Success in both runs for the same function counts once
per run. The 17/33 fraction is conditional on the follow-up selection.

The [per-function table](../validation/real_world/results/cases.tsv)
collapses `itoa::enc_16lsd` at offsets 7 and 23 into one source definition.
Both instances failed. The [run table](../validation/real_world/results/runs.tsv)
retains the raw compiler counts, including three additional `anstyle`
dependencies outside the chosen file. For each backend the marker run
checked 158 compiler rows from 155 annotated bodies. Unselected or
generated bodies cannot establish success. Each full original-body
selection exited 2.

### How useful were the proofs?

| Example | Established claim | Remaining scope |
| --- | --- | --- |
| `itoa::divmod100` | For `value < 10000` the quotient and remainder reconstruct the input, with remainder below 100. The restriction comes from the original debug assertion. | The formatting loop and its writes remain unverified. |
| `anstyle::DisplayBuffer::write_code` | Starting with at least three bytes free in a 19-byte array, writes are safe and length grows by the number of decimal digits. | We did not specify the content of every byte or verify every caller supplies the space. |
| `regex-syntax` ranges | Membership is inclusive. ASCII classification requires ordered endpoints and an upper bound of 127. The split condition detects a surrogate overlap. | The split payload and the complete UTF-8 iterator are outside these proofs. |
| `serde_json::into_i32` | Clamping from `usize` to `i32` agrees with mathematical minimum at `i32::MAX`. | Both original exponent callers need standard saturation models. |
| `strsim::flat_index` | The helper returns `j * width + i` whenever the mathematical sum fits a 64-bit `usize`. | The marker-only model for overflow remains unconfirmed, and the caller has to establish the bound. |
| `clap_lex` and `utf8parse` constructors | The new cursor starts at zero and the parser's codepoint accumulator starts at zero. | These are narrow field guarantees. They leave argument parsing and state transitions open. |

The proofs include simple getters. A high pass rate on chosen helpers would
say little about end-to-end behavior. Review the exact predicates and
[verification levels](VERIFICATION_MODEL.md), particularly when the
contract expresses only one consequence of a function's intended behavior.

For an existing project, choose a helper whose callers already establish
a clear input bound. Write down the expected relationship between inputs
and outputs, especially for a tuple or struct return. Check the helper
with `--function` and `--coverage`, then move up one caller at a time.
Keep the native tests for unverified parsing, iteration and I/O. For
example, the proved `ArgCursor::new` contract cleared one blocker for
`RawArgs::cursor`, which still failed on the enclosing type's destructor.

## Annotation and implementation costs

Each `#[provably::…]` occupies one line. The count includes both `requires`
and `ensures`. In the contract pass a functional specification replaces a
safety marker. The two counts are alternatives. The shared manifest change
adds a `[dependencies]` section and one path entry. No function body,
signature or visibility changes in either annotation pass.

| Project | Function lines | Marker lines | Contracted functions | Functional attribute lines | All lines of attributes in contract pass | Native tests per pass |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| anstyle | 376 | 53 | 11 | 12 | 54 | 8 |
| clap_lex | 217 | 34 | 3 | 3 | 34 | 2 |
| itoa | 170 | 10 | 3 | 4 | 11 | 12 |
| regex-syntax | 185 | 21 | 8 | 10 | 23 | 5 |
| serde_json | 27 | 3 | 3 | 5 | 5 | 3 |
| strsim | 512 | 29 | 3 | 4 | 30 | 96 |
| utf8parse | 91 | 4 | 2 | 2 | 4 | 1 |
| **Total** | **1,578** | **154** | **33** | **40** | **161** | **127** |

Function lines count each definition from its signature through its
closing brace, including interior comments and blank lines. The final
pass added 161 lines, 10.2% of this denominator. This is mechanical size.
It does not estimate the engineering time to design a good specification.

`cargo test --lib --tests --locked --offline` passed the same 127 named
tests on the original, marker-only and contract variants. These include
upstream unit and selected integration tests plus five
[study tests](../validation/real_world/native). These check two CLI argument
scenarios, decimal formatting around powers of ten and across 0–9,999,
all 8,256 ordered ASCII ranges and 896 exponent boundary comparisons.
The command runs trusted native code. We compare test names and successful
outcomes. Passing samples establish neither full semantic equivalence nor
a proof about every upstream caller.

### Compiled impact of static markers

We compared [optimized Linux x86-64 objects](../validation/real_world/footprint/README.md)
from the original and annotated libraries. In ordinary release code
generation, five libraries emitted executable sections and three of the
33 function targets had named code symbols. All 79 nonempty executable
sections matched byte for byte, covering 30,438 bytes. A second build
retained unused code. All 33 targets then had named symbols. All 1,212
nonempty executable sections matched across seven libraries, covering
129,442 bytes. Changing one multiplier in a separate negative control
changed a byte even though the function size stayed constant.

Caller locations shifted in some objects when we added attribute lines.
Blank lines at those same positions gave identical complete objects in all
14 comparisons. The study found no added executable instructions in the
observed sections. It does not measure end-to-end application latency,
allocator use, downstream instantiations or the separate runtime contracts
feature. The memory figures below concern the verifier and build tools.

### Separate structural experiments

For these three follow-ups we kept the preceding predicates. The other
four projects had zero implementation edits. All 20 applicable native
tests passed again. These outcomes are excluded from the preceding
annotation-only counts.

| Project | Extra implementation cost | Result |
| --- | --- | --- |
| itoa | Four lines changed in `mulhi`, replacing widening `u128::from` calls with lossless casts | Both backends checked safety and the zero-input property. That fact alone cannot justify the caller's quotient, so `div_rem_1e16` became Unknown. |
| regex-syntax | Two lines changed in `as_ascii`, replacing checked conversions with casts after the ASCII guard | Both backends reached the next limitation, `unwrap requires scalar payloads`. The end-to-end property remains Unsupported. |
| serde_json | Four call-site lines changed. Two local saturation helpers add six nonblank implementation lines and four attributes. | Both backends proved the new helpers. Z3 proved both modified callers. AnTT left one postcondition open in each caller and returned Unknown. Neither backend proved the original callers. |

For the rewritten `serde_json` module the two added helpers raise the
compiler denominator to five bodies. Z3 proved all five and AnTT proved
three. The [per-function results](../validation/real_world/results/cases.tsv)
retain only the three upstream functions.

These changes isolate particular limitations. Avoid weakening production
checks or replacing tested library operations solely to raise the proof
count. In particular the ASCII cast experiment removes a runtime check.

## Ten adoption obstacles in the measured code

Each of the 145 unsuccessful marker-only functions contributes once, by
its first reported obstacle. Subsequent issues can surface after the first
is addressed, as happened with `RawArgs::cursor` and `ScalarRange::as_ascii`.
The failures overlap in cause, so removing a category would not necessarily
produce that many new proofs.

| First obstacle | Functions | What the developer encounters |
| --- | ---: | --- |
| External trait dispatch | 30 | Ordinary `From`, `TryFrom`, `Iterator::enumerate` and indexing calls reach unmodeled trait operations. |
| Unverified callees | 27 | 17 point to local dependencies, 10 to external operations such as `Vec::push`, `OsStr` methods and saturating arithmetic. |
| External trait implementations | 24 | Even a three-line `From<u8>` conversion and formatting implementations stop at the trait boundary. |
| Generic instantiation | 18 | Unobserved templates or unsupported arguments such as `Chars`, `OsString` and string wrappers prevent checking. |
| Constants | 16 | String references, function items and `f64` constants occur in parsing, error branches and similarity measures. |
| Aggregate safety-only returns | 10 | Constructors, tuples, options and enums can need explicit postconditions. Eight of these ten then passed. |
| Unsafe operations in expanded code | 9 | Formatting and decoding paths include unchecked operations. Some reports refer to expanded code without an obvious `unsafe` in the function source. |
| Unsupported MIR values | 5 | Dynamic writer and slice coercions or repeated array initialization fail before the solver. |
| Closures and references | 5 | Three closure constructions and two reference-return or nested-reference cases stop verification. |
| Caller-supplied arithmetic bounds | 1 | `flat_index` has no unconditional overflow guarantee. The new input bound moves that obligation to its callers. |

**Diagnostic usefulness.** All 27 PV0004 blockers named a callee. The
PV0003 reports usually named a construct or type, but *144 of the 145*
non-success spans were identical to the function signature reported by
the compiler. A line in the offending body would be more useful. For the
one PV0002, `strsim::flat_index`, the verifier pinpointed the arithmetic,
reported open multiplication and addition goals, and gave a candidate with
`i = 0`, `j = 2` and `width = 9223372036854775809`.
Replay was disabled and the function is private. Treat this as a missing
contract for the helper, with no demonstrated failure at a public API.

## Time and memory

| Project | First AnTT target | First success, s | First peak, MiB | Warm Z3, ms | Warm AnTT, ms | Warm peak Z3 / AnTT, MiB |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| anstyle | `Ansi256Color::into_ansi` | 10.66 | 275.7 | 873.3 | 2522.4 | 120.3 / 120.7 |
| clap_lex | `ArgCursor::new` | 9.87 | 275.7 | 684.3 | 1208.2 | 118.7 / 118.2 |
| itoa | `divmod100` | 10.40 | 276.0 | 430.4 | 1062.5 | 113.6 / 113.7 |
| regex-syntax | `ScalarRange::is_ascii` | 11.18 | 276.0 | 804.2 | 1803.2 | 113.7 / 113.6 |
| serde_json | `into_i32` | 9.20 | 276.2 | 230.4 | 626.6 | 110.6 / 110.6 |
| strsim | `flat_index` | 9.58 | 275.4 | 895.9 | 959.4 | 122.2 / 122.1 |
| utf8parse | `Parser::new` | 7.62 | 276.0 | 316.7 | 705.2 | 110.6 / 110.6 |

Median time to first proof across the seven targets was 9.87 s.

For first success we preselected one small target per project after
exploring the cohort. Each run starts with a fresh build directory, a
cached archive and an already installed toolchain. The clock starts before
checksum verification, extraction, annotations and offline lock resolution,
and stops after an exit-zero AnTT `--function` result including dependencies.
The time excludes installation, source review and human contract design.
`into_ansi` and `is_ascii` each need a second annotated definition.
The other five trials target one function. This is a repeatable time to
a **known first proof**, with no implication about how quickly a new user
would find it.

The warm times cover complete contract-pass CLI processes including
Cargo and both successful and unsuccessful proof attempts. Each is one
uncached run, Z3 followed by AnTT, with Cargo artifacts retained and a
separate build tree for native tests. `wait4` reports peak RSS of the
largest individual process including descendants on Linux. Simultaneous
memory use can be higher. The shared Linux x86-64 environment had a
four-CPU quota and a 16 GiB memory limit. Single observations are sensitive
to machine load. The [raw measurements](../validation/real_world/results/runs.tsv)
also give per-command frontend, verification and wall microseconds, peak
KiB and exit codes.

## Reproduce

The measured release CLI was built from `4b96078` (SHA-256 starting
`ad034a7a2a29`). We compared the source and native test inventories,
individual results and coverage with the earlier study at `a0a2ab0`.
All matched. Installation validation shared the machine during this
run. A still earlier build at `40eb48b` reported InternalError on two
rewritten exponent callers when AnTT's `simp` tactic missed. Both later
builds classify these as Unknown. Multiple changes separate those builds.

Use a trusted checkout containing this study on Linux x86-64. The runner requires
Python 3.11 or later, GNU `timeout`, Rustup and the [build prerequisites](INSTALL.md).
The initial bootstrap needs the network unless the pinned components,
Rattle archive, Z3 and Cargo dependencies have already been cached.
The setup below starts at the checkout root and builds locally.

```sh
export PROVABLY_ROOT="$PWD"
bash scripts/bootstrap.sh
cargo fetch --locked
cargo build --release --workspace --locked
export PATH="$PROVABLY_ROOT/target/release:$PATH"
export PROVABLY_DRIVER="$PROVABLY_ROOT/driver/target/release/provably-driver"
export ANTT="$PROVABLY_ROOT/target/tools/antt"
export Z3="$PROVABLY_ROOT/target/tools/z3/bin/z3"
export CARGO_NET_OFFLINE=true
cargo provably doctor
work="$(mktemp -d)"
python3 -I validation/real_world/run.py --out "$work/run" --raw \
    --compare validation/real_world/results
```

After a first successful setup, `PROVABLY_OFFLINE=1 bash scripts/bootstrap.sh`
reuses the cached tools. The pinned compiler and its development libraries
must already be present in Rustup for offline operation.

The [runner](../validation/real_world/run.py) invokes the hashed CLI directly.
It sets `nightly-2026-08-15`, disables Cargo network access and incremental
builds, isolates both Cargo output and intermediate directories, pins
resolution from the consumer's copy of the checkout lockfile and uses one
build job. It checks evidence labels, entry assumptions, goal counts and
dependency records for both modes.
Verification requests specify `--lib --locked --coverage --timings --jobs 1
--timeout-ms 10000 --no-cache --no-replay --format json`. A 180-second
outer command limit catches infrastructure failures. AnTT uses the
pinned Rattle revision `3237c1496bb7566637d2bacf51c67d8c984d4e56` with
core rechecking. Z3 4.15.4 provides faster feedback under a different
[trust model](TRUST_MODEL.md). With all tools and archives present the
runner itself operates offline without modifying a registry checkout.

To test a different release CLI directly, keep the environment above
and substitute its absolute path. Use the matching marker checkout,
compiler driver and proof tools if they changed. The result directory
must be new. The optional `--project itoa` limits both the run and
comparison to a single project.

```sh
python3 -I validation/real_world/run.py \
    --binary "$PROVABLY_ROOT/target/release/cargo-provably" \
    --out "$work/recheck" --compare validation/real_world/results
```

`--compare` checks normalized verdicts, coverage, source and native test
identities. It skips durations, memory and executable digests, which can
change with build paths. Inspect `environment.json` for the actual hashes.
`--raw` saves full CLI reports under the requested output directory, including
temporary source paths. In `cases.tsv` a single status means the engines
agreed. Differing statuses are shown in Z3/AnTT order. A dash in the rewrite
column means no edit was attempted. The diagnostic column keeps distinct
messages in phase order with repeated function names and transient compiler
IDs removed. A dash under `contract_level` means no functional proof. Zero
`contract_attrs` means the safety marker was retained.

Use `--cache DIR` for a separate directory of frozen `.crate` files.
The normal cache is `$CARGO_HOME/registry/cache` or
`$HOME/.cargo/registry/cache`. Every version, archive digest and upstream
Git identity comes from the [fixed selection](../validation/real_world/cohort.py)
and [archive inventory](../validation/real_world/results/environment.json).
That inventory records the repository URL, revision, archive URL and
license filenames for each package.
The canonical archive format is
`https://static.crates.io/crates/NAME/NAME-VERSION.crate`. Preserve the
upstream `LICENSE-MIT` and `LICENSE-APACHE` files, or `strsim`’s `LICENSE`,
with any extracted copies.
