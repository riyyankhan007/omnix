"""Omnix 0.1 reference frontend and deterministic interpreter."""
from dataclasses import dataclass
import json
import re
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

PATTERN = re.compile(r'(?P<space>\s+)|(?P<comment>//[^\n]*)|(?P<string>"(?:[^"\\\n\r]|\\.)*")|(?P<int>[0-9]+)|(?P<id>[A-Za-z_][A-Za-z_0-9]*)|(?P<op>->|==|!=|<=|>=|&&|\|\||[{}():;,=+*/%<>!\-])')
KEYWORDS = set("fn let var if else while return true false".split())
TYPES = {"Int", "Bool", "String", "Unit"}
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
        if t.value not in TYPES: t.fail(f"unknown type {t.value}", code="OMX-TYPE-001")
        return t.value
    def program(self):
        funcs = []
        while self.peek().kind != "eof":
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
            funcs.append(node(t, "fn", name, tuple(params), result, self.block()))
        return funcs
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
            no = self.block() if self.accept("else") else ()
            return node(t,"if",cond,yes,no)
        if self.accept("while"):
            return node(t,"while",self.expr(),self.block())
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
        elif t.kind == "string":
            try: val = json.loads(t.value); val.encode("utf-8")
            except (ValueError, UnicodeError): t.fail("invalid string escape or Unicode scalar", code="OMX-LEX-002")
            left = node(t,"literal",val,"String")
        elif t.kind in ("true","false"): left = node(t,"literal",t.kind=="true","Bool")
        elif t.kind == "id":
            if self.accept("("):
                args = []
                if self.peek().kind != ")":
                    while True:
                        args.append(self.expr())
                        if not self.accept(","): break
                self.need(")"); left = node(t,"call",t.value,tuple(args))
            else: left = node(t,"name",t.value)
        else: t.fail("expected expression")
        while self.PRECEDENCE.get(self.peek().kind,0) >= minimum:
            op = self.take(); right = self.expr(self.PRECEDENCE[op.kind]+1)
            left = node(op,"binary",op.kind,left,right)
        return left

def lookup(scopes, name, t):
    for scope in reversed(scopes):
        if name in scope: return scope
    t.fail(f"undefined variable {name}", code="OMX-RESOLVE-001")

class Checker:
    def __init__(self, funcs):
        self.funcs = {}
        for f in funcs:
            name, params, result, _ = f.args
            if name.value in self.funcs or name.value == "print": name.fail("duplicate or reserved function", code="OMX-RESOLVE-002")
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
                typ = self.expr(expr,scopes)
                if declared: self.expect(typ,declared,name)
                if typ == "Unit": name.fail("cannot bind Unit")
                scopes[-1][name.value] = (typ,mutable)
            elif s.kind == "assign":
                name, expr = a
                typ, mutable = lookup(scopes,name.value,name)[name.value]
                if not mutable: name.fail("cannot assign to immutable binding")
                self.expect(self.expr(expr,scopes),typ,name)
            elif s.kind == "return":
                self.expect(self.expr(a[0],scopes) if a[0] else "Unit",result,s.token)
                returned = True
            elif s.kind in ("if","while"):
                self.expect(self.expr(a[0],scopes),"Bool",s.token)
                yes = self.block(a[1],scopes,result)
                if s.kind == "if":
                    no = self.block(a[2],scopes,result); returned = yes and no
            else: self.expr(a[0],scopes)
        return returned
    def expr(self,e,scopes):
        a=e.args; t=e.token
        if e.kind == "literal": return a[1]
        if e.kind == "name": return lookup(scopes,a[0],t)[a[0]][0]
        if e.kind == "call":
            name, args = a
            types = [self.expr(x,scopes) for x in args]
            if name == "print":
                if len(types)!=1 or types[0]=="Unit": t.fail("print expects one non-Unit value")
                return "Unit"
            if name not in self.funcs: t.fail(f"unknown function {name}")
            _, params, result, _ = self.funcs[name].args
            if types != [p[1] for p in params]: t.fail(f"invalid arguments for {name}")
            return result
        if e.kind == "unary":
            op, expr = a; typ = "Bool" if op=="!" else "Int"
            self.expect(self.expr(expr,scopes),typ,t); return typ
        op,x,y=a; l,r=self.expr(x,scopes),self.expr(y,scopes)
        self.expect(r,l,t)
        if op in ("&&","||"): self.expect(l,"Bool",t); return "Bool"
        if op in ("==","!="):
            if l=="Unit": t.fail("Unit cannot be compared")
            return "Bool"
        if op=="+" and l=="String": return "String"
        self.expect(l,"Int",t)
        return "Bool" if op in ("<",">","<=",">=") else "Int"

class Returned(Exception):
    def __init__(self,value): self.value=value

def checked(v,t):
    if not MIN <= v <= MAX: t.fail("integer overflow", code="OMX-RUNTIME-001")
    return v

class Runtime:
    def __init__(self, funcs, emit=print, steps=1_000_000, limits=None):
        if isinstance(steps,bool) or not isinstance(steps,int) or steps<=0: raise OmnixError('steps must be a positive integer', code='OMX-LIMIT-000')
        self.funcs=funcs; self.emit=emit; self.steps=steps; self.depth=0; self.limits=limits or Limits()
    def tick(self,t):
        self.steps-=1
        if self.steps<0: t.fail("execution step limit exceeded", code="OMX-LIMIT-007")
    def call(self,name,args,t):
        if name=="print":
            v=args[0]; self.emit(str(v).lower() if isinstance(v,bool) else str(v)); return None
        f=self.funcs[name]; _,params,_,body=f.args
        if self.depth>=64: t.fail("call depth limit exceeded", code="OMX-LIMIT-007")
        self.depth+=1
        try:
            self.block(body,[{p[0].value:v for p,v in zip(params,args)}],False)
        except Returned as ret: return ret.value
        finally: self.depth-=1
    def block(self,body,scopes,nested=True):
        if nested: scopes=scopes+[{}]
        for s in body:
            self.tick(s.token); a=s.args
            if s.kind=="bind": scopes[-1][a[0].value]=self.expr(a[2],scopes)
            elif s.kind=="assign": lookup(scopes,a[0].value,a[0])[a[0].value]=self.expr(a[1],scopes)
            elif s.kind=="return": raise Returned(self.expr(a[0],scopes) if a[0] else None)
            elif s.kind=="if": self.block(a[1] if self.expr(a[0],scopes) else a[2],scopes)
            elif s.kind=="while":
                while self.expr(a[0],scopes): self.block(a[1],scopes)
            else: self.expr(a[0],scopes)
    def expr(self,e,scopes):
        t=e.token; self.tick(t); a=e.args
        if e.kind=="literal": return a[0]
        if e.kind=="name": return lookup(scopes,a[0],t)[a[0]]
        if e.kind=="call": return self.call(a[0],[self.expr(x,scopes) for x in a[1]],t)
        if e.kind=="unary":
            v=self.expr(a[1],scopes); return not v if a[0]=="!" else checked(-v,t)
        op,x,y=a; l=self.expr(x,scopes)
        if op=="&&": return l and self.expr(y,scopes)
        if op=="||": return l or self.expr(y,scopes)
        r=self.expr(y,scopes)
        if op in ("/","%"):
            if r==0: t.fail("division by zero", code="OMX-RUNTIME-002")
            q=checked((abs(l)//abs(r))*(-1 if (l<0)!=(r<0) else 1),t)
            return q if op=="/" else l-q*r
        if op=="+":
            if isinstance(l,str):
                if len(l)+len(r) > self.limits.max_string_bytes: t.fail("string size limit exceeded", code="OMX-LIMIT-003")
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
        funcs = Parser(source, lim).program()
        _check_ast_depth(funcs, lim)
        checker=Checker(funcs); checker.check()
    except RecursionError:
        raise OmnixError("recursion depth exceeded during compilation",
                         code="OMX-LIMIT-006")
    checker.stats = stats
    checker.effects = effect_summary(source)
    return checker.funcs

def run(source, emit=print, steps=1_000_000, limits=None):
    funcs=compile_source(source, limits=limits)
    try:
        Runtime(funcs,emit,steps,limits=limits).call("main",[],funcs["main"].token)
    except RecursionError:
        raise OmnixError("recursion depth exceeded during execution",
                         code="OMX-LIMIT-007")
