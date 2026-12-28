"""Cross-language evidence golden vectors (Python oracle side).

Rust side: crates/omnix-compiler/tests/g2_assurance.rs reads the same file.
"""
import json
import unittest
from pathlib import Path

from omnix.g1 import canonical_evidence_bytes, make_evidence, verify_evidence

GOLDEN = Path(__file__).parent / "golden" / "evidence-vectors.json"


def decode(v):
    t = v["t"]
    if t == "null":
        return None
    if t == "bool":
        return v["v"]
    if t == "int":
        return int(v["v"])
    if t == "str":
        return v["v"]
    if t == "bytes":
        return bytes.fromhex(v["v"])
    if t == "list":
        return [decode(x) for x in v["v"]]
    if t == "map":
        return {k: decode(x) for k, x in v["v"].items()}
    raise AssertionError(t)


class GoldenVectors(unittest.TestCase):
    def test_vectors(self):
        data = json.loads(GOLDEN.read_text(encoding="utf-8"))
        self.assertEqual(data["schema_version"], 2)
        self.assertGreaterEqual(len(data["cases"]), 7)
        for case in data["cases"]:
            inputs = {k: decode(v) for k, v in case["inputs"].items()}
            self.assertEqual(
                canonical_evidence_bytes(inputs).hex(), case["canonical_hex"], case["name"]
            )
            ev = make_evidence(inputs)
            self.assertEqual(ev.digest, case["digest"], case["name"])
            self.assertEqual(ev.inputs, case["per_input"], case["name"])
            self.assertTrue(verify_evidence(ev, inputs), case["name"])


if __name__ == "__main__":
    unittest.main()
