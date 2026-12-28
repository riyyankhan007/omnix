# ADR 0001 — Intent manifest format (AI-01, G1)
Status: proposed for founder review (not accepted until founder approves).
Decision: TOML, schema_version=1, required component/intent_id/risk_class/
allowed_effects/forbidden_effects (disjoint)/oracle (independent path)/
properties[] each with unique id, kind, description, non-empty
required_evidence from the closed evidence-kind set. Invalid or dangling
manifests are rejected with stable OMX-INTENT-* diagnostics; no silent
defaults. Evidence binds SHA-256 of named inputs (AI-04); any input change
makes evidence stale. UNKNOWN/FAILED/missing/WAIVED never satisfy a
required obligation (§8.5). Alternatives (JSON/YAML, in-source annotations)
deferred to G6 review.

Update (independent G1 review, 28 Dec 2026): TOML is conditionally
recommended only; founder sign-off remains required and this ADR is not
accepted. Oracle existence/containment/identity checks do not establish
oracle independence. Evidence schema v2 (canonical typed length-prefixed)
supersedes v1 delimiter hashing. Per-obligation policy: TESTED never
satisfies a proof-required obligation.
