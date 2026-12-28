"""Regression tests: 3 evidence-policy defects (review of baa4cc3).

1. Required kinds conjunctive, independently validated records.
2. Bare status labels never sufficient for evidence-required obligations.
3. Per-input hash metadata integrity; tampered evidence rejected.
G1 assurance foundation only; no G6 proof engine.
"""
import dataclasses
import unittest

from omnix.g1 import (AssuranceStatus, ObligationRequirement, evaluate_policy,
                      make_evidence, verify_evidence)

REQ = [ObligationRequirement("P-1", ("proof", "property_test"), True)]


def record(kind, status, tag):
    inputs = {kind: tag}
    return {"kind": kind, "status": status,
            "evidence": make_evidence(inputs), "inputs": inputs}


class ConjunctiveKindsTests(unittest.TestCase):
    def test_proof_alone_insufficient(self):
        ok, reasons = evaluate_policy(
            {"P-1": [record("proof", "PROVEN", "p1")]}, REQ)
        self.assertFalse(ok)
        self.assertIn("property_test", reasons["P-1"])

    def test_property_alone_insufficient(self):
        ok, reasons = evaluate_policy(
            {"P-1": [record("property_test", "TESTED", "t1")]}, REQ)
        self.assertFalse(ok)
        self.assertIn("proof", reasons["P-1"])

    def test_both_independent_records_satisfy(self):
        ok, _ = evaluate_policy({"P-1": [
            record("proof", "PROVEN", "p1"),
            record("property_test", "TESTED", "t1")]}, REQ)
        self.assertTrue(ok)

    def test_same_evidence_cannot_satisfy_two_kinds(self):
        ev = make_evidence({"x": "same"})
        records = [
            {"kind": "proof", "status": "PROVEN", "evidence": ev,
             "inputs": {"x": "same"}},
            {"kind": "property_test", "status": "TESTED", "evidence": ev,
             "inputs": {"x": "same"}},
        ]
        ok, _ = evaluate_policy({"P-1": records}, REQ)
        self.assertFalse(ok)

    def test_tested_proof_record_rejected(self):
        ok, _ = evaluate_policy({"P-1": [
            record("proof", "TESTED", "p1"),
            record("property_test", "TESTED", "t1")]}, REQ)
        self.assertFalse(ok)

    def test_stale_one_kind_blocks_all(self):
        stale = record("property_test", "TESTED", "t1")
        stale["inputs"] = {"property_test": "changed"}
        ok, _ = evaluate_policy(
            {"P-1": [record("proof", "PROVEN", "p1"), stale]}, REQ)
        self.assertFalse(ok)


class BareLabelTests(unittest.TestCase):
    def test_bare_statuses_block(self):
        for raw in (AssuranceStatus.PROVEN, "PROVEN",
                    {"status": "PROVEN"},
                    {"status": "PROVEN",
                     "evidence_kinds": ["proof", "property_test"]},
                    [{"kind": "proof", "status": "PROVEN"},
                     {"kind": "property_test", "status": "TESTED"}]):
            ok, _ = evaluate_policy({"P-1": raw}, REQ)
            self.assertFalse(ok, raw)

    def test_bare_status_ok_only_without_evidence_requirement(self):
        ok, _ = evaluate_policy({"A": AssuranceStatus.TESTED}, ["A"])
        self.assertTrue(ok)
        ok, _ = evaluate_policy({"A": AssuranceStatus.UNKNOWN}, ["A"])
        self.assertFalse(ok)


class PerInputIntegrityTests(unittest.TestCase):
    def setUp(self):
        self.inputs = {"source": "v1", "intent": "i1"}
        self.ev = make_evidence(self.inputs)

    def test_valid(self):
        self.assertTrue(verify_evidence(self.ev, self.inputs))

    def test_tampered_per_input_hash_rejected(self):
        bad = dataclasses.replace(
            self.ev, inputs={**self.ev.inputs, "source": "0" * 64})
        self.assertFalse(verify_evidence(bad, self.inputs))

    def test_swapped_per_input_hashes_rejected(self):
        bad = dataclasses.replace(self.ev, inputs={
            "source": self.ev.inputs["intent"],
            "intent": self.ev.inputs["source"]})
        self.assertFalse(verify_evidence(bad, self.inputs))

    def test_missing_extra_malformed_per_input_rejected(self):
        for inputs in ({"source": self.ev.inputs["source"]},
                       {**self.ev.inputs, "extra": "0" * 64},
                       {**self.ev.inputs, "source": "not-hex"},
                       {**self.ev.inputs, "source": None}, {}, None):
            bad = dataclasses.replace(self.ev, inputs=inputs)
            self.assertFalse(verify_evidence(bad, self.inputs), inputs)

    def test_tampered_digest_rejected(self):
        for digest in ("0" * 64, "xyz", None, 123):
            bad = dataclasses.replace(self.ev, digest=digest)
            self.assertFalse(verify_evidence(bad, self.inputs), digest)

    def test_tampered_evidence_blocks_policy(self):
        proof = record("proof", "PROVEN", "p1")
        proof["evidence"] = dataclasses.replace(
            proof["evidence"], inputs={"proof": "0" * 64})
        ok, _ = evaluate_policy(
            {"P-1": [proof, record("property_test", "TESTED", "t1")]}, REQ)
        self.assertFalse(ok)


if __name__ == "__main__":
    unittest.main()
