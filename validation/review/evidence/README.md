# Independent evidence review

The frozen study is `c8b3c4c3c678ba3c37c8094f2a10512e81115521` and its
subject is `9091d60e028cd510697bdc1bfba784790955d727`. This review used
the retained baseline sources, compiled tables and raw JSON. It also
examined the later regression adapters and ran selected synthetic Rust
fixtures on a local build. These checks are separate from a clean run of
the new release.

## Historical primary results

[recount.py](recount.py) uses the Python standard library. Pass the frozen
audit tree, the original unsigned generation and proof directories, and
the signed work directory from the [baseline instructions](../../../docs/SOUNDNESS_AUDIT.md).
The compact audit archive alone omits the binary tables and most raw reports.

```sh
python3 -IB validation/review/evidence/recount.py \
  --audit "$audit" --unsigned "$pairs" --reports "$proofs" --signed "$algebra"
```

Both engines' raw results matched the frozen verdicts for all 4,048 functions
each. Every edit kept the literal preconditions and postconditions of its
paired control. Both per-function context hashes matched the pins in
[the primary comparison](../../primary/compare.py). Each of the 4,036
disproofs had typed arguments, a mismatching return, and the exact observed
and expected values from the retained tables.

| Group | Pairs | Different returns | Goals per engine | Historical witness checks |
| --- | ---: | ---: | ---: | ---: |
| Unsigned | 1,000 | 16,637,124 | 13,640 | 2,000 |
| Signed | 1,024 | 54,561 | 26,443 | 2,036 |

All 4,048 output tables were distinct. The unsigned table stream matched
both saved annotated compiler digests. This recount relies on the retained
compiler evidence and assumes that the pinned generators enumerated the
inputs in the stated order. It does not establish that every safety or
contract obligation reached a backend.

## Regression checks

The saved scalar tables sum to 269,328 inputs, 183 goals, 55 reached return
paths and 1,590,164 input/goal activations. The saved state report matches
its three Rust source digests and sums to 133,236 inputs, 118 goals and
1,115,240 assignments per engine. The correspondence checks use independent
references for the selected fixtures. The serialized trace and formulas
still originate in the implementation under test. CLI proof labels and
the optional unique-result field are outside those correspondence checks.

The supplementary adapter initially compared the new human-readable Cargo
transcript literally with the historical one. New mode and provenance
labels changed the text of every verdict. Separately, in-memory edits to a
saved JSON proof showed that a strict proof could be relabeled as a fast
one without rejection. The frozen recurrence runner checked the compiled
value at the model and the replay outcome but dropped the replay argument
list from its retained TSV. Those gaps concerned how evidence was checked.
No false proof of an observed violation emerged from this review.

The [supplementary validator](../../supplementary/README.md) now checks
these labels, preserves the original JSON invocations and compares the
full recurrence replay with the table. The 34-selection pilot passed all
126 verdict lines, including 26 confirmed candidates. An initial recurrence
pilot exposed an AnTT internal error on the edited `area_nested`, both
alone and in a batch. The corrected debug build passed the full recurrence
study. It disproved the edit at `n = k = 1`, where Rust returned 0 and
the contract required 1. Both target widths, the incremental study,
premises and blind replication also passed their focused pilots. These
measurements used separate build copies.

The earlier supplementary pilot also predated four proof improvements.
Temporary copies of the original fixtures confirmed that the local AnTT
build proved `squares`, `cube`, `negated` and `widen_product_i8_original`.
It rejected each of the four identity mutations, including `wide_bad`.
The pilot itself cannot stand in for a full candidate run.
