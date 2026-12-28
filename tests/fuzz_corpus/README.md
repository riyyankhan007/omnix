# Deterministic malformed-input fuzz corpus (QA-06, SEC-02)

Retained regression cases. Every .omx case must produce a controlled
OmnixError diagnostic (or, for run cases, a runtime diagnostic), never an
unhandled exception, hang, or RecursionError. Every manifest_*.toml case
must produce a stable OMX-INTENT-* diagnostic. Seeded mutation fuzzing in
tests/test_g1_review.py complements this corpus; any newly discovered
crash case must be added here before fixing.
