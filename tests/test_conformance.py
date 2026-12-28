import unittest
from pathlib import Path
from omnix import run, OmnixError
FIX = Path(__file__).parent / "conformance"
class ConformanceTests(unittest.TestCase):
    def test_valid_fixtures(self):
        for omx in sorted(FIX.glob("valid_*.omx")):
            with self.subTest(fixture=omx.name):
                out=[]; run(omx.read_text(encoding="utf-8"), out.append)
                self.assertEqual("\n".join(out)+"\n",
                                 omx.with_suffix(".out").read_text(encoding="utf-8"))
    def test_invalid_fixtures(self):
        for omx in sorted(FIX.glob("invalid_*.omx")):
            with self.subTest(fixture=omx.name):
                with self.assertRaisesRegex(
                        OmnixError, omx.with_suffix(".err").read_text(encoding="utf-8").strip()):
                    run(omx.read_text(encoding="utf-8"), lambda _: None)
    def test_fixture_count(self):
        self.assertGreaterEqual(len(list(FIX.glob("*.omx"))), 8)
if __name__ == "__main__": unittest.main()
