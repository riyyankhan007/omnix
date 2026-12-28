import unittest
from omnix import run, compile_source, OmnixError

class LanguageTests(unittest.TestCase):
    def output(self, body, prefix=""):
        out=[]
        run(prefix+" fn main() {"+body+"}",out.append)
        return out

    def test_arithmetic(self): self.assertEqual(self.output("print(2+3*4);"),["14"])
    def test_grouping(self): self.assertEqual(self.output("print((2+3)*4);"),["20"])
    def test_division(self): self.assertEqual(self.output("print(-7/3); print(-7%3);"),["-2","-1"])
    def test_string(self): self.assertEqual(self.output('print("a"+"b");'),["ab"])
    def test_bool(self): self.assertEqual(self.output("print(!false && 3 < 4);"),["true"])
    def test_short_circuit(self): self.assertEqual(self.output("print(false && 1/0 == 0); print(true || 1/0 == 0);"),["false","true"])
    def test_functions(self): self.assertEqual(self.output("print(add(2,3));","fn add(a:Int,b:Int)->Int {return a+b;}"),["5"])
    def test_forward_call(self): self.assertEqual(self.output("print(a());","fn a()->Int {return b();} fn b()->Int {return 7;}"),["7"])
    def test_recursion(self): self.assertEqual(self.output("print(f(5));","fn f(n:Int)->Int { if n==0 {return 1;} else {return n*f(n-1);} }"),["120"])
    def test_loop(self): self.assertEqual(self.output("var n=0; while n<5 {n=n+1;} print(n);"),["5"])
    def test_shadow(self): self.assertEqual(self.output("let x=1; if true {let x=2; print(x);} print(x);"),["2","1"])
    def test_min_int(self): self.assertEqual(self.output("print(-9223372036854775808);"),["-9223372036854775808"])
    def test_comment(self): self.assertEqual(self.output("// hello\nprint(1);"),["1"])
    def test_unicode(self): self.assertEqual(self.output('print("世界");'),["世界"])
    def test_bad_types(self):
        for body in ['let x:Int="s";','print(1+true);','if 1 {}','var x=1; x=false;','print(print(1));']:
            with self.subTest(body=body), self.assertRaises(OmnixError): self.output(body)
    def test_immutable(self):
        with self.assertRaisesRegex(OmnixError,"immutable"): self.output("let x=1; x=2;")
    def test_undefined(self):
        with self.assertRaisesRegex(OmnixError,"undefined"): self.output("print(x);")
    def test_duplicate(self):
        with self.assertRaisesRegex(OmnixError,"duplicate"): self.output("let x=1; let x=2;")
    def test_bad_return(self):
        with self.assertRaisesRegex(OmnixError,"not all paths"): compile_source("fn f()->Int {} fn main() {}")
    def test_invalid_call(self):
        with self.assertRaisesRegex(OmnixError,"invalid arguments"): self.output("f(true);","fn f(a:Int) {}")
    def test_overflow(self):
        with self.assertRaisesRegex(OmnixError,"overflow"): self.output("print(9223372036854775807+1);")
    def test_div_zero(self):
        with self.assertRaisesRegex(OmnixError,"division by zero"): self.output("print(1/0);")
    def test_step_limit(self):
        with self.assertRaisesRegex(OmnixError,"step limit"): run("fn main(){while true {}}",steps=100)
    def test_unreachable(self):
        with self.assertRaisesRegex(OmnixError,"unreachable"): self.output("return; print(1);")
    def test_unclosed_block(self):
        with self.assertRaisesRegex(OmnixError,"unclosed block"): compile_source("fn main(){")
    def test_main_signature(self):
        with self.assertRaisesRegex(OmnixError,"signature"): compile_source("fn main(x:Int) {}")
    def test_no_partial_output_on_static_error(self):
        out=[]
        with self.assertRaises(OmnixError): run("fn main(){print(1); print(false+1);}",out.append)
        self.assertEqual(out,[])
    def test_depth_limit(self):
        with self.assertRaisesRegex(OmnixError,"depth limit"): self.output("f();","fn f(){f();}")
    def test_lex_error(self):
        with self.assertRaisesRegex(OmnixError,"unexpected character"): self.output("@")
    def test_invalid_escape(self):
        with self.assertRaisesRegex(OmnixError,"invalid string"): self.output(r'print("\q");')

if __name__=="__main__": unittest.main()
