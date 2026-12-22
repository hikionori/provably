# Trust boundary

The verifier accepts trusted projects and tool installations. Cargo may execute build scripts and procedural macros. Replaying a witness executes user code. Isolate untrusted inputs outside the verifier.

A result depends on the chosen source, resolution and configuration, compiler and adapter, extraction of specifications, symbolic execution and mathematical encoding. A bug in any of these can connect a valid theorem to an incorrect program. No binary equivalence theorem or external audit is claimed. Keep source and tools immutable during a run.

AnTT also relies on elaboration, native naturals, import resolution, built-in terms, artifact encoding and both kernel implementations. The rechecker shares infrastructure. See [pin-specific evidence](ANTT.md). Require overflow checks, fresh private caches and no admitted axioms. Never treat a saved successful exit code as an independently checked proof.

An SMT verdict additionally trusts the solver and its encoding. SMT satisfiability is used to check whether assumptions are consistent and find candidate inputs. An SMT proof must be identified separately from a kernel check. Resource exhaustion, unknown answers, missing goals and unsupported features cannot establish a theorem.
