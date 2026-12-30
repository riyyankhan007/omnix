"""Omnix reference frontend/oracle (0.1 frozen + G4 subset)."""
from dataclasses import dataclass
import json
import re, os, sys, math
from .g1 import Diagnostic, Limits, OmnixG1Error, check_source_limits, effect_summary

class OmnixError(Exception):
    """Every compiler/runtime error carries a stable diagnostic (AGENT-01/03)."""
    def __init__(self, message, diagnostic=None, code="OMX-COMP-001", line=1, column=1):
        if diagnostic is None:
            diagnostic = Diagnostic(code, message, "error", line, column, 0)
        super().__init__(f"{diagnostic.code}: {message}")
        self.diagnostic = diagnostic
        self.message = message

@dataclass(frozen=True)
class Token:
    kind: str
    value: str
    line: int
    col: int

    def fail(self, message, code="OMX-COMP-001"):
        raise OmnixError(f"{self.line}:{self.col}: {message}", code=code,
                         line=self.line, column=self.col)

PATTERN = re.compile(r'(?P<space>[ \t\n\r\f\v]+)|(?P<comment>//[^\n]*)|(?P<string>"(?:[^"\\\n\r]|\\.)*")|(?P<float>[0-9]+\.[0-9]+(?:[eE][+-]?[0-9]+)?)|(?P<uint>[0-9]+u)|(?P<int>[0-9]+)|(?P<id>[A-Za-z_][A-Za-z_0-9]*)|(?P<op>->|=>|==|!=|<=|>=|&&|\|\||[{}()\[\].:;,=+*/%<>!\-])')
KEYWORDS = set("fn let var if else while return true false struct enum match for in break continue".split())
TYPES = {"Int","UInt","Float","Bool","String","Unit","ListInt","ListString","ListFloat","ListBool",
"MapStringInt","MapStringString","OptionInt","OptionString","OptionFloat","OptionBool",
"ResultInt","ResultString","ResultFloat"}
def elem_of(t):
    return {"ListInt":"Int","ListString":"String","ListFloat":"Float","ListBool":"Bool"}.get(t) or (
        t[6:-1] if t.startswith("Array<") else None)
def list_of(e): return {"Int":"ListInt","String":"ListString","Float":"ListFloat","Bool":"ListBool"}.get(e)
def option_of(e): return {"Int":"OptionInt","String":"OptionString","Float":"OptionFloat","Bool":"OptionBool"}.get(e)
def option_elem(t): return {"OptionInt":"Int","OptionString":"String","OptionFloat":"Float","OptionBool":"Bool"}.get(t)
def result_of(e): return {"Int":"ResultInt","String":"ResultString","Float":"ResultFloat"}.get(e)
def result_elem(t): return {"ResultInt":"Int","ResultString":"String","ResultFloat":"Float"}.get(t)
def format_float(v):
    if math.isnan(v): return "NaN"
    if math.isinf(v): return "inf" if v>0 else "-inf"
    s=f"{v:.6f}"
    if "." in s: s=s.rstrip("0")
    if s.endswith("."): s+="0"
    return s
def display(v):
    if isinstance(v,bool): return str(v).lower()
    if isinstance(v,float): return format_float(v)
    if isinstance(v,list): return "["+", ".join(display(x) for x in v)+"]"
    if isinstance(v,dict) and "__record__" in v:
        return "("+", ".join(display(v[k]) for k in v["__fields__"])+")"
    if isinstance(v,dict):
        return "{"+", ".join(f"{k}: {display(x)}" for k,x in v.items())+"}"
    if isinstance(v,tuple) and v and v[0] in ("Some","Ok"): return f"{v[0]}({display(v[1])})"
    if isinstance(v,tuple) and v and v[0]=="None": return "None"
    if isinstance(v,tuple) and v and v[0]=="Err": return f"Err({v[1]})"
    if isinstance(v,tuple) and v and v[0]=="__uint__": return str(v[1])
    if isinstance(v,tuple) and v and v[0]=="__enum__":
        return f"Variant{v[2]}" + (f"({display(v[3])})" if v[3] is not None else "")
    return str(v)
BUILTINS = {}
def _b(name,params,result): BUILTINS[name]=(params,result)
for _n,_p,_r in [
 ("assert",["Bool"],"Unit"),("list_int",[],"ListInt"),("list_string",[],"ListString"),("list_float",[],"ListFloat"),("list_bool",[],"ListBool"),
 ("map_string_int",[],"MapStringInt"),("map_string_string",[],"MapStringString"),("range",["Int","Int"],"ListInt"),("snapshot_int",["ListInt"],"ListInt"),("snapshot_string",["ListString"],"ListString"),("snapshot_float",["ListFloat"],"ListFloat"),("snapshot_bool",["ListBool"],"ListBool"),
 ("push_int",["ListInt","Int"],"Unit"),("push_string",["ListString","String"],"Unit"),
 ("push_float",["ListFloat","Float"],"Unit"),("push_bool",["ListBool","Bool"],"Unit"),
 ("pop_int",["ListInt"],"OptionInt"),("pop_string",["ListString"],"OptionString"),
 ("get_int",["ListInt","Int"],"OptionInt"),("get_string",["ListString","Int"],"OptionString"),
 ("get_float",["ListFloat","Int"],"OptionFloat"),("get_bool",["ListBool","Int"],"OptionBool"),
 ("set_int",["ListInt","Int","Int"],"Bool"),("set_string",["ListString","Int","String"],"Bool"),
 ("remove_int",["ListInt","Int"],"OptionInt"),("remove_string",["ListString","Int"],"OptionString"),
 ("len_int",["ListInt"],"Int"),("len_string",["ListString"],"Int"),("len_float",["ListFloat"],"Int"),("len_bool",["ListBool"],"Int"),
 ("sort_int",["ListInt"],"Unit"),("sort_string",["ListString"],"Unit"),
 ("contains_int",["ListInt","Int"],"Bool"),("contains_string",["ListString","String"],"Bool"),
 ("map_put_int",["MapStringInt","String","Int"],"OptionInt"),("map_get_int",["MapStringInt","String"],"OptionInt"),
 ("map_contains_int",["MapStringInt","String"],"Bool"),("map_remove_int",["MapStringInt","String"],"OptionInt"),
 ("map_len_int",["MapStringInt"],"Int"),("map_keys_int",["MapStringInt"],"ListString"),
 ("map_put_string",["MapStringString","String","String"],"OptionString"),("map_get_string",["MapStringString","String"],"OptionString"),
 ("map_contains_string",["MapStringString","String"],"Bool"),("map_remove_string",["MapStringString","String"],"OptionString"),
 ("map_len_string",["MapStringString"],"Int"),("map_keys_string",["MapStringString"],"ListString"),
 ("str_len",["String"],"Int"),("str_bytes",["String"],"Int"),("str_slice",["String","Int","Int"],"ResultString"),
 ("str_contains",["String","String"],"Bool"),("str_split",["String","String"],"ListString"),
 ("str_join",["ListString","String"],"String"),("str_upper",["String"],"String"),("str_lower",["String"],"String"),
 ("str_trim",["String"],"String"),("str_get",["String","Int"],"OptionString"),("str_cmp",["String","String"],"Int"),
 ("int_to_string",["Int"],"String"),("uint_to_string",["UInt"],"String"),("float_to_string",["Float"],"String"),
 ("bool_to_string",["Bool"],"String"),("string_to_int",["String"],"ResultInt"),("string_to_float",["String"],"ResultFloat"),
 ("to_float",["Int"],"Float"),("to_int",["Float"],"Int"),("int_to_uint",["Int"],"UInt"),
 ("uint_to_int",["UInt"],"Int"),("uint_to_float",["UInt"],"Float"),
 ("arg_count",[],"Int"),("arg",["Int"],"OptionString"),("env",["String"],"OptionString"),
 ("read_line",[],"OptionString"),("read_file",["String"],"ResultString"),
 ("write_file",["String","String"],"ResultInt"),("append_file",["String","String"],"ResultInt"),
 ("file_exists",["String"],"Bool"),
]: _b(_n,_p,_r)
ALIASES = {
 ("len",("ListInt",)):"len_int",("len",("ListString",)):"len_string",("len",("ListFloat",)):"len_float",
 ("len",("ListBool",)):"len_bool",("len",("MapStringInt",)):"map_len_int",("len",("MapStringString",)):"map_len_string",
 ("len",("String",)):"str_len",
 ("push",("ListInt","Int")):"push_int",("push",("ListString","String")):"push_string",
 ("push",("ListFloat","Float")):"push_float",("push",("ListBool","Bool")):"push_bool",
 ("pop",("ListInt",)):"pop_int",("pop",("ListString",)):"pop_string",
 ("get",("ListInt","Int")):"get_int",("get",("ListString","Int")):"get_string",
 ("get",("MapStringInt","String")):"map_get_int",("get",("MapStringString","String")):"map_get_string",
 ("set",("ListInt","Int","Int")):"set_int",("set",("ListString","Int","String")):"set_string",
 ("remove",("ListInt","Int")):"remove_int",("remove",("ListString","Int")):"remove_string",
 ("sort",("ListInt",)):"sort_int",("sort",("ListString",)):"sort_string",
 ("contains",("ListInt","Int")):"contains_int",("contains",("ListString","String")):"contains_string",
 ("contains",("MapStringInt","String")):"map_contains_int",("contains",("MapStringString","String")):"map_contains_string",("contains",("String","String")):"str_contains",
 ("map_put",("MapStringInt","String","Int")):"map_put_int",("map_put",("MapStringString","String","String")):"map_put_string",
 ("map_get",("MapStringInt","String")):"map_get_int",("map_get",("MapStringString","String")):"map_get_string",
 ("map_contains",("MapStringInt","String")):"map_contains_int",("map_contains",("MapStringString","String")):"map_contains_string",("map_remove",("MapStringInt","String")):"map_remove_int",("map_remove",("MapStringString","String")):"map_remove_string",("map_len",("MapStringInt",)):"map_len_int",("map_len",("MapStringString",)):"map_len_string",("remove",("MapStringInt","String")):"map_remove_int",("remove",("MapStringString","String")):"map_remove_string",
 ("map_keys",("MapStringInt",)):"map_keys_int",("map_keys",("MapStringString",)):"map_keys_string",
 ("string_len",("String",)):"str_len",("string_bytes",("String",)):"str_bytes",
 ("string_slice",("String","Int","Int")):"str_slice",("string_contains",("String","String")):"str_contains",
 ("string_split",("String","String")):"str_split",("string_join",("ListString","String")):"str_join",
 ("string_upper",("String",)):"str_upper",("string_lower",("String",)):"str_lower",
 ("string_trim",("String",)):"str_trim",("string_get",("String","Int")):"str_get",
 ("string_cmp",("String","String")):"str_cmp",
}
MIN, MAX = -(2**63), 2**63-1

def lex(source):
    pos, line, col = 0, 1, 1
    out = []
    while pos < len(source):
        m = PATTERN.match(source, pos)
        if not m:
            if source[pos] == '"':
                raise OmnixError(f"{line}:{col}: unterminated string literal", code="OMX-LEX-002", line=line, column=col)
            raise OmnixError(f"{line}:{col}: unexpected character {source[pos]!r}", code="OMX-LEX-001", line=line, column=col)
        kind, value = m.lastgroup, m.group()
        if kind == "string":
            # QA-D9: validate at lex time (control chars/escapes) so
            # diagnostic precedence matches Rust lexer OMX-LEX-002.
            try:
                json.loads(value).encode("utf-8")
            except (ValueError, UnicodeError):
                raise OmnixError(f"{line}:{col}: invalid string escape or Unicode scalar", code="OMX-LEX-002", line=line, column=col)
        if kind not in ("space", "comment"):
            out.append(Token(value if kind == "op" or value in KEYWORDS else kind, value, line, col))
        if "\n" in value:
            line += value.count("\n")
            col = len(value.rsplit("\n", 1)[1]) + 1
        else:
            col += len(value)
        pos = m.end()
    return out + [Token("eof", "", line, col)]

@dataclass(frozen=True)
class Node:
    token: Token
    kind: str
    args: tuple

def node(t, kind, *args): return Node(t, kind, args)

class Parser:
    PRECEDENCE = {"||":1,"&&":2,"==":3,"!=":3,"<":4,">":4,"<=":4,">=":4,"+":5,"-":5,"*":6,"/":6,"%":6}
    def __init__(self, source, limits=None):
        self.tokens, self.i = lex(source), 0
        self.limits = limits or Limits()
        self.expr_depth = 0
        self.block_depth = 0
        self.type_names = set()
        for a,b in zip(self.tokens,self.tokens[1:]):
            if a.kind in ("struct","enum") and b.kind=="id": self.type_names.add(b.value)
    def peek(self): return self.tokens[self.i]
    def take(self):
        t = self.peek()
        if t.kind != "eof": self.i += 1
        return t
    def accept(self, kind):
        if self.peek().kind == kind: return self.take()
    def need(self, kind):
        t = self.take()
        if t.kind != kind: t.fail(f"expected {kind}, got {t.value or 'end of input'}")
        return t
    def typ(self):
        t = self.need("id")
        if t.value in TYPES or t.value in self.type_names: return t.value
        if t.value in ("List","Option","Result","Map","Array") and self.accept("<"):
            a=self.typ()
            if t.value=="List": out=list_of(a)
            elif t.value=="Option": out=option_of(a)
            elif t.value=="Result":
                self.need(","); e=self.typ()
                if e!="String": t.fail("Result error type must be String in G4",code="OMX-TYPE-001")
                out=result_of(a)
            elif t.value=="Map":
                if a!="String": t.fail("Map key must be String in G4",code="OMX-TYPE-001")
                self.need(","); v=self.typ()
                out={"Int":"MapStringInt","String":"MapStringString"}.get(v)
            else:
                self.need(","); n=self.need("int")
                if a not in ("Int","String"): t.fail("unsupported Array element type",code="OMX-TYPE-001")
                out=f"Array<{a},{int(n.value)}>"
            self.need(">")
            if not out: t.fail(f"unsupported type {t.value}<{a}>",code="OMX-TYPE-001")
            return out
        t.fail(f"unknown type {t.value}", code="OMX-TYPE-001")
    def program(self):
        funcs=[]; structs={}; enums={}
        while self.peek().kind != "eof":
            if self.accept("struct"):
                name=self.need("id"); self.need("{"); fields=[]
                while self.peek().kind!="}":
                    f=self.need("id"); self.need(":"); fields.append((f.value,self.typ()))
                    if not self.accept(","): break
                self.need("}"); structs[name.value]=fields; continue
            if self.accept("enum"):
                name=self.need("id"); self.need("{"); variants=[]
                while self.peek().kind!="}":
                    v=self.need("id"); payload=None
                    if self.accept("("): payload=self.typ(); self.need(")")
                    variants.append((v.value,payload))
                    if not self.accept(","): break
                self.need("}"); enums[name.value]=variants; continue
            t = self.need("fn")
            name = self.need("id")
            self.need("(")
            params = []
            if self.peek().kind != ")":
                while True:
                    p = self.need("id"); self.need(":"); params.append((p, self.typ()))
                    if not self.accept(","): break
            self.need(")")
            result = self.typ() if self.accept("->") else "Unit"
            requires=[]; ensures=[]
            while self.peek().kind=="id" and self.peek().value in ("requires","ensures"):
                kw=self.take(); e=self.expr()
                # side-effect free: reject calls except old(param) in ensures
                def _pure(n,allow_old):
                    if n.kind=="call":
                        if allow_old and n.args[0]=="old" and len(n.args[1])==1 and n.args[1][0].kind=="name": return
                        n.token.fail("contract expression must be side-effect free (no calls except old(param))")
                    for a in n.args:
                        if isinstance(a,Node): _pure(a,allow_old)
                        elif isinstance(a,tuple):
                            for x in a:
                                if isinstance(x,Node): _pure(x,allow_old)
                _pure(e,kw.value=="ensures")
                (requires if kw.value=="requires" else ensures).append(e)
            body=list(self.block())
            if requires or ensures:
                olds=[]
                def _old(n):
                    if n.kind=="call" and n.args[0]=="old":
                        nm=n.args[1][0].args[0]
                        if nm not in olds: olds.append(nm)
                        return node(n.token,"name",f"__old_{nm}")
                    return Node(n.token,n.kind,tuple(
                        _old(a) if isinstance(a,Node) else
                        tuple(_old(x) if isinstance(x,Node) else x for x in a) if isinstance(a,tuple) else a
                        for a in n.args))
                ensures=[_old(e) for e in ensures]
                def _assert(e): return node(e.token,"expr",node(e.token,"call","assert",(e,)))
                def _ret(stmts):
                    out=[]
                    for st in stmts:
                        if st.kind=="return" and ensures:
                            if result!="Unit":
                                out.append(node(st.token,"bind",Token("id","result",st.token.line,st.token.col),None,st.args[0],False))
                                out += [_assert(e) for e in ensures]
                                out.append(node(st.token,"return",node(st.token,"name","result")))
                            else:
                                out += [_assert(e) for e in ensures]; out.append(st)
                        elif st.kind=="if":
                            out.append(Node(st.token,"if",(st.args[0],tuple(_ret(st.args[1])),tuple(_ret(st.args[2])))))
                        elif st.kind in ("while","for"):
                            a=list(st.args); a[-1]=tuple(_ret(a[-1])); out.append(Node(st.token,st.kind,tuple(a)))
                        elif st.kind=="match":
                            out.append(Node(st.token,"match",(st.args[0],tuple((pat,tuple(_ret(b))) for pat,b in st.args[1]))))
                        else: out.append(st)
                    return out
                body=_ret(body)
                if result=="Unit": body += [_assert(e) for e in ensures]
                prefix=[node(t,"bind",Token("id",f"__old_{n}",t.line,t.col),None,node(t,"name",n),False) for n in olds]
                prefix += [_assert(e) for e in requires]
                body=prefix+body
            funcs.append(node(t, "fn", name, tuple(params), result, tuple(body)))
        return funcs, structs, enums
    def pattern(self):
        t=self.take()
        if t.kind=="id" and t.value=="_": return ("wild",None)
        if t.kind in ("true","false"): return ("bool",t.kind=="true")
        if t.kind=="int": return ("int",int(t.value))
        if t.kind=="-":
            n=self.need("int"); return ("int",-int(n.value))
        if t.kind=="string": return ("str",json.loads(t.value))
        if t.kind=="id":
            def bind():
                if self.accept("("):
                    b=self.need("id"); self.need(")")
                    return None if b.value=="_" else b.value
                return None
            if t.value in ("Some","Ok","Err"): return (t.value.lower(),bind())
            if t.value=="None": return ("none",None)
            if self.accept("."):
                v=self.need("id"); return ("variant",v.value,bind())
            if self.peek().kind=="(": return ("variant",t.value,bind())
            if t.value[:1].isupper(): return ("variant",t.value,None)
            return ("bind",t.value)
        t.fail("expected pattern")
    def block(self):
        self.block_depth += 1
        if self.block_depth > self.limits.max_ast_depth:
            self.peek().fail("block nesting depth exceeds limit", code="OMX-LIMIT-006")
        try:
            return self._block()
        finally:
            self.block_depth -= 1
    def _block(self):
        self.need("{")
        out = []
        while self.peek().kind != "}":
            if self.peek().kind == "eof": self.peek().fail("unclosed block")
            out.append(self.stmt())
        self.need("}")
        return tuple(out)
    def stmt(self):
        t = self.peek()
        if t.kind in ("let","var"):
            self.take(); name = self.need("id")
            typ = self.typ() if self.accept(":") else None
            self.need("="); expr = self.expr(); self.need(";")
            return node(t, "bind", name, typ, expr, t.kind == "var")
        if self.accept("return"):
            expr = None if self.peek().kind == ";" else self.expr()
            self.need(";"); return node(t,"return",expr)
        if self.accept("if"):
            cond = self.expr(); yes = self.block()
            if self.accept("else"):
                no = (self.stmt(),) if self.peek().kind=="if" else self.block()
            else: no = ()
            return node(t,"if",cond,yes,no)
        if self.accept("while"):
            return node(t,"while",self.expr(),self.block())
        if self.accept("for"):
            name=self.need("id"); self.need("in"); it=self.expr()
            return node(t,"for",name,it,self.block())
        if self.accept("match"):
            scrut=self.expr(); self.need("{"); arms=[]
            while self.peek().kind!="}":
                pat=self.pattern(); self.need("=>"); arms.append((pat,self.block()))
            self.need("}"); return node(t,"match",scrut,tuple(arms))
        if self.accept("break"): self.need(";"); return node(t,"break")
        if self.accept("continue"): self.need(";"); return node(t,"continue")
        if t.kind=="id" and self.tokens[self.i+1].kind=="." and self.tokens[self.i+2].kind=="id" and self.tokens[self.i+3].kind=="=":
            self.take(); self.take(); field=self.need("id"); self.need("=")
            expr=self.expr(); self.need(";"); return node(t,"field_assign",t,field.value,expr)
        if t.kind=="id" and self.tokens[self.i+1].kind=="[":
            depth=0; j=self.i+1; is_assign=False
            while j<len(self.tokens):
                k=self.tokens[j].kind
                if k=="[": depth+=1
                elif k=="]":
                    depth-=1
                    if depth==0:
                        is_assign=self.tokens[j+1].kind=="="; break
                elif k=="eof": break
                j+=1
            if is_assign:
                self.take(); self.need("["); idx=self.expr(); self.need("]"); self.need("=")
                expr=self.expr(); self.need(";"); return node(t,"index_assign",t,idx,expr)
        if t.kind == "id" and self.tokens[self.i+1].kind == "=":
            self.take(); self.take(); expr = self.expr(); self.need(";")
            return node(t,"assign",t,expr)
        expr = self.expr(); self.need(";"); return node(t,"expr",expr)
    def expr(self, minimum=1):
        self.expr_depth += 1
        if self.expr_depth > self.limits.max_expr_depth:
            self.peek().fail("expression depth exceeds limit", code="OMX-LIMIT-006")
        try:
            return self._expr(minimum)
        finally:
            self.expr_depth -= 1
    def _expr(self, minimum=1):
        t = self.take()
        if t.kind in ("!","-"):
            # Special-case the minimum signed integer literal.
            if t.kind == "-" and self.peek().kind == "int" and self.peek().value == "9223372036854775808":
                self.take(); left = node(t,"literal",MIN,"Int")
            else: left = node(t,"unary",t.kind,self.expr(7))
        elif t.kind == "(":
            left = self.expr(); self.need(")")
        elif t.kind == "int":
            if len(t.value) > 19: t.fail("integer out of range", code="OMX-TYPE-002")
            val = int(t.value)
            if val > MAX: t.fail("integer out of range", code="OMX-TYPE-002")
            left = node(t,"literal",val,"Int")
        elif t.kind == "float":
            val=float(t.value)
            if not math.isfinite(val): t.fail("float literal must be finite",code="OMX-TYPE-002")
            left=node(t,"literal",val,"Float")
        elif t.kind == "uint":
            val=int(t.value[:-1])
            if val>2**64-1: t.fail("unsigned integer out of range",code="OMX-TYPE-002")
            left=node(t,"literal",val,"UInt")
        elif t.kind == "[":
            items=[]
            if self.peek().kind!="]":
                while True:
                    items.append(self.expr())
                    if not self.accept(","): break
                    if self.peek().kind=="]": break
            self.need("]"); left=node(t,"list",tuple(items))
        elif t.kind == "match":
            scrut=self.expr(); self.need("{"); arms=[]
            while self.peek().kind!="}":
                pat=self.pattern(); self.need("=>"); arms.append((pat,self.expr()))
                if not self.accept(","): break
            self.need("}"); left=node(t,"match_expr",scrut,tuple(arms))
        elif t.kind == "string":
            try: val = json.loads(t.value); val.encode("utf-8")
            except (ValueError, UnicodeError): t.fail("invalid string escape or Unicode scalar", code="OMX-LEX-002")
            left = node(t,"literal",val,"String")
        elif t.kind in ("true","false"): left = node(t,"literal",t.kind=="true","Bool")
        elif t.kind == "id":
            if t.value in self.type_names and self.peek().kind=="{":
                self.need("{"); fields=[]
                while self.peek().kind!="}":
                    f=self.need("id"); self.need(":"); fields.append((f.value,self.expr()))
                    if not self.accept(","): break
                self.need("}"); left=node(t,"record",t.value,tuple(fields))
            elif t.value in self.type_names and self.peek().kind==".":
                self.need("."); v=self.need("id"); arg=None
                if self.accept("("): arg=self.expr(); self.need(")")
                left=node(t,"enum_ctor",t.value,v.value,arg)
            elif self.accept("("):
                args = []
                if self.peek().kind != ")":
                    while True:
                        args.append(self.expr())
                        if not self.accept(","): break
                self.need(")"); left = node(t,"call",t.value,tuple(args))
            else: left = node(t,"name",t.value)
        else: t.fail("expected expression")
        while True:
            if self.accept("["):
                idx=self.expr(); self.need("]"); left=node(t,"index",left,idx)
            elif self.accept("."):
                f=self.need("id"); left=node(t,"field",left,f.value)
            else: break
        while self.PRECEDENCE.get(self.peek().kind,0) >= minimum:
            op = self.take(); right = self.expr(self.PRECEDENCE[op.kind]+1)
            left = node(op,"binary",op.kind,left,right)
        return left

def lookup(scopes, name, t):
    for scope in reversed(scopes):
        if name in scope: return scope
    t.fail(f"undefined variable {name}", code="OMX-RESOLVE-001")

class Checker:
    def __init__(self, funcs, structs=None, enums=None):
        self.structs=structs or {}; self.enums=enums or {}; self.loop_depth=0
        self.funcs = {}
        for f in funcs:
            name, params, result, _ = f.args
            if name.value in self.funcs or name.value == "print" or name.value in BUILTINS: name.fail("duplicate or reserved function", code="OMX-RESOLVE-002")
            self.funcs[name.value] = f
        if "main" not in self.funcs: raise OmnixError("missing fn main()", code="OMX-RESOLVE-003")
        _, params, result, _ = self.funcs["main"].args
        if params or result != "Unit": raise OmnixError("main must have signature fn main() -> Unit", code="OMX-TYPE-003")
    def check(self):
        for f in self.funcs.values():
            _, params, result, body = f.args
            scope = {}
            for p, typ in params:
                if p.value in scope: p.fail("duplicate parameter")
                if typ == "Unit": p.fail("Unit parameters are not supported")
                scope[p.value] = (typ, False)
            if not self.block(body,[scope],result, nested=False) and result != "Unit":
                f.token.fail("not all paths return a value")
    def expect(self, actual, expected, t):
        if actual != expected: t.fail(f"expected {expected}, got {actual}")
    def block(self, body, scopes, result, nested=True):
        if nested: scopes = scopes+[{}]
        returned = False
        for s in body:
            if returned: s.token.fail("unreachable statement")
            a = s.args
            if s.kind == "bind":
                name, declared, expr, mutable = a
                if name.value in scopes[-1]: name.fail("duplicate variable")
                typ = self.expr(expr,scopes,declared)
                if declared: self.expect(typ,declared,name)
                if typ == "Unit": name.fail("cannot bind Unit")
                scopes[-1][name.value] = (typ,mutable)
            elif s.kind == "assign":
                name, expr = a
                typ, mutable = lookup(scopes,name.value,name)[name.value]
                if not mutable: name.fail("cannot assign to immutable binding")
                self.expect(self.expr(expr,scopes,typ),typ,name)
            elif s.kind == "return":
                self.expect(self.expr(a[0],scopes,result) if a[0] else "Unit",result,s.token)
                returned = True
            elif s.kind in ("if","while"):
                self.expect(self.expr(a[0],scopes),"Bool",s.token)
                if s.kind=="while":
                    self.loop_depth+=1
                    try: yes=self.block(a[1],scopes,result)
                    finally: self.loop_depth-=1
                else:
                    yes = self.block(a[1],scopes,result)
                if s.kind == "if":
                    no = self.block(a[2],scopes,result); returned = yes and no
            elif s.kind=="for":
                name,it,body=a; ity=self.expr(it,scopes); elem=elem_of(ity)
                if not elem: s.token.fail("for requires a list/array")
                scopes.append({name.value:(elem,False)})
                self.loop_depth+=1
                try: self.block(body,scopes,result,nested=False)
                finally: self.loop_depth-=1; scopes.pop()
            elif s.kind=="match":
                scrut,arms=a; sty=self.expr(scrut,scopes)
                self.exhaustive([p for p,_ in arms],sty,s.token)
                returned=bool(arms)
                for pat,body in arms:
                    scopes.append({})
                    try:
                        b=self.pattern_type(pat,sty,s.token)
                        if b: scopes[-1][b[0]]=(b[1],False)
                        returned=self.block(body,scopes,result,nested=False) and returned
                    finally: scopes.pop()
            elif s.kind in ("break","continue"):
                if self.loop_depth==0: s.token.fail(f"{s.kind} outside loop")
            elif s.kind=="field_assign":
                name,field,expr=a
                typ,mutable=lookup(scopes,name.value,name)[name.value]
                if not mutable: name.fail("field assignment requires var binding")
                fields=dict(self.structs.get(typ,[]))
                if field not in fields: name.fail(f"unknown field {field}")
                self.expect(self.expr(expr,scopes,fields[field]),fields[field],name)
            elif s.kind=="index_assign":
                name,idx,expr=a
                typ,mutable=lookup(scopes,name.value,name)[name.value]
                elem=elem_of(typ)
                if elem not in ("Int","String"): name.fail("index assignment supports Int/String lists in G4")
                self.expect(self.expr(idx,scopes),"Int",name)
                self.expect(self.expr(expr,scopes,elem),elem,name)
            else: self.expr(a[0],scopes)
        return returned
    def pattern_type(self,pat,sty,t):
        kind=pat[0]
        if kind=="wild": return None
        if kind=="bind": return (pat[1],sty)
        if kind=="bool": self.expect(sty,"Bool",t); return None
        if kind=="int": self.expect(sty,"Int",t); return None
        if kind=="str": self.expect(sty,"String",t); return None
        if kind=="some":
            e=option_elem(sty)
            if not e: t.fail("Some pattern on non-Option")
            return (pat[1],e) if pat[1] else None
        if kind=="none":
            if not option_elem(sty): t.fail("None pattern on non-Option")
            return None
        if kind=="ok":
            e=result_elem(sty)
            if not e: t.fail("Ok pattern on non-Result")
            return (pat[1],e) if pat[1] else None
        if kind=="err":
            if not result_elem(sty): t.fail("Err pattern on non-Result")
            return (pat[1],"String") if pat[1] else None
        if kind=="variant":
            variants=dict(self.enums.get(sty,[]))
            if pat[1] not in variants: t.fail(f"unknown variant {pat[1]}")
            payload=variants[pat[1]]
            if payload and pat[2]: return (pat[2],payload)
            if not payload and pat[2]: t.fail("unit variant cannot bind")
            return None
        t.fail("invalid pattern")
    def exhaustive(self,pats,sty,t):
        if any(p[0] in ("wild","bind") for p in pats): return
        ok=False
        if sty=="Bool": ok={p[1] for p in pats if p[0]=="bool"}=={True,False}
        elif option_elem(sty): ok={"some","none"}<={p[0] for p in pats}
        elif result_elem(sty): ok={"ok","err"}<={p[0] for p in pats}
        elif sty in self.enums:
            ok={v for v,_ in self.enums[sty]}<={p[1] for p in pats if p[0]=="variant"}
        if not ok: t.fail("non-exhaustive match: add missing arms or _")
    def expr(self,e,scopes,expected=None):
        a=e.args; t=e.token
        if e.kind == "literal":
            if a[1]=="Int" and expected in ("UInt","Float") and a[0]>=0:
                object.__setattr__(e,"args",(a[0],expected))
                return expected
            return a[1]
        if e.kind == "name":
            if a[0]=="None":
                if not expected or not option_elem(expected):
                    t.fail("None needs a declared Option type")
                return expected
            return lookup(scopes,a[0],t)[a[0]][0]
        if e.kind == "list":
            elem_expected=elem_of(expected) if expected else None
            if not a[0] and not elem_expected:
                t.fail("empty list needs a declared type, e.g. let xs: List<Int> = [];")
            types=[self.expr(x,scopes,elem_expected) for x in a[0]]
            elem=elem_expected or types[0]
            for ty in types: self.expect(ty,elem,t)
            if expected and expected.startswith("Array<"):
                n=int(expected.rsplit(",",1)[1][:-1])
                if len(types)!=n: t.fail(f"array literal has {len(types)} elements, type requires {n}")
                return expected
            out=list_of(elem)
            if not out: t.fail("list element type not supported in G4")
            return out
        if e.kind == "index":
            bt=self.expr(a[0],scopes); self.expect(self.expr(a[1],scopes),"Int",t)
            if bt=="String": return "OptionString"
            elem=elem_of(bt)
            if not elem: t.fail("indexing requires list/array/String")
            return elem
        if e.kind == "field":
            bt=self.expr(a[0],scopes); fields=dict(self.structs.get(bt,[]))
            if a[1] not in fields: t.fail(f"unknown field {a[1]}")
            return fields[a[1]]
        if e.kind == "record":
            fields=self.structs.get(a[0])
            if fields is None: t.fail(f"unknown record {a[0]}")
            given=dict(a[1])
            if len(given)!=len(fields) or set(given)!={f for f,_ in fields}:
                t.fail("record literal must provide every field exactly once")
            for fname,fty in fields:
                self.expect(self.expr(given[fname],scopes,fty),fty,t)
            return a[0]
        if e.kind == "enum_ctor":
            variants=dict(self.enums.get(a[0],[]))
            if a[1] not in variants: t.fail(f"unknown variant {a[1]}")
            payload=variants[a[1]]
            if payload and a[2] is not None:
                self.expect(self.expr(a[2],scopes,payload),payload,t)
            elif payload or a[2] is not None:
                t.fail("variant payload mismatch")
            return a[0]
        if e.kind == "match_expr":
            sty=self.expr(a[0],scopes)
            self.exhaustive([p for p,_ in a[1]],sty,t)
            result=expected
            for pat,body in a[1]:
                scopes.append({})
                try:
                    b=self.pattern_type(pat,sty,t)
                    if b: scopes[-1][b[0]]=(b[1],False)
                    ty=self.expr(body,scopes,result)
                finally: scopes.pop()
                if result is None: result=ty
                else: self.expect(ty,result,t)
            if result is None: t.fail("match with no arms")
            return result
        if e.kind == "call":
            name, args = a
            if name in ("Some","Ok"):
                if len(args)!=1: t.fail(f"{name} expects one argument")
                elem_expected=(option_elem(expected) if name=="Some" else result_elem(expected)) if expected else None
                ty=self.expr(args[0],scopes,elem_expected)
                out=option_of(ty) if name=="Some" else result_of(ty)
                if not out: t.fail(f"{name} payload type not supported in G4")
                return out
            if name=="Err":
                if not expected or not result_elem(expected):
                    t.fail("Err needs a declared Result type")
                if len(args)!=1: t.fail("Err expects one String argument")
                self.expect(self.expr(args[0],scopes),"String",t)
                return expected
            types = [self.expr(x,scopes) for x in args]
            if name == "print":
                if len(types)!=1 or types[0]=="Unit": t.fail("print expects one non-Unit value")
                return "Unit"
            canon=name if name in BUILTINS else ALIASES.get((name,tuple(types)))
            if canon:
                params,result=BUILTINS[canon]
                # Array locals are list-backed for len/index-style builtins.
                norm=[{"Array<Int,0>":"ListInt"}.get(x,x) for x in types]
                norm=["ListInt" if x.startswith("Array<Int,") else "ListString" if x.startswith("Array<String,") else x for x in types]
                if norm!=params: t.fail(f"invalid arguments for {name}")
                return result
            if name not in self.funcs: t.fail(f"unknown function {name}")
            _, params, result, _ = self.funcs[name].args
            if types != [p[1] for p in params]: t.fail(f"invalid arguments for {name}")
            return result
        if e.kind == "unary":
            op, expr = a; ty=self.expr(expr,scopes)
            if op=="!" and ty=="Bool": return "Bool"
            if op=="-" and ty in ("Int","Float"): return ty
            t.fail(f"unary {op} not supported for {ty}")
        op,x,y=a; l,r=self.expr(x,scopes),self.expr(y,scopes)
        self.expect(r,l,t)
        if op in ("&&","||"): self.expect(l,"Bool",t); return "Bool"
        if op in ("==","!="):
            if l not in ("Int","UInt","Float","Bool","String"):
                t.fail("equality supports Int/UInt/Float/Bool/String in G4")
            return "Bool"
        if op=="+" and l=="String": return "String"
        if op in ("<",">","<=",">="):
            if l not in ("Int","UInt","Float","String"):
                t.fail("comparison supports Int/UInt/Float/String")
            return "Bool"
        if l not in ("Int","UInt","Float"): t.fail("arithmetic supports Int/UInt/Float")
        if op=="%" and l=="Float": t.fail("% not supported for Float")
        return l

class Returned(Exception):
    def __init__(self,value): self.value=value
class BreakLoop(Exception): pass
class ContinueLoop(Exception): pass

def checked(v,t):
    if not MIN <= v <= MAX: t.fail("integer overflow", code="OMX-RUNTIME-001")
    return v

def _io_reason(e):
    import errno as _e
    return {_e.ENOENT:"No such file or directory",_e.EACCES:"Permission denied",_e.EPERM:"Permission denied",_e.EEXIST:"File exists",_e.EINVAL:"Invalid argument",_e.EISDIR:"Is a directory",_e.ENOTDIR:"Not a directory"}.get(e.errno,"I/O error")
class Runtime:
    # Execution-step semantics (QA-D10, docs/G4-D10.md): one step is
    # charged, before the charged action, for (a) entry into a user
    # function call including main (call-depth check first), (b) each
    # while-condition evaluation including the final false one, and
    # (c) each for-iteration test: one per element begun plus one final
    # exhaustion test when the loop completes without break/return.
    # Statements, expressions, builtins and print charge nothing. The
    # Rust MIR interpreter charges the identical events (call entry and
    # loop-header entry), so stdout before an OMX-LIMIT-007 trap is
    # identical in both engines for every budget. This bounds total
    # work by O(steps x program size): straight-line code is bounded by
    # source size, and every repetition passes a charged loop test or
    # call. It is a development safeguard, not a sandbox.
    def __init__(self, funcs, emit=print, steps=1_000_000, limits=None, structs=None, enums=None, args=None):
        if isinstance(steps,bool) or not isinstance(steps,int) or steps<=0: raise OmnixError('steps must be a positive integer', code='OMX-LIMIT-000')
        self.funcs=funcs; self.emit=emit; self.steps=steps; self.depth=0; self.limits=limits or Limits()
        self.structs=structs or {}; self.enums=enums or {}
        # QA-D4: sanitize argv at boundary: surrogateescape/invalid
        # UTF-8 args become None, matching native/MIR arg().
        self.args=[]
        for _a in (args or []):
            if _a is None: self.args.append(None); continue
            try: _a.encode('utf-8'); self.args.append(_a)
            except (UnicodeEncodeError, AttributeError): self.args.append(None)
        self.alloc_bytes=0
    def tick(self,t):
        self.steps-=1
        if self.steps<0: t.fail("execution step limit exceeded", code="OMX-LIMIT-007")
    def call(self,name,args,t):
        if name=="print":
            v=args[0]; self.emit(display(v)); return None
        f=self.funcs[name]; _,params,_,body=f.args
        if self.depth>=64: t.fail("call depth limit exceeded", code="OMX-LIMIT-007")
        self.tick(t)
        self.depth+=1
        try:
            self.block(body,[{p[0].value:v for p,v in zip(params,args)}],False)
        except Returned as ret: return ret.value
        finally: self.depth-=1
    def block(self,body,scopes,nested=True):
        if nested: scopes=scopes+[{}]
        for s in body:
            a=s.args
            if s.kind=="bind": scopes[-1][a[0].value]=self.expr(a[2],scopes)
            elif s.kind=="assign": lookup(scopes,a[0].value,a[0])[a[0].value]=self.expr(a[1],scopes)
            elif s.kind=="return": raise Returned(self.expr(a[0],scopes) if a[0] else None)
            elif s.kind=="if": self.block(a[1] if self.expr(a[0],scopes) else a[2],scopes)
            elif s.kind=="while":
                while True:
                    self.tick(s.token)
                    if not self.expr(a[0],scopes): break
                    try: self.block(a[1],scopes)
                    except ContinueLoop: continue
                    except BreakLoop: break
            elif s.kind=="for":
                name,it,body=a; broke=False
                for v in list(self.expr(it,scopes)):
                    self.tick(s.token)
                    scopes.append({name.value:v})
                    try: self.block(body,scopes,nested=False)
                    except ContinueLoop: pass
                    except BreakLoop: broke=True; scopes.pop(); break
                    scopes.pop()
                if not broke: self.tick(s.token)
            elif s.kind=="match":
                scrut,arms=a; v=self.expr(scrut,scopes)
                for pat,body in arms:
                    bound=self.match_pattern(pat,v)
                    if bound is not None:
                        scopes.append(bound)
                        try: self.block(body,scopes,nested=False)
                        finally: scopes.pop()
                        break
            elif s.kind=="break": raise BreakLoop()
            elif s.kind=="continue": raise ContinueLoop()
            elif s.kind=="field_assign":
                name,field,expr=a
                lookup(scopes,name.value,name)[name.value][field]=self.expr(expr,scopes)
            elif s.kind=="index_assign":
                name,idx,expr=a; lst=lookup(scopes,name.value,name)[name.value]
                i=self.expr(idx,scopes)
                if i<0 or i>=len(lst): s.token.fail("index out of bounds",code="OMX-RUNTIME-004")
                lst[i]=self.expr(expr,scopes)
            else: self.expr(a[0],scopes)
    def match_pattern(self,pat,v):
        kind=pat[0]
        if kind=="wild": return {}
        if kind=="bind": return {pat[1]:v}
        if kind in ("bool","int","str"): return {} if v==pat[1] and type(v)==type(pat[1]) else None
        if kind=="some":
            return ({pat[1]:v[1]} if pat[1] else {}) if isinstance(v,tuple) and v[0]=="Some" else None
        if kind=="none": return {} if v==("None",) else None
        if kind=="ok":
            return ({pat[1]:v[1]} if pat[1] else {}) if isinstance(v,tuple) and v[0]=="Ok" else None
        if kind=="err":
            return ({pat[1]:v[1]} if pat[1] else {}) if isinstance(v,tuple) and v[0]=="Err" else None
        if kind=="variant":
            if isinstance(v,tuple) and v[0]=="__enum__" and v[4]==pat[1]:
                return {pat[2]:v[3]} if pat[2] else {}
            return None
        return None
    def builtin(self,name,args,t):
        # A6 allocation budget + string limit on all producers.
        self.alloc_bytes += 64 + sum(len(x.encode('utf-8')) if isinstance(x,str) else 8*len(x) if isinstance(x,(list,dict)) else 16 for x in args)//16
        if self.alloc_bytes > 256*1024*1024: t.fail("allocation budget exceeded",code="OMX-LIMIT-003")
        r=self._builtin_impl(name,args,t)
        def _over(v):
            if isinstance(v,str): return len(v.encode('utf-8'))>self.limits.max_string_bytes
            if isinstance(v,list): return any(_over(x) for x in v)
            if isinstance(v,tuple) and v and v[0] in ("Some","Ok"): return _over(v[1])
            return False
        if _over(r):
            if name=="read_file": return ("Err","string size limit exceeded")
            t.fail("string size limit exceeded",code="OMX-LIMIT-003")
        self.alloc_bytes += len(r.encode('utf-8')) if isinstance(r,str) else 8*len(r) if isinstance(r,(list,dict)) else 16
        return r
    def _builtin_impl(self,name,args,t):
        if name=="assert":
            if args[0] is not True: t.fail("contract assertion failed",code="OMX-CONTRACT-001")
            return None
        a=args
        def some(v): return ("Some",v)
        def ok(v): return ("Ok",v)
        def err(e): return ("Err",e)
        if name in ("list_int","list_string","list_float","list_bool"): return []
        if name in ("map_string_int","map_string_string"): return {}
        if name=="range":
            if a[1]>a[0] and a[1]-a[0]>10_000_000: t.fail("range too large",code="OMX-LIMIT-003")
            return list(range(a[0],a[1]))
        if name.startswith("push_"): a[0].append(a[1]); return None
        if name.startswith("pop_"): return some(a[0].pop()) if a[0] else ("None",)
        if name.startswith("get_"):
            return some(a[0][a[1]]) if 0<=a[1]<len(a[0]) else ("None",)
        if name.startswith("set_"):
            if 0<=a[1]<len(a[0]): a[0][a[1]]=a[2]; return True
            return False
        if name.startswith("remove_") and not name.startswith("map_"):
            return some(a[0].pop(a[1])) if 0<=a[1]<len(a[0]) else ("None",)
        if name.startswith("len_"): return len(a[0])
        if name.startswith("sort_"): a[0].sort(); return None
        if name.startswith("contains_"): return a[1] in a[0]
        if name.startswith("map_put"):
            old=a[0].get(a[1]); had=a[1] in a[0]; a[0][a[1]]=a[2]
            return some(old) if had else ("None",)
        if name.startswith("map_get"): return some(a[0][a[1]]) if a[1] in a[0] else ("None",)
        if name.startswith("map_contains"): return a[1] in a[0]
        if name.startswith("map_remove"):
            return some(a[0].pop(a[1])) if a[1] in a[0] else ("None",)
        if name.startswith("map_len"): return len(a[0])
        if name.startswith("map_keys"): return list(a[0].keys())
        if name=="str_len": return len(a[0])
        if name=="str_bytes": return len(a[0].encode("utf-8"))
        if name=="str_slice":
            return ok(a[0][a[1]:a[2]]) if 0<=a[1]<=a[2]<=len(a[0]) else err("slice out of bounds")
        if name=="str_contains": return a[1] in a[0]
        if name=="str_split": return list(a[0]) if a[1]=="" else a[0].split(a[1])
        if name=="str_join": return a[1].join(a[0])
        if name=="str_upper": return "".join(chr(ord(c)-32) if "a"<=c<="z" else c for c in a[0])
        if name=="str_lower": return "".join(chr(ord(c)+32) if "A"<=c<="Z" else c for c in a[0])
        if name=="str_trim": return a[0].strip(" \t\n\r\x0b\x0c\x85\xa0\u1680\u2000\u2001\u2002\u2003\u2004\u2005\u2006\u2007\u2008\u2009\u200a\u2028\u2029\u202f\u205f\u3000")
        if name=="str_get": return some(a[0][a[1]]) if 0<=a[1]<len(a[0]) else ("None",)
        if name=="str_cmp": return (a[0]>a[1])-(a[0]<a[1])
        if name=="int_to_string": return str(a[0])
        if name=="uint_to_string": return str(a[0][1])
        if name=="float_to_string": return format_float(a[0])
        if name=="bool_to_string": return str(a[0]).lower()
        if name=="string_to_int":
            v=a[0].strip(" \t\n\r")
            if not re.fullmatch(r"[+-]?[0-9]+",v): return err(f"invalid integer: {a[0]}")
            n=int(v)
            return ok(n) if MIN<=n<=MAX else err(f"invalid integer: {a[0]}")
        if name=="string_to_float":
            v=a[0].strip(" \t\n\r")
            if not re.fullmatch(r"[+-]?([0-9]+(\.[0-9]*)?|\.[0-9]+)([eE][+-]?[0-9]+)?",v): return err(f"invalid float: {a[0]}")
            n=float(v)
            return ok(n) if math.isfinite(n) else err(f"invalid float: {a[0]}")
        if name=="to_float": return float(a[0])
        if name=="to_int":
            if not math.isfinite(a[0]) or a[0]>=2**63 or a[0]<-(2**63):
                t.fail("float to int conversion out of range",code="OMX-RUNTIME-001")
            return int(a[0])
        if name=="int_to_uint":
            if a[0]<0: t.fail("negative to UInt conversion",code="OMX-RUNTIME-001")
            return ("__uint__",a[0])
        if name=="uint_to_int":
            if a[0][1]>MAX: t.fail("UInt to Int conversion out of range",code="OMX-RUNTIME-001")
            return a[0][1]
        if name=="uint_to_float": return float(a[0][1])
        if name in ("snapshot_int","snapshot_string","snapshot_float","snapshot_bool"): return list(a[0])
        if name=="arg_count": return len(self.args)
        if name=="arg": return some(self.args[a[0]]) if 0<=a[0]<len(self.args) and self.args[a[0]] is not None else ("None",)
        if name=="env":
            v=os.environb.get(a[0].encode())
            if v is None: return ("None",)
            try: return some(v.decode("utf-8"))
            except UnicodeDecodeError: return ("None",)
        if name=="read_line":
            raw=sys.stdin.buffer.readline()
            if not raw: return ("None",)
            try: line=raw.decode("utf-8")
            except UnicodeDecodeError: return ("None",)
            return some(line[:-1].removesuffix("\r") if line.endswith("\n") else line)
        if name=="read_file":
            if "\x00" in a[0]: return err("path contains NUL")
            try:
                with open(a[0],"rb") as f: data=f.read()
            except OSError as e:
                return err(f"cannot read {a[0]}: {_io_reason(e)}")
            try: return ok(data.decode("utf-8"))
            except UnicodeDecodeError: return err(f"file is not valid UTF-8: {a[0]}")
        if name in ("write_file","append_file"):
            if "\x00" in a[0]: return err("path contains NUL")
            try:
                with open(a[0],"wb" if name=="write_file" else "ab") as f:
                    f.write(a[1].encode("utf-8"))
                return ok(len(a[1].encode("utf-8")))
            except OSError as e:
                return err(f"cannot write {a[0]}: {_io_reason(e)}")
        if name=="file_exists": return False if "\x00" in a[0] else os.path.exists(a[0])
        t.fail(f"unknown builtin {name}",code="OMX-RUNTIME-003")
    def expr(self,e,scopes):
        t=e.token; a=e.args
        if e.kind=="literal": return ("__uint__",a[0]) if a[1]=="UInt" else a[0]
        if e.kind=="name":
            if a[0]=="None": return ("None",)
            return lookup(scopes,a[0],t)[a[0]]
        if e.kind=="list": return [self.expr(x,scopes) for x in a[0]]
        if e.kind=="index":
            base=self.expr(a[0],scopes); i=self.expr(a[1],scopes)
            if isinstance(base,str):
                return ("Some",base[i]) if 0<=i<len(base) else ("None",)
            if i<0 or i>=len(base): t.fail("index out of bounds",code="OMX-RUNTIME-004")
            return base[i]
        if e.kind=="field": return self.expr(a[0],scopes)[a[1]]
        if e.kind=="record":
            rec={"__record__":a[0],"__fields__":[f for f,_ in self.structs[a[0]]]}
            for fname,fe in a[1]: rec[fname]=self.expr(fe,scopes)
            return rec
        if e.kind=="enum_ctor":
            variants=self.enums[a[0]]
            tag=[v for v,_ in variants].index(a[1])
            payload=self.expr(a[2],scopes) if a[2] is not None else None
            return ("__enum__",a[0],tag,payload,a[1])
        if e.kind=="match_expr":
            v=self.expr(a[0],scopes)
            for pat,body in a[1]:
                bound=self.match_pattern(pat,v)
                if bound is not None:
                    scopes.append(bound)
                    try: return self.expr(body,scopes)
                    finally: scopes.pop()
            t.fail("non-exhaustive match",code="OMX-RUNTIME-003")
        if e.kind=="call":
            name,args=a
            if name=="Some": return ("Some",self.expr(args[0],scopes))
            if name=="Ok": return ("Ok",self.expr(args[0],scopes))
            if name=="Err": return ("Err",self.expr(args[0],scopes))
            vals=[self.expr(x,scopes) for x in args]
            if name=="print": return self.call(name,vals,t)
            if name in BUILTINS: return self.builtin(name,vals,t)
            # alias resolution by value shape mirrors checker types
            for (alias,types),canon in ALIASES.items():
                if alias==name and len(types)==len(vals):
                    return self.builtin(canon,vals,t)
            return self.call(name,vals,t)
        if e.kind=="unary":
            v=self.expr(a[1],scopes)
            if a[0]=="!": return not v
            return -v if isinstance(v,float) else checked(-v,t)
        op,x,y=a; l=self.expr(x,scopes)
        if op=="&&": return l and self.expr(y,scopes)
        if op=="||": return l or self.expr(y,scopes)
        r=self.expr(y,scopes)
        if isinstance(l,tuple) and l and l[0]=="__uint__":
            x,yv=l[1],r[1]
            if op in ("==","!=","<",">","<=",">="):
                return {"==":x==yv,"!=":x!=yv,"<":x<yv,">":x>yv,"<=":x<=yv,">=":x>=yv}[op]
            if op in ("/","%") and yv==0: t.fail("division by zero",code="OMX-RUNTIME-002")
            v={"+":x+yv,"-":x-yv,"*":x*yv,"/":x//yv if yv else 0,"%":x%yv if yv else 0}[op]
            if not 0<=v<=2**64-1: t.fail("integer overflow",code="OMX-RUNTIME-001")
            return ("__uint__",v)
        if isinstance(l,float):
            if op in ("==","!=","<",">","<=",">="):
                return {"==":l==r,"!=":l!=r,"<":l<r,">":l>r,"<=":l<=r,">=":l>=r}[op]
            return {"+":l+r,"-":l-r,"*":l*r,"/":l/r if r!=0 else (math.inf if l>0 else -math.inf if l<0 else math.nan)}[op]
        if op in ("/","%"):
            if r==0: t.fail("division by zero", code="OMX-RUNTIME-002")
            q=checked((abs(l)//abs(r))*(-1 if (l<0)!=(r<0) else 1),t)
            return q if op=="/" else l-q*r
        if op=="+":
            if isinstance(l,str):
                if len(l.encode('utf-8'))+len(r.encode('utf-8')) > self.limits.max_string_bytes: t.fail("string size limit exceeded", code="OMX-LIMIT-003")
                return l+r
            return checked(l+r,t)
        if op=="-": return checked(l-r,t)
        if op=="*": return checked(l*r,t)
        return {"==":lambda:l==r,"!=":lambda:l!=r,"<":lambda:l<r,">":lambda:l>r,"<=":lambda:l<=r,">=":lambda:l>=r}[op]()

def _check_ast_depth(funcs, limits):
    """Iterative AST depth check (long binary chains build deep left trees
    without parser recursion; checker/runtime must never RecursionError)."""
    for f in funcs.values() if isinstance(funcs, dict) else funcs:
        stack = [(f, 1)]
        while stack:
            node_, depth = stack.pop()
            if depth > limits.max_ast_depth:
                node_.token.fail("AST depth exceeds limit", code="OMX-LIMIT-006")
            for arg in node_.args:
                if isinstance(arg, Node):
                    stack.append((arg, depth + 1))
                elif isinstance(arg, tuple):
                    stack.extend((x, depth + 1) for x in arg if isinstance(x, Node))

_LAST_DECLS={}
def compile_source(source, limits=None):
    """Check source under SEC-02/COMP-12 limits, then parse+check.

    Accepts str or UTF-8 bytes; invalid UTF-8/NUL/surrogates and limit
    breaches raise OmnixError carrying a stable-code diagnostic.
    """
    try:
        stats = check_source_limits(source, limits or Limits())
    except OmnixG1Error as e:
        raise OmnixError(str(e), diagnostic=e.diagnostic) from e
    if isinstance(source, (bytes, bytearray)):
        source = bytes(source).decode("utf-8")
    lim = limits or Limits()
    try:
        funcs, structs, enums = Parser(source, lim).program()
        _check_ast_depth(funcs, lim)
        checker=Checker(funcs, structs, enums); checker.check()
    except RecursionError:
        raise OmnixError("recursion depth exceeded during compilation",
                         code="OMX-LIMIT-006")
    checker.stats = stats
    checker.effects = effect_summary(source)
    checker.funcs_structs = structs; checker.funcs_enums = enums
    _LAST_DECLS.clear(); _LAST_DECLS.update(structs=structs, enums=enums)
    return checker.funcs

def run(source, emit=print, steps=1_000_000, limits=None, args=None):
    funcs=compile_source(source, limits=limits)
    try:
        Runtime(funcs,emit,steps,limits=limits,structs=_LAST_DECLS.get("structs"),
                enums=_LAST_DECLS.get("enums"),args=args).call("main",[],funcs["main"].token)
    except RecursionError:
        raise OmnixError("recursion depth exceeded during execution",
                         code="OMX-LIMIT-007")
