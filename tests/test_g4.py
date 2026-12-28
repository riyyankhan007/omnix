import unittest
from omnix import run, compile_source, OmnixError
def out(src):
    lines=[]; run(src, emit=lines.append, steps=10_000_000); return lines
class G4(unittest.TestCase):
    def test_collections(self):
        self.assertEqual(out("fn main(){var xs=[3,1,2];sort_int(xs);print(xs);}"),["[1, 2, 3]"])
    def test_record_enum_match(self):
        src="struct S{name:String,score:Int} enum Sh{Circle(Float),Empty} fn main(){var s=S{name:\"E\",score:1};s.score=2;print(s.score);}"
        self.assertEqual(out(src),["2"])
    def test_option_result(self):
        src="fn main(){let r:ResultInt=string_to_int(\"42\");match r{Ok(v)=>{print(v);}Err(e)=>{print(e);}}}"
        self.assertEqual(out(src),["42"])
    def test_uint_float(self):
        self.assertEqual(out("fn main(){print(7u+1u);print(1.5+2.25);}"),["8","3.75"])
    def test_nonexhaustive_rejected(self):
        with self.assertRaises(OmnixError):
            compile_source("fn main(){let x:OptionInt=None;match x{Some(v)=>{print(v);}}}")
    def test_bounds_trap(self):
        with self.assertRaisesRegex(OmnixError,"OMX-RUNTIME-004"):
            out("fn main(){let xs=[1];print(xs[5]);}")
if __name__=="__main__": unittest.main()
