import pathlib
import tempfile
import unittest
from omnix.core import run, OmnixError

def out(src, **kw):
    lines=[]
    run(src, emit=lines.append, **kw)
    return lines

class G4Defects(unittest.TestCase):
    def test_qa_d4_invalid_utf8_argv_none(self):
        src='fn main(){match arg(0){Some(s)=>{print(s);}None=>{print("none");}}}'
        self.assertEqual(out(src, args=['\udcff\udcfe']), ['none'])
        self.assertEqual(out(src, args=['hi']), ['hi'])
    def test_qa_d6_nbsp_rejected(self):
        src='fn main(){match string_to_int("\\u00a05"){Ok(v)=>{print(v);}Err(e)=>{print(e);}}}'
        self.assertTrue(out(src)[0].startswith('invalid integer'))
    def test_qa_d9_control_in_string_lex002(self):
        with self.assertRaises(OmnixError) as cm:
            out('fn main(){let x="a\x01b";print(x);}')
        self.assertEqual(cm.exception.diagnostic.code, 'OMX-LEX-002')
    def test_a7_errno_and_exists(self):
        # Portable fixture: a real temp dir (exists) and a missing child
        # of it. Hardcoding "/tmp" fails on Windows, where it does not
        # exist. Forward slashes are accepted by Windows file APIs and
        # need no escaping inside an Omnix string literal.
        with tempfile.TemporaryDirectory() as td:
            existing = pathlib.Path(td).as_posix()
            missing = (pathlib.Path(td) / 'nonexistent-omnix-dir').as_posix()
            src=('fn main(){match read_file("%s/x"){Ok(s)=>{print(s);}'
                 'Err(e)=>{print(e);}}print(file_exists("%s"));'
                 'print(file_exists("%s"));}') % (missing, existing, missing)
            r=out(src)
        self.assertIn('No such file or directory', r[0])
        self.assertEqual(r[1:], ['true','false'])
    def test_a6_join_limit(self):
        from omnix.g1 import Limits
        lim=Limits(max_string_bytes=5)
        with self.assertRaises(OmnixError) as cm:
            out('fn main(){var xs=["aaaa","bbbb"];print(str_join(xs,"-"));}', limits=lim)
        self.assertEqual(cm.exception.diagnostic.code, 'OMX-LIMIT-003')

if __name__=='__main__':
    unittest.main()
