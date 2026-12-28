"""Omnix language reference implementation."""
__version__ = "0.1.0"
from .core import compile_source, run, OmnixError
from .g1 import (AssuranceStatus, Diagnostic, Evidence, IntentManifest,
                 Limits, ObligationRequirement, OmnixG1Error,
                 canonical_evidence_bytes, check_source_limits,
                 effect_summary, evaluate_policy, load_intent_manifest,
                 make_evidence, validate_oracle, verify_evidence)
__all__ = ["compile_source", "run", "OmnixError", "AssuranceStatus",
           "Diagnostic", "Evidence", "IntentManifest", "Limits",
           "ObligationRequirement", "OmnixG1Error",
           "canonical_evidence_bytes", "check_source_limits",
           "effect_summary", "evaluate_policy", "load_intent_manifest",
           "make_evidence", "validate_oracle", "verify_evidence",
           "__version__"]
