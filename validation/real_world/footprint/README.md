# Static contracts and optimized Rust objects

**Every nonempty executable section matched byte for byte** between the
original source and the [contract pass](../../../docs/REAL_WORLD_EVALUATION.md)
on this compiler. The ordinary build emitted code for five of the seven
subjects. A second build kept unused code to expose more of the annotated
functions. The [per-project results](results.tsv) give the counts and
object hashes behind each total.

| Build | Objects with code | Nonempty executable sections | Executable bytes | Named functional targets | Objects with changed line fields |
| --- | ---: | ---: | ---: | ---: | ---: |
| Optimized | 5/7 | 79 | 30,438 | 3/33 | 4/7 |
| Optimized with `-Clink-dead-code=yes` | 7/7 | 1,212 | 129,442 | 33/33 | 5/7 |

The ordinary `serde_json` exponent wrapper and `utf8parse` library emitted
zero executable bytes. Only `anstyle`’s `DisplayBuffer::write_code` and
`strsim`’s `hamming` and `levenshtein` had their own named text symbols
among the 33 functional targets. Inlining, omission or deferred generic
instantiation can leave no separate symbol. The runner uses GNU `nm -CS`
to count nonempty text symbols matching the [function list](../results/cases.tsv).
Aliases may share code. The retained build changes code generation and
still cannot exercise every generic instance. Section totals include other
functions and compiler-generated code.

## What the comparison checks

The [runner](compare.py) uses the existing [archive loader](../prepare.py)
and [cohort](../cohort.py) in fresh temporary directories. It adds 161 static
attribute lines to 154 functions, with 33 functional specifications and 121
safety markers. It applies no implementation rewrites. For each build it
compares ordered ELF executable section names and bytes. For a sensitivity
check it also changes `value - div * 100` to `value - div * 99` in a private
copy of `itoa::divmod100`. That changed one byte of the retained 15-byte
function despite identical length. The runner restores the original body.

Whole objects sometimes differ because attributes shift source locations.
Replacing each added attribute with a blank line reproduced **all 14
annotated objects exactly**, including relocations. Starting from the
original objects, the only changes were 33 line fields in the ordinary
builds and 44 in the retained builds. The runner checks the expected line
shift and file name length at the pinned compiler’s 24-byte caller-location
layout in `.data.rel.ro.*` and rejects any remaining difference. Locations
can affect diagnostics such as panic messages.

These are optimized library objects before linking. The comparison cannot
establish program equivalence, runtime cost, build time, final binary size
or behavior on other targets. It excludes executable `runtime_contracts`,
downstream callers and proof outcomes.

## Reproduce offline

From a trusted checkout on x86-64 Linux, use Python 3.11+, GNU binutils
(`readelf` and `nm`, tested with 2.44), the installed Rustup toolchain
`nightly-2026-08-15` (rustc `d453bdd8f`) and the [cached archives](../results/environment.json).
Build the release marker once if needed. A prebuilt marker can be selected
with `--release DIR` pointing at its `target/release` directory.

```sh
cargo build --offline --locked --release -j 1 -p provably
study=validation/real_world/footprint
out="$(mktemp)"
python3 -I "$study/compare.py" --release target/release > "$out" &&
    cmp "$study/results.tsv" "$out"
```

Use `--cache DIR` to override Cargo’s registry cache. The runner invokes
rustc serially with the source edition and selected default features,
`--crate-type=lib --emit=obj -Copt-level=3 -Ccodegen-units=1
-Cembed-bitcode=no -Zthreads=1` and default optimized overflow behavior.
Only the annotated build receives `--extern provably`. The last two columns
are SHA-256 digests of whole object files.
