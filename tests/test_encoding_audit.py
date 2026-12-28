"""Platform-encoding audit: all text IO must state UTF-8 explicitly.

Windows default locale encoding (cp1252) broke golden-vector reads
(non-ASCII in fixture). This scan fails if any Python source under
omnix/, tests/ or scripts/ does text IO without explicit UTF-8 on
the same line. Binary IO (read_bytes/write_bytes/open(..., "rb"))
is exempt. Keep text-IO calls single-line so this audit stays exact.
"""
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
NEEDLES = ("read_" + "text(", "write_" + "text(", "text=" + "True")


class EncodingAudit(unittest.TestCase):
    def test_all_text_io_explicit_utf8(self):
        offenders = []
        for base in ("omnix", "tests", "scripts"):
            for py in sorted((ROOT / base).rglob("*.py")):
                lines = py.read_text(encoding="utf-8").splitlines()
                for i, line in enumerate(lines, 1):
                    if any(n in line for n in NEEDLES) and \
                            'encoding="utf-8"' not in line and \
                            "encoding='utf-8'" not in line:
                        offenders.append(
                            f"{py.relative_to(ROOT)}:{i}: {line.strip()}")
        self.assertEqual(offenders, [])


if __name__ == "__main__":
    unittest.main()
