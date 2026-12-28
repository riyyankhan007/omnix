"""Regression tests for independent G1 review findings 1-8 (28 Dec 2026)."""
import hashlib
import json
import pathlib
import random
import subprocess
import sys
import tempfile
import unittest

from omnix import OmnixError, compile_source, run
from omnix.g1 import (
    AssuranceStatus, Limits, ObligationRequirement, OmnixG1Error,
    canonical_evidence_bytes, evaluate_policy, load_intent_manifest,
    make_evidence, validate_oracle, verify_evidence,
)
from tests.test_g1 import MANIFEST

ROOT = pathlib.Path(__file__).resolve().parent.parent
CORPUS = pathlib.Path(__file__).parent / "fuzz_corpus"


class EvidenceCanonicalTests(unittest.TestCase):
    """Finding 1: typed length-prefixed encoding, no delimiter collisions."""

    def assert_distinct(self, a, b):
        self.assertNotEqual(canonical_evidence_bytes(a),
                            canonical_evidence_bytes(b))
        self.assertNotEqual(make_evidence(a).digest, make_evidence(b).digest)

    def test_old_delimiter_collisions(self):
        self.assert_distinct({"a": "b\x00c"}, {"a\x00b": "c"})
        self.assert_distinct({"ab": "c"}, {"a": "bc"})
        self.assert_distinct({"a": "x", "b": "y"}, {"a": "x\x00b\x00y"})
        self.assert_distinct({"a": b"x\x00b"}, {"a": b"x", "b": b""})

    def test_type_ambiguity(self):
        self.assert_distinct({"a": 1}, {"a": "1"})
        self.assert_distinct({"a": 1}, {"a": b"1"})
        self.assert_distinct({"a": True}, {"a": 1})
        self.assert_distinct({"a": None}, {"a": ""})
        self.assert_distinct({"a": ["x", "y"]}, {"a": "xy"})
        self.assert_distinct({"a": {"b": "c"}}, {"a.b": "c"})

    def test_versioned_and_key_order_invariant(self):
        ev = make_evidence({"b": 2, "a": 1})
        self.assertEqual(ev.schema_version, 2)
        self.assertTrue(verify_evidence(ev, {"a": 1, "b": 2}))
        self.assertFalse(verify_evidence(ev, {"a": "1", "b": 2}))

    def test_unsupported_type_diagnostic(self):
        with self.assertRaisesRegex(OmnixG1Error, "OMX-EVIDENCE-002"):
            make_evidence({"a": 1.5})
        with self.assertRaisesRegex(OmnixG1Error, "OMX-EVIDENCE-002"):
            make_evidence({1: "x"})


class PerObligationPolicyTests(unittest.TestCase):
    """Finding 2: TESTED never satisfies proof; stale/insufficient blocks."""

    PROOF = [ObligationRequirement("P-1", ("proof", "property_test"), True)]

    def test_tested_never_satisfies_proof(self):
        for status in (AssuranceStatus.TESTED, AssuranceStatus.PROVEN_BOUNDED,
                       AssuranceStatus.MONITORED):
            ok, reasons = evaluate_policy({"P-1": status}, self.PROOF)
            self.assertFalse(ok, status)
            self.assertIn("bare status label", reasons["P-1"])

    def test_proven_satisfies_proof(self):
        # Bare PROVEN label alone is NOT evidence (defect 2); validated
        # proof + property_test records conjunctively satisfy (defect 1).
        ok, _ = evaluate_policy({"P-1": AssuranceStatus.PROVEN}, self.PROOF)
        self.assertFalse(ok)
        records = [
            {"kind": "proof", "status": "PROVEN",
             "evidence": make_evidence({"proof": "p1"}),
             "inputs": {"proof": "p1"}},
            {"kind": "property_test", "status": "TESTED",
             "evidence": make_evidence({"prop": "t1"}),
             "inputs": {"prop": "t1"}},
        ]
        ok, _ = evaluate_policy({"P-1": records}, self.PROOF)
        self.assertTrue(ok)

    def test_manifest_property_shape(self):
        prop = {"id": "PAY-01", "required_evidence": ["proof", "property_test"]}
        ok, _ = evaluate_policy({"PAY-01": AssuranceStatus.TESTED}, [prop])
        self.assertFalse(ok)

    def test_unknown_missing_failed_waived_block(self):
        for obligations in ({}, {"P-1": AssuranceStatus.UNKNOWN},
                            {"P-1": AssuranceStatus.FAILED},
                            {"P-1": AssuranceStatus.WAIVED},
                            {"P-1": "bogus-status"}):
            ok, _ = evaluate_policy(obligations, self.PROOF)
            self.assertFalse(ok, obligations)

    def test_stale_evidence_blocks(self):
        ev = make_evidence({"source": "v1"})
        record = {"status": AssuranceStatus.PROVEN, "evidence": ev,
                  "inputs": {"source": "v2-changed"}}
        ok, reasons = evaluate_policy({"P-1": record}, self.PROOF)
        self.assertFalse(ok)
        fresh = [
            {"kind": "proof", "status": "PROVEN", "evidence": ev,
             "inputs": {"source": "v1"}},
            {"kind": "property_test", "status": "TESTED",
             "evidence": make_evidence({"prop": "t1"}),
             "inputs": {"prop": "t1"}},
        ]
        ok, _ = evaluate_policy({"P-1": fresh}, self.PROOF)
        self.assertTrue(ok)

    def test_insufficient_kinds_block(self):
        req = [ObligationRequirement("P-2", ("runtime_contract",))]
        ok, _ = evaluate_policy({"P-2": AssuranceStatus.TESTED}, req)
        self.assertFalse(ok)
        ok, _ = evaluate_policy(
            {"P-2": {"status": "MONITORED", "evidence_kinds": ["unit_test"]}}, req)
        self.assertFalse(ok)
        # Kind claim without bound evidence is a bare label: blocks.
        ok, _ = evaluate_policy(
            {"P-2": {"status": "MONITORED",
                     "evidence_kinds": ["runtime_contract"]}}, req)
        self.assertFalse(ok)
        ok, _ = evaluate_policy(
            {"P-2": [{"kind": "runtime_contract", "status": "MONITORED",
                      "evidence": make_evidence({"contract": "c1"}),
                      "inputs": {"contract": "c1"}}]}, req)
        self.assertTrue(ok)


class OracleTests(unittest.TestCase):
    """Finding 3: existence, containment, identity; not independence."""

    def manifest(self, oracle, sha=""):
        text = MANIFEST.replace("tests/oracles/transfer_model.omx", oracle)
        if sha:
            text = text.replace(f'oracle = "{oracle}"',
                                f'oracle = "{oracle}"\noracle_sha256 = "{sha}"')
        return load_intent_manifest(text)

    def test_escape_and_absolute_rejected(self):
        for oracle in ("../secret.omx", "/etc/passwd", "a/../../b.omx",
                       "C:/x.omx", "./o.omx", "a//b.omx"):
            with self.assertRaisesRegex(OmnixG1Error, "OMX-INTENT-008"):
                self.manifest(oracle)

    def test_existence_containment_identity(self):
        with tempfile.TemporaryDirectory() as td:
            root = pathlib.Path(td)
            (root / "oracle.omx").write_text("model", encoding="utf-8")
            sha = hashlib.sha256(b"model").hexdigest()
            m = self.manifest("oracle.omx", sha)
            ident = validate_oracle(m, root)
            self.assertEqual(ident["sha256"], sha)
            self.assertEqual(ident["independence"],
                             "NOT_VERIFIED_BY_EXISTENCE_CHECK")
            with self.assertRaisesRegex(OmnixG1Error, "OMX-INTENT-017"):
                validate_oracle(self.manifest("missing.omx"), root)
            with self.assertRaisesRegex(OmnixG1Error, "OMX-INTENT-019"):
                validate_oracle(self.manifest("oracle.omx", "0" * 64), root)

    def test_symlink_escape_rejected(self):
        with tempfile.TemporaryDirectory() as td, \
                tempfile.TemporaryDirectory() as outside:
            secret = pathlib.Path(outside) / "secret.omx"
            secret.write_text("x", encoding="utf-8")
            link = pathlib.Path(td) / "oracle.omx"
            try:
                link.symlink_to(secret)
            except OSError:
                self.skipTest("symlinks unavailable")
            with self.assertRaisesRegex(OmnixG1Error, "OMX-INTENT-018"):
                validate_oracle(self.manifest("oracle.omx"), td)

    def test_load_with_project_root_enforces(self):
        with tempfile.TemporaryDirectory() as td:
            with self.assertRaisesRegex(OmnixG1Error, "OMX-INTENT-017"):
                load_intent_manifest(MANIFEST, project_root=td)


class ManifestStrictTests(unittest.TestCase):
    """Finding 4: strict types/values, stable diagnostics only."""

    def assert_manifest_diag(self, text):
        with self.assertRaises(OmnixG1Error) as cm:
            load_intent_manifest(text)
        self.assertTrue(cm.exception.diagnostic.code.startswith("OMX-INTENT-"))

    def test_wrong_types_never_unhandled(self):
        for text in (None, 42, ["x"], b"\xff\xfe", "", "not = [toml",
                     MANIFEST.replace("schema_version = 1", 'schema_version = "1"'),
                     MANIFEST.replace("schema_version = 1", "schema_version = true"),
                     MANIFEST.replace('component = "payments.transfer"', "component = 3"),
                     MANIFEST.replace('risk_class = "high"', 'risk_class = "extreme"'),
                     MANIFEST.replace('allowed_effects = ["db.transaction"]',
                                      'allowed_effects = "db.transaction"'),
                     MANIFEST.replace('allowed_effects = ["db.transaction"]',
                                      'allowed_effects = ["DB Transaction"]'),
                     MANIFEST.replace('required_evidence = ["proof", "property_test"]',
                                      'required_evidence = "proof"'),
                     MANIFEST.replace('kind = "postcondition"', 'kind = "vibe"'),
                     MANIFEST.replace('description = "Total balance is conserved"',
                                      "description = 7"),
                     MANIFEST + "\nextra_field = true\n"):
            self.assert_manifest_diag(text)


class DepthAndSizeTests(unittest.TestCase):
    """Finding 5: AST/unary/binary depth, oversized reads."""

    def assert_limit_diag(self, source, **kw):
        with self.assertRaises(OmnixError) as cm:
            compile_source(source, **kw)
        self.assertTrue(cm.exception.diagnostic.code.startswith("OMX-LIMIT-"),
                        cm.exception.diagnostic.code)

    def test_deep_unary(self):
        self.assert_limit_diag("fn main(){ print(" + "-" * 5000 + "1); }")
        self.assert_limit_diag("fn main(){ print(" + "!" * 5000 + "true); }")

    def test_long_binary(self):
        self.assert_limit_diag("fn main(){ print(" + "1+" * 5000 + "1); }")

    def test_deep_blocks_and_calls(self):
        self.assert_limit_diag(
            "fn main(){ " + "if true { " * 300 + "} " * 300 + "}")
        self.assert_limit_diag(
            "fn f(x: Int) -> Int { return x; } fn main(){ print("
            + "f(" * 500 + "1" + ")" * 500 + "); }")

    def test_moderate_expression_still_ok(self):
        out = []
        run("fn main(){ print(" + "1+" * 20 + "1); }", out.append)
        self.assertEqual(out, ["21"])

    def test_string_concat_bomb_bounded(self):
        with self.assertRaises(OmnixError) as cm:
            run('fn main(){ var s="aaaaaaaaaaaaaaaa"; while true { s=s+s; } }',
                lambda _: None, limits=Limits(max_string_bytes=1024))
        self.assertEqual(cm.exception.diagnostic.code, "OMX-LIMIT-003")


class DiagnosticModeTests(unittest.TestCase):
    """Findings 6-7: all errors machine-readable; CLI arg validation."""

    def cli(self, *args):
        return subprocess.run([sys.executable, "-m", "omnix", *args],
                              cwd=ROOT, capture_output=True, text=True, encoding="utf-8", timeout=30)

    def test_all_compile_runtime_errors_have_diagnostics(self):
        for source in ("fn main(){ print(1/0); }", "fn main(){ print(nope); }",
                       "fn main(){ print(1+true); }", "@bad",
                       "fn other(){}", "fn main(){ print(9223372036854775807+1); }"):
            with self.assertRaises(OmnixError) as cm:
                run(source, lambda _: None)
            d = cm.exception.diagnostic
            self.assertIsNotNone(d)
            self.assertTrue(d.code.startswith("OMX-"))
            json.loads(d.to_json())

    def test_cli_json_runtime_and_missing_file(self):
        with tempfile.TemporaryDirectory() as td:
            bad = pathlib.Path(td) / "bad.omx"
            bad.write_text("fn main(){ print(1/0); }", encoding="utf-8")
            for args in (("run", str(bad), "--json"),
                         ("check", str(pathlib.Path(td) / "missing.omx"), "--json")):
                proc = self.cli(*args)
                self.assertEqual(proc.returncode, 1, proc.stderr)
                payload = json.loads(proc.stderr.strip().splitlines()[-1])
                self.assertTrue(payload["code"].startswith("OMX-"))

    def test_cli_zero_negative_limits(self):
        fib = str(ROOT / "examples" / "fibonacci.omx")
        for args in (("check", fib, "--max-source-bytes", "0"),
                     ("check", fib, "--max-source-bytes", "-5"),
                     ("run", fib, "--steps", "0"),
                     ("run", fib, "--steps", "-1"),
                     ("check", fib, "--max-ast-depth", "0", "--json")):
            proc = self.cli(*args)
            self.assertNotEqual(proc.returncode, 0, args)
            self.assertNotIn("Traceback", proc.stderr)
            if "--json" in args:
                self.assertEqual(json.loads(proc.stderr)["code"], "OMX-CLI-001")

    def test_cli_oversized_file_bounded(self):
        with tempfile.TemporaryDirectory() as td:
            big = pathlib.Path(td) / "big.omx"
            big.write_bytes(b" " * 100_000)
            proc = self.cli("check", str(big), "--max-source-bytes", "1000", "--json")
            self.assertEqual(proc.returncode, 1)
            self.assertEqual(json.loads(proc.stderr)["code"], "OMX-LIMIT-001")

    def test_limits_type_validation(self):
        for kw in ({"max_tokens": 0}, {"max_tokens": -1}, {"max_tokens": True},
                   {"max_tokens": "10"}, {"max_ast_depth": 0}):
            with self.assertRaisesRegex(OmnixG1Error, "OMX-LIMIT-000"):
                Limits(**kw)


class FuzzCorpusTests(unittest.TestCase):
    """Finding 8: deterministic corpus + seeded mutations, no crashes."""

    def test_retained_corpus(self):
        omx = sorted(CORPUS.glob("*.omx"))
        self.assertGreaterEqual(len(omx), 15)
        for path in omx:
            with self.subTest(case=path.name):
                with self.assertRaises(OmnixError) as cm:
                    run(path.read_bytes(), lambda _: None,
                        limits=Limits(max_string_bytes=4096))
                self.assertTrue(cm.exception.diagnostic.code.startswith("OMX-"))
        for path in sorted(CORPUS.glob("manifest_*.toml")):
            with self.subTest(case=path.name):
                with self.assertRaises(OmnixG1Error):
                    load_intent_manifest(path.read_bytes())

    def test_seeded_mutation_fuzz(self):
        rng = random.Random(20261228)
        seed = (ROOT / "examples" / "fibonacci.omx").read_bytes()
        alphabet = b'{}();=+-*/%<>!&|"fnletvarifwhilereturn0123456789 \n\x00\xff'
        for i in range(500):
            data = bytearray(seed)
            for _ in range(rng.randint(1, 12)):
                op = rng.random()
                if op < 0.5 and data:
                    data[rng.randrange(len(data))] = rng.choice(alphabet)
                elif op < 0.75:
                    data.insert(rng.randrange(len(data) + 1), rng.choice(alphabet))
                elif data:
                    del data[rng.randrange(len(data))]
            try:
                run(bytes(data), lambda _: None, steps=10_000)
            except OmnixError as e:
                self.assertTrue(e.diagnostic.code.startswith("OMX-"), (i, data))
            # Any other exception type fails this test: controlled diag only.


if __name__ == "__main__":
    unittest.main()
