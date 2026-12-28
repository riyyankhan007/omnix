"""Omnix language reference implementation."""
__version__ = "0.1.0"
from .core import compile_source, run, OmnixError
from .g1 import (AssuranceStatus, Diagnostic, Evidence, IntentManifest,
                 Limits, check_source_limits, effect_summary,
                 evaluate_policy, load_intent_manifest, make_evidence,
                 verify_evidence)
__all__ = ["compile_source", "run", "OmnixError", "AssuranceStatus",
           "Diagnostic", "Evidence", "IntentManifest", "Limits",
           "check_source_limits", "effect_summary", "evaluate_policy",
           "load_intent_manifest", "make_evidence", "verify_evidence",
           "__version__"]
