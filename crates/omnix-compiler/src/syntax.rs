//! COMP-02/LANG-01/12/13: lexer + parser for frozen 0.1 semantics.
//! No parser recovery yet (bounded single diagnostic) — see docs/G2.md.
use crate::diagnostics::{Diagnostic, Limits, Result, Span};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ty {
    Int,
    Bool,
    String,
    Unit,
}
impl Ty {
    pub fn name(self) -> &'static str {
        match self {
            Ty::Int => "Int",
            Ty::Bool => "Bool",
            Ty::String => "String",
            Ty::Unit => "Unit",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Int(i64),
    Bool(bool),
    String(String),
    Unit,
}
impl Value {
    pub fn ty(&self) -> Ty {
        match self {
            Value::Int(_) => Ty::Int,
            Value::Bool(_) => Ty::Bool,
            Value::String(_) => Ty::String,
            Value::Unit => Ty::Unit,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Fn,
    Let,
    Var,
    If,
    Else,
    While,
    Return,
    True,
    False,
    Id(String),
    Int(String),
    Str(String),
    Op(&'static str),
    Eof,
}
#[derive(Clone, Debug)]
struct Token {
    tok: Tok,
    span: Span,
}

fn err(code: &'static str, msg: impl Into<String>, span: Span) -> Diagnostic {
    Diagnostic::new(code, msg, span)
}

fn lex(source: &str, limits: &Limits) -> Result<Vec<Token>> {
    if source.len() > limits.max_source_bytes {
        return Err(err(
            "OMX-LIMIT-001",
            format!(
                "source {} bytes exceeds limit {}",
                source.len(),
                limits.max_source_bytes
            ),
            Span::default(),
        ));
    }
    if let Some(i) = source.find('\0') {
        return Err(err(
            "OMX-SRC-003",
            "NUL character in source",
            Span::new(1, 1, i),
        ));
    }
    let b = source.as_bytes();
    let mut i = 0usize;
    let (mut line, mut col) = (1u32, 1u32);
    let mut out = Vec::new();
    let mut nesting = 0usize;
    let mut functions = 0usize;
    let adv = |i: &mut usize, line: &mut u32, col: &mut u32, n: usize, src: &str| {
        for c in src[*i..*i + n].chars() {
            if c == '\n' {
                *line += 1;
                *col = 1;
            } else {
                *col += 1;
            }
        }
        *i += n;
    };
    while i < b.len() {
        let span = Span::new(line, col, i);
        let c = b[i] as char;
        if c.is_whitespace() {
            let n = source[i..].chars().next().unwrap().len_utf8();
            adv(&mut i, &mut line, &mut col, n, source);
            continue;
        }
        if source[i..].starts_with("//") {
            let end = source[i..].find('\n').map(|x| i + x).unwrap_or(b.len());
            let n = end - i;
            adv(&mut i, &mut line, &mut col, n, source);
            continue;
        }
        let tok: Tok;
        let len: usize;
        if c == '"' {
            // JSON-escape string literal; scan then decode strictly.
            let mut j = i + 1;
            let mut closed = false;
            while j < b.len() {
                match b[j] {
                    b'\\' => {
                        j += 2;
                    }
                    b'"' => {
                        closed = true;
                        j += 1;
                        break;
                    }
                    b'\n' | b'\r' => break,
                    _ => j += 1,
                }
            }
            if !closed {
                return Err(err("OMX-LEX-002", "unterminated string literal", span));
            }
            let raw = &source[i..j];
            if raw.len() > limits.max_string_bytes {
                return Err(err("OMX-LIMIT-003", "string literal exceeds limit", span));
            }
            tok = Tok::Str(decode_json_string(raw, span)?);
            len = j - i;
        } else if c.is_ascii_digit() {
            let mut j = i;
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            tok = Tok::Int(source[i..j].to_string());
            len = j - i;
        } else if c.is_ascii_alphabetic() || c == '_' {
            let mut j = i;
            while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_') {
                j += 1;
            }
            let w = &source[i..j];
            tok = match w {
                "fn" => {
                    functions += 1;
                    if functions > limits.max_functions {
                        return Err(err("OMX-LIMIT-004", "function count exceeds limit", span));
                    }
                    Tok::Fn
                }
                "let" => Tok::Let,
                "var" => Tok::Var,
                "if" => Tok::If,
                "else" => Tok::Else,
                "while" => Tok::While,
                "return" => Tok::Return,
                "true" => Tok::True,
                "false" => Tok::False,
                _ => Tok::Id(w.to_string()),
            };
            len = j - i;
        } else {
            let two = if i + 2 <= b.len() && source.is_char_boundary(i + 2) {
                &source[i..i + 2]
            } else {
                ""
            };
            let (op, n) = match two {
                "->" => ("->", 2),
                "==" => ("==", 2),
                "!=" => ("!=", 2),
                "<=" => ("<=", 2),
                ">=" => (">=", 2),
                "&&" => ("&&", 2),
                "||" => ("||", 2),
                _ => match c {
                    '{' | '}' | '(' | ')' | ':' | ';' | ',' | '=' | '+' | '*' | '/' | '%' | '<'
                    | '>' | '!' | '-' => (
                        match c {
                            '{' => "{",
                            '}' => "}",
                            '(' => "(",
                            ')' => ")",
                            ':' => ":",
                            ';' => ";",
                            ',' => ",",
                            '=' => "=",
                            '+' => "+",
                            '*' => "*",
                            '/' => "/",
                            '%' => "%",
                            '<' => "<",
                            '>' => ">",
                            '!' => "!",
                            _ => "-",
                        },
                        1,
                    ),
                    _ => {
                        return Err(err(
                            "OMX-LEX-001",
                            format!("unexpected character {c:?}"),
                            span,
                        ))
                    }
                },
            };
            if op == "{" || op == "(" {
                nesting += 1;
                if nesting > limits.max_nesting_depth {
                    return Err(err("OMX-LIMIT-005", "nesting depth exceeds limit", span));
                }
            }
            if op == "}" || op == ")" {
                nesting = nesting.saturating_sub(1);
            }
            tok = Tok::Op(op);
            len = n;
        }
        out.push(Token { tok, span });
        if out.len() > limits.max_tokens {
            return Err(err("OMX-LIMIT-002", "token count exceeds limit", span));
        }
        adv(&mut i, &mut line, &mut col, len, source);
    }
    out.push(Token {
        tok: Tok::Eof,
        span: Span::new(line, col, i),
    });
    Ok(out)
}

fn decode_json_string(raw: &str, span: Span) -> Result<String> {
    let inner = &raw[1..raw.len() - 1];
    let mut out = String::new();
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c != '"' && c != '\\' {
            if (c as u32) < 0x20 {
                return Err(err("OMX-LEX-002", "control character in string", span));
            }
            out.push(c);
            continue;
        }
        if c == '"' {
            return Err(err("OMX-LEX-002", "unescaped quote in string", span));
        }
        match chars.next() {
            Some('"') => out.push('"'),
            Some('\\') => out.push('\\'),
            Some('/') => out.push('/'),
            Some('b') => out.push('\u{8}'),
            Some('f') => out.push('\u{c}'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some('u') => {
                let hex: Vec<char> = chars.by_ref().take(4).collect();
                if hex.len() < 4 || !hex.iter().all(|c| c.is_ascii_hexdigit()) {
                    return Err(err("OMX-LEX-002", "invalid unicode escape", span));
                }
                let mut v = u32::from_str_radix(&hex.iter().collect::<String>(), 16).unwrap();
                if (0xD800..0xDC00).contains(&v) {
                    // Require low surrogate pair.
                    let rest: Vec<char> = chars.by_ref().take(6).collect();
                    if rest.len() < 6 || rest[0] != '\\' || rest[1] != 'u' {
                        return Err(err("OMX-LEX-002", "lone surrogate in string", span));
                    }
                    let lo = u32::from_str_radix(&rest[2..].iter().collect::<String>(), 16)
                        .map_err(|_| err("OMX-LEX-002", "invalid unicode escape", span))?;
                    if !(0xDC00..0xE000).contains(&lo) {
                        return Err(err("OMX-LEX-002", "lone surrogate in string", span));
                    }
                    v = 0x10000 + ((v - 0xD800) << 10) + (lo - 0xDC00);
                } else if (0xDC00..0xE000).contains(&v) {
                    return Err(err("OMX-LEX-002", "lone surrogate in string", span));
                }
                out.push(
                    char::from_u32(v)
                        .ok_or_else(|| err("OMX-LEX-002", "invalid unicode scalar", span))?,
                );
            }
            _ => return Err(err("OMX-LEX-002", "invalid string escape", span)),
        }
    }
    Ok(out)
}

#[derive(Clone, Debug)]
pub struct Function {
    pub name: String,
    pub span: Span,
    pub params: Vec<(String, Ty, Span)>,
    pub result: Ty,
    pub body: Vec<Stmt>,
}
#[derive(Clone, Debug)]
pub enum StmtKind {
    Bind {
        name: String,
        declared: Option<Ty>,
        expr: Expr,
        mutable: bool,
    },
    Assign {
        name: String,
        expr: Expr,
    },
    Return(Option<Expr>),
    If {
        cond: Expr,
        yes: Vec<Stmt>,
        no: Vec<Stmt>,
    },
    While {
        cond: Expr,
        body: Vec<Stmt>,
    },
    Expr(Expr),
}
#[derive(Clone, Debug)]
pub struct Stmt {
    pub span: Span,
    pub kind: StmtKind,
}
#[derive(Clone, Debug)]
pub enum ExprKind {
    Literal(Value),
    Name(String),
    Call {
        name: String,
        args: Vec<Expr>,
    },
    Unary {
        op: &'static str,
        expr: Box<Expr>,
    },
    Binary {
        op: &'static str,
        left: Box<Expr>,
        right: Box<Expr>,
    },
}
#[derive(Clone, Debug)]
pub struct Expr {
    pub span: Span,
    pub kind: ExprKind,
}

struct Parser {
    toks: Vec<Token>,
    i: usize,
    limits: Limits,
    expr_depth: usize,
    block_depth: usize,
    diags: Vec<Diagnostic>,
    recovering: bool,
}
impl Parser {
    fn peek(&self) -> &Token {
        &self.toks[self.i]
    }
    fn take(&mut self) -> Token {
        let t = self.toks[self.i].clone();
        if t.tok != Tok::Eof {
            self.i += 1;
        }
        t
    }
    fn accept_op(&mut self, op: &'static str) -> bool {
        if self.peek().tok == Tok::Op(op) {
            self.take();
            true
        } else {
            false
        }
    }
    fn need_op(&mut self, op: &'static str) -> Result<Token> {
        let t = self.take();
        if t.tok != Tok::Op(op) {
            return Err(err("OMX-COMP-001", format!("expected {op}"), t.span));
        }
        Ok(t)
    }
    fn need_id(&mut self) -> Result<(String, Span)> {
        let t = self.take();
        match t.tok {
            Tok::Id(s) => Ok((s, t.span)),
            _ => Err(err("OMX-COMP-001", "expected identifier", t.span)),
        }
    }
    fn typ(&mut self) -> Result<Ty> {
        let (s, span) = self.need_id()?;
        match s.as_str() {
            "Int" => Ok(Ty::Int),
            "Bool" => Ok(Ty::Bool),
            "String" => Ok(Ty::String),
            "Unit" => Ok(Ty::Unit),
            _ => Err(err("OMX-TYPE-001", format!("unknown type {s}"), span)),
        }
    }
    fn sync(&mut self) {
        // COMP-02 recovery: skip to next statement/function boundary.
        let start = self.i;
        while self.peek().tok != Tok::Eof {
            match self.peek().tok {
                Tok::Op(";") => {
                    self.take();
                    break;
                }
                Tok::Op("}") | Tok::Fn => break,
                _ => {
                    self.take();
                }
            }
        }
        if self.i == start && self.peek().tok != Tok::Eof && self.peek().tok != Tok::Op("}") {
            self.take();
        }
    }
    fn program(&mut self) -> Result<Vec<Function>> {
        let mut funcs = Vec::new();
        while self.peek().tok != Tok::Eof {
            match self.function() {
                Ok(f) => funcs.push(f),
                Err(e) => {
                    if !self.recovering {
                        return Err(e);
                    }
                    self.diags.push(e);
                    if self.diags.len() >= 20 {
                        break;
                    }
                    // Synchronize to next fn.
                    while self.peek().tok != Tok::Eof && self.peek().tok != Tok::Fn {
                        self.take();
                    }
                }
            }
        }
        Ok(funcs)
    }
    fn function(&mut self) -> Result<Function> {
        let t = self.take();
        if t.tok != Tok::Fn {
            return Err(err("OMX-COMP-001", "expected fn", t.span));
        }
        let (name, span) = self.need_id()?;
        self.need_op("(")?;
        let mut params = Vec::new();
        if self.peek().tok != Tok::Op(")") {
            loop {
                let (p, ps) = self.need_id()?;
                self.need_op(":")?;
                let ty = self.typ()?;
                params.push((p, ty, ps));
                if !self.accept_op(",") {
                    break;
                }
            }
        }
        self.need_op(")")?;
        let result = if self.accept_op("->") {
            self.typ()?
        } else {
            Ty::Unit
        };
        let body = self.block()?;
        Ok(Function {
            name,
            span,
            params,
            result,
            body,
        })
    }
    fn block(&mut self) -> Result<Vec<Stmt>> {
        self.block_depth += 1;
        if self.block_depth > self.limits.max_ast_depth {
            self.block_depth -= 1;
            return Err(err(
                "OMX-LIMIT-006",
                "block nesting depth exceeds limit",
                self.peek().span,
            ));
        }
        let r = self.block_inner();
        self.block_depth -= 1;
        r
    }
    fn block_inner(&mut self) -> Result<Vec<Stmt>> {
        self.need_op("{")?;
        let mut out = Vec::new();
        while self.peek().tok != Tok::Op("}") {
            if self.peek().tok == Tok::Eof {
                return Err(err("OMX-COMP-001", "unclosed block", self.peek().span));
            }
            match self.stmt() {
                Ok(s) => out.push(s),
                Err(e) => {
                    if !self.recovering {
                        return Err(e);
                    }
                    self.diags.push(e);
                    if self.diags.len() >= 20 {
                        break;
                    }
                    self.expr_depth = 0;
                    self.sync();
                }
            }
        }
        self.need_op("}")?;
        Ok(out)
    }
    fn stmt(&mut self) -> Result<Stmt> {
        let t = self.peek().clone();
        match t.tok {
            Tok::Let | Tok::Var => {
                self.take();
                let (name, _) = self.need_id()?;
                let declared = if self.accept_op(":") {
                    Some(self.typ()?)
                } else {
                    None
                };
                self.need_op("=")?;
                let expr = self.expr(1)?;
                self.need_op(";")?;
                Ok(Stmt {
                    span: t.span,
                    kind: StmtKind::Bind {
                        name,
                        declared,
                        expr,
                        mutable: t.tok == Tok::Var,
                    },
                })
            }
            Tok::Return => {
                self.take();
                let expr = if self.peek().tok == Tok::Op(";") {
                    None
                } else {
                    Some(self.expr(1)?)
                };
                self.need_op(";")?;
                Ok(Stmt {
                    span: t.span,
                    kind: StmtKind::Return(expr),
                })
            }
            Tok::If => {
                self.take();
                let cond = self.expr(1)?;
                let yes = self.block()?;
                let no = if self.peek().tok == Tok::Else {
                    self.take();
                    self.block()?
                } else {
                    Vec::new()
                };
                Ok(Stmt {
                    span: t.span,
                    kind: StmtKind::If { cond, yes, no },
                })
            }
            Tok::While => {
                self.take();
                let cond = self.expr(1)?;
                let body = self.block()?;
                Ok(Stmt {
                    span: t.span,
                    kind: StmtKind::While { cond, body },
                })
            }
            Tok::Id(ref name)
                if self.toks.get(self.i + 1).map(|x| &x.tok) == Some(&Tok::Op("=")) =>
            {
                let name = name.clone();
                self.take();
                self.take();
                let expr = self.expr(1)?;
                self.need_op(";")?;
                Ok(Stmt {
                    span: t.span,
                    kind: StmtKind::Assign { name, expr },
                })
            }
            _ => {
                let expr = self.expr(1)?;
                self.need_op(";")?;
                Ok(Stmt {
                    span: t.span,
                    kind: StmtKind::Expr(expr),
                })
            }
        }
    }
    fn expr(&mut self, min: u8) -> Result<Expr> {
        self.expr_depth += 1;
        if self.expr_depth > self.limits.max_expr_depth {
            self.expr_depth -= 1;
            return Err(err(
                "OMX-LIMIT-006",
                "expression depth exceeds limit",
                self.peek().span,
            ));
        }
        let r = self.expr_inner(min);
        self.expr_depth -= 1;
        r
    }
    fn expr_inner(&mut self, min: u8) -> Result<Expr> {
        let t = self.take();
        let mut left = match t.tok {
            Tok::Op("!") => {
                let e = self.expr(7)?;
                Expr {
                    span: t.span,
                    kind: ExprKind::Unary {
                        op: "!",
                        expr: Box::new(e),
                    },
                }
            }
            Tok::Op("-") => {
                if matches!(&self.peek().tok,Tok::Int(s) if s=="9223372036854775808") {
                    self.take();
                    Expr {
                        span: t.span,
                        kind: ExprKind::Literal(Value::Int(i64::MIN)),
                    }
                } else {
                    let e = self.expr(7)?;
                    Expr {
                        span: t.span,
                        kind: ExprKind::Unary {
                            op: "-",
                            expr: Box::new(e),
                        },
                    }
                }
            }
            Tok::Op("(") => {
                let e = self.expr(1)?;
                self.need_op(")")?;
                e
            }
            Tok::Int(s) => {
                if s.len() > 19 {
                    return Err(err("OMX-TYPE-002", "integer out of range", t.span));
                }
                let v: i64 = s
                    .parse()
                    .map_err(|_| err("OMX-TYPE-002", "integer out of range", t.span))?;
                Expr {
                    span: t.span,
                    kind: ExprKind::Literal(Value::Int(v)),
                }
            }
            Tok::Str(s) => Expr {
                span: t.span,
                kind: ExprKind::Literal(Value::String(s)),
            },
            Tok::True => Expr {
                span: t.span,
                kind: ExprKind::Literal(Value::Bool(true)),
            },
            Tok::False => Expr {
                span: t.span,
                kind: ExprKind::Literal(Value::Bool(false)),
            },
            Tok::Id(name) => {
                if self.accept_op("(") {
                    let mut args = Vec::new();
                    if self.peek().tok != Tok::Op(")") {
                        loop {
                            args.push(self.expr(1)?);
                            if !self.accept_op(",") {
                                break;
                            }
                        }
                    }
                    self.need_op(")")?;
                    Expr {
                        span: t.span,
                        kind: ExprKind::Call { name, args },
                    }
                } else {
                    Expr {
                        span: t.span,
                        kind: ExprKind::Name(name),
                    }
                }
            }
            _ => return Err(err("OMX-COMP-001", "expected expression", t.span)),
        };
        loop {
            let (op, prec) = match self.peek().tok {
                Tok::Op("||") => ("||", 1),
                Tok::Op("&&") => ("&&", 2),
                Tok::Op("==") => ("==", 3),
                Tok::Op("!=") => ("!=", 3),
                Tok::Op("<") => ("<", 4),
                Tok::Op(">") => (">", 4),
                Tok::Op("<=") => ("<=", 4),
                Tok::Op(">=") => (">=", 4),
                Tok::Op("+") => ("+", 5),
                Tok::Op("-") => ("-", 5),
                Tok::Op("*") => ("*", 6),
                Tok::Op("/") => ("/", 6),
                Tok::Op("%") => ("%", 6),
                _ => break,
            };
            if prec < min {
                break;
            }
            let opt = self.take();
            let right = self.expr(prec + 1)?;
            left = Expr {
                span: opt.span,
                kind: ExprKind::Binary {
                    op,
                    left: Box::new(left),
                    right: Box::new(right),
                },
            };
        }
        Ok(left)
    }
}

pub fn parse(source: &str, limits: &Limits) -> Result<Vec<Function>> {
    limits.validate()?;
    let toks = lex(source, limits)?;
    let funcs = Parser {
        toks,
        i: 0,
        limits: *limits,
        expr_depth: 0,
        block_depth: 0,
        diags: Vec::new(),
        recovering: false,
    }
    .program()?;
    // Iterative AST depth check: long left-deep binary chains.
    fn expr_depth(e: &Expr, limits: &Limits) -> Result<()> {
        let mut stack = vec![(e, 1usize)];
        while let Some((n, d)) = stack.pop() {
            if d > limits.max_ast_depth {
                return Err(err("OMX-LIMIT-006", "AST depth exceeds limit", n.span));
            }
            match &n.kind {
                ExprKind::Unary { expr, .. } => stack.push((expr, d + 1)),
                ExprKind::Binary { left, right, .. } => {
                    stack.push((left, d + 1));
                    stack.push((right, d + 1));
                }
                ExprKind::Call { args, .. } => {
                    for a in args {
                        stack.push((a, d + 1));
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
    fn stmt_depth(s: &Stmt, limits: &Limits) -> Result<()> {
        match &s.kind {
            StmtKind::Bind { expr, .. } | StmtKind::Assign { expr, .. } | StmtKind::Expr(expr) => {
                expr_depth(expr, limits)
            }
            StmtKind::Return(Some(e)) => expr_depth(e, limits),
            StmtKind::Return(None) => Ok(()),
            StmtKind::If { cond, yes, no } => {
                expr_depth(cond, limits)?;
                for x in yes.iter().chain(no) {
                    stmt_depth(x, limits)?;
                }
                Ok(())
            }
            StmtKind::While { cond, body } => {
                expr_depth(cond, limits)?;
                for x in body {
                    stmt_depth(x, limits)?;
                }
                Ok(())
            }
        }
    }
    for f in &funcs {
        for s in &f.body {
            stmt_depth(s, limits)?;
        }
    }
    Ok(funcs)
}

pub fn parse_bytes(bytes: &[u8], limits: &Limits) -> Result<Vec<Function>> {
    if bytes.len() > limits.max_source_bytes {
        return Err(err(
            "OMX-LIMIT-001",
            "source exceeds limit",
            Span::default(),
        ));
    }
    let s = std::str::from_utf8(bytes).map_err(|e| {
        err(
            "OMX-SRC-001",
            format!("invalid UTF-8 at byte {}", e.valid_up_to()),
            Span::new(1, 1, e.valid_up_to()),
        )
    })?;
    parse(s, limits)
}

/// COMP-02 parser recovery: bounded multiple diagnostics (max 20),
/// synchronizing at statement (`;`/`}`) and function (`fn`) boundaries.
/// Returns recovered functions plus diagnostics; empty diagnostics means
/// the program parsed cleanly. Lexer/limit errors are single-diagnostic
/// (token stream cannot be trusted past them).
pub fn parse_recovering(source: &str, limits: &Limits) -> (Vec<Function>, Vec<Diagnostic>) {
    if let Err(e) = limits.validate() {
        return (Vec::new(), vec![e]);
    }
    let toks = match lex(source, limits) {
        Ok(t) => t,
        Err(e) => return (Vec::new(), vec![e]),
    };
    let mut parser = Parser {
        toks,
        i: 0,
        limits: *limits,
        expr_depth: 0,
        block_depth: 0,
        diags: Vec::new(),
        recovering: true,
    };
    let funcs = parser.program().unwrap_or_default();
    parser.diags.truncate(20);
    (funcs, parser.diags)
}
