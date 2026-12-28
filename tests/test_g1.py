import unittest
from omnix.g1 import (
    AssuranceStatus, Limits, OmnixG1Error, check_source_limits,
    effect_summary, evaluate_policy, load_intent_manifest, make_evidence,
    verify_evidence,
)

MANIFEST = '''
schema_version = 1
component = "payments.transfer"
intent_id = "PAY-TRANSFER-001"
risk_class = "high"
allowed_effects = ["db.transaction"]
forbidden_effects = ["network", "process"]
oracle = "tests/oracles/transfer_model.omx"
[[properties]]
id = "PAY-01"
kind = "postcondition"
description = "Total balance is conserved"
required_evidence = ["proof", "property_test"]
'''


class LimitsTests(unittest.TestCase):
    def test_ok_stats(self):
        s = check_source_limits("fn main() { print(1); }")
        self.assertEqual(s["functions"], 1)
        self.assertGreater(s["tokens"], 0)

    def test_source_too_large(self):
        with self.assertRaisesRegex(OmnixG1Error, "OMX-LIMIT-001"):
            check_source_limits("x" * 11, Limits(max_source_bytes=10))

    def test_nesting_depth(self):
        with self.assertRaisesRegex(OmnixG1Error, "OMX-LIMIT-005"):
            check_source_limits("fn main() { if true { if true { } } }",
                                Limits(max_nesting_depth=2))

    def test_invalid_utf8_bytes(self):
        with self.assertRaisesRegex(OmnixG1Error, "OMX-SRC-001"):
            check_source_limits(b"fn main() { \xff }")

    def test_surrogate_rejected(self):
        with self.assertRaisesRegex(OmnixG1Error, "OMX-SRC-004"):
            check_source_limits("fn main() { print('\ud800'); }")

    def test_token_limit(self):
        with self.assertRaisesRegex(OmnixG1Error, "OMX-LIMIT-002"):
            check_source_limits("1 2 3 4 5", Limits(max_tokens=3))

    def test_bad_limit_value(self):
        with self.assertRaisesRegex(OmnixG1Error, "OMX-LIMIT-000"):
            Limits(max_tokens=0)


class EffectTests(unittest.TestCase):
    def test_pure(self):
        self.assertTrue(effect_summary("fn f() -> Int { return 1; }")["pure"])

    def test_print_is_output(self):
        r = effect_summary("fn main() { print(1); }")
        self.assertEqual(r["effects"], ["output"])
        self.assertFalse(r["pure"])


class ManifestTests(unittest.TestCase):
    def test_valid(self):
        m = load_intent_manifest(MANIFEST)
        self.assertEqual(m.intent_id, "PAY-TRANSFER-001")
        self.assertEqual(len(m.properties), 1)

    def test_overlap_effects_rejected(self):
        bad = MANIFEST.replace('forbidden_effects = ["network", "process"]',
                               'forbidden_effects = ["db.transaction"]')
        with self.assertRaisesRegex(OmnixG1Error, "OMX-INTENT-007"):
            load_intent_manifest(bad)

    def test_duplicate_property_rejected(self):
        bad = MANIFEST + MANIFEST.split("[[properties]]")[1].join(
            ["\n[[properties]]", ""])
        with self.assertRaisesRegex(OmnixG1Error, "OMX-INTENT-012"):
            load_intent_manifest(bad)

    def test_unknown_evidence_rejected(self):
        bad = MANIFEST.replace('"proof"', '"vibes"')
        with self.assertRaisesRegex(OmnixG1Error, "OMX-INTENT-015"):
            load_intent_manifest(bad)

    def test_missing_oracle_rejected(self):
        bad = MANIFEST.replace('oracle = "tests/oracles/transfer_model.omx"\n', "")
        with self.assertRaisesRegex(OmnixG1Error, "OMX-INTENT-002"):
            load_intent_manifest(bad)


class EvidenceTests(unittest.TestCase):
    def test_roundtrip_and_stale(self):
        inputs = {"source": "fn main() {}", "intent": "PAY-1", "flags": "-O2"}
        ev = make_evidence(inputs)
        self.assertTrue(verify_evidence(ev, inputs))
        changed = dict(inputs, source="fn main() { print(1); }")
        self.assertFalse(verify_evidence(ev, changed))

    def test_empty_rejected(self):
        with self.assertRaisesRegex(OmnixG1Error, "OMX-EVIDENCE-001"):
            make_evidence({})


class PolicyTests(unittest.TestCase):
    def test_unknown_rejects(self):
        ok, _ = evaluate_policy({"A": AssuranceStatus.UNKNOWN}, ["A"])
        self.assertFalse(ok)

    def test_missing_rejects(self):
        ok, reasons = evaluate_policy({}, ["A"])
        self.assertFalse(ok)
        self.assertIn("UNKNOWN", reasons["A"])

    def test_tested_accepts_waived_rejects(self):
        ok, _ = evaluate_policy({"A": AssuranceStatus.TESTED}, ["A"])
        self.assertTrue(ok)
        ok, _ = evaluate_policy({"A": AssuranceStatus.WAIVED}, ["A"])
        self.assertFalse(ok)


if __name__ == "__main__":
    unittest.main()

class IntegrationTests(unittest.TestCase):
    """G1 units wired into core+CLI, not just standalone."""
    def test_compile_enforces_limits_with_diagnostic(self):
        from omnix import compile_source, OmnixError
        with self.assertRaises(OmnixError) as cm:
            compile_source("fn main() {}", limits=Limits(max_source_bytes=4))
        self.assertEqual(cm.exception.diagnostic.code, "OMX-LIMIT-001")
    def test_run_accepts_utf8_bytes_rejects_invalid(self):
        from omnix import run, OmnixError
        out=[]; run(b"fn main() { print(1); }", out.append)
        self.assertEqual(out, ["1"])
        with self.assertRaises(OmnixError) as cm:
            run(b"fn main() { \xff }", lambda _: None)
        self.assertEqual(cm.exception.diagnostic.code, "OMX-SRC-001")
    def test_nul_rejected_before_parse(self):
        from omnix import compile_source, OmnixError
        with self.assertRaisesRegex(OmnixError, "OMX-SRC-003"):
            compile_source("fn main() {}\x00")
