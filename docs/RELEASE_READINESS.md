# Release readiness

**Experimental. No release authorization.** This checklist records evidence
needed before proposing an independently reviewed v1.0. It does not authorize
a merge, publication or release. See the [handoff](IMPLEMENTATION_STATUS.md)
for test counts and the [roadmap](ROADMAP.md) for each engineering gate.

## Evidence on this branch

- [x] Record [semantics](VERIFICATION_MODEL.md), [trusted components](TRUST_MODEL.md)
  and the [internal review](ADVERSARIAL_REVIEW.md).
- [x] Pin the Rust and Cargo commits, compiler components, AnTT source and Z3
  inputs. Keep release overflow checking enabled and use locked dependencies.
- [x] Keep unsupported input, missing results, failed prerequisites and
  unconfirmed proof failures distinct from proofs.
- [x] Exercise both backends, compiled small-domain outcomes, seeded mutants,
  replay, dependency invalidation, a cross-target check and altered artifacts.
- [x] Provide a [local installer](INSTALL.md), [migration path](MIGRATION.md),
  [tutorial](../examples/ledger/README.md) and [review workflow](INTEGRATIONS.md).
- [x] Rebuild a local editor extension twice and compare bytes. This
  reproducibility check applies to that package only.

## Before declaring stability

- [ ] Establish a reviewed, versioned Rust subset and provide precise rules
  for every admitted compiler operation. Review the link from Rust to MIR,
  all induction cuts and owner/borrow rules with independent specialists.
- [ ] Close outstanding coverage gaps or agree on an explicit narrower
  product scope. Track unsupported construct rates on representative real
  projects in addition to curated examples. Expand trait, generic, iterator,
  collection and reference coverage only under tested semantics.
- [ ] Independently assess the trust boundary, known AnTT soundness record,
  native arithmetic, polynomial reflection, cache freshness and proof file
  interpretation. Repeat the regression corpus across proposed upgrades.
- [ ] Establish compatibility guarantees for contracts, Cargo metadata,
  statuses, JSON, SARIF, protocol tools, lockfiles and proof bundles. Test
  upgrade and rollback across supported versions and target platforms.
- [ ] Require a clean hosted run on the reviewed revision. Protect the
  baseline and workflow outside implementer control. Check clean caches,
  extreme resource failures, changed dependencies and multiple toolchains.
- [ ] Test installation on a machine with no preinstalled Rust toolchain.
  Compare independent builds, document environmental differences and audit
  licenses and tool provenance. Validate installation without a checkout
  before advertising registry installation.
- [ ] Expand measurements from small examples to representative workspaces.
  Track cold installation, dependency compilation, incremental checks, proof
  latency, tail latency, memory use and peak concurrency separately.
- [ ] Resolve all known false successes and investigate disagreements between
  backends or compiled behavior. Publish the reviewed test evidence and
  limitations only after maintainers explicitly approve a release process.

An independent external audit has not been performed. A passing regression
suite is evidence for the cases it exercises. It cannot establish the absence
of translation errors.
