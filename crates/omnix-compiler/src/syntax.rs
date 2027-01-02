//! COMP-02/LANG-01/12/13: lexer + parser for frozen 0.1 semantics.
//! No parser recovery yet (bounded single diagnostic) — see docs/G2.md.
use crate::diagnostics::{Diagnostic, Limits, Result, Span};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Ty {
    Int,
    UInt,
    Float,
    Bool,
    String,
    Unit,
    ListInt,
    ListString,
    ListFloat,
    ListBool,
    ArrayInt(u16),
    ArrayString(u16),
    MapStringInt,
    MapStringString,
    OptionInt,
    OptionString,
    OptionFloat,
    OptionBool,
    ResultInt,
    ResultString,
    ResultFloat,
    Record(u16),
    Enum(u16),
}
impl Ty {
    pub fn name(self) -> String {
        match self {
            Ty::Int => "Int".into(),
            Ty::UInt => "UInt".into(),
            Ty::Float => "Float".into(),
            Ty::Bool => "Bool".into(),
            Ty::String => "String".into(),
            Ty::Unit => "Unit".into(),
            Ty::ListInt => "List<Int>".into(),
            Ty::ListString => "List<String>".into(),
            Ty::ListFloat => "List<Float>".into(),
            Ty::ListBool => "List<Bool>".into(),
            Ty::ArrayInt(n) => format!("Array<Int,{n}>"),
            Ty::ArrayString(n) => format!("Array<String,{n}>"),
            Ty::MapStringInt => "Map<String,Int>".into(),
            Ty::MapStringString => "Map<String,String>".into(),
            Ty::OptionInt => "Option<Int>".into(),
            Ty::OptionString => "Option<String>".into(),
            Ty::OptionFloat => "Option<Float>".into(),
            Ty::OptionBool => "Option<Bool>".into(),
            Ty::ResultInt => "Result<Int,String>".into(),
            Ty::ResultString => "Result<String,String>".into(),
            Ty::ResultFloat => "Result<Float,String>".into(),
            Ty::Record(id) => format!("Record#{id}"),
            Ty::Enum(id) => format!("Enum#{id}"),
        }
    }
    pub fn is_heap(self) -> bool {
        matches!(
            self,
            Ty::String
                | Ty::ListInt
                | Ty::ListString
                | Ty::ListFloat
                | Ty::ListBool
                | Ty::ArrayInt(_)
                | Ty::ArrayString(_)
                | Ty::MapStringInt
                | Ty::MapStringString
                | Ty::OptionInt
                | Ty::OptionString
                | Ty::OptionFloat
                | Ty::OptionBool
                | Ty::ResultInt
                | Ty::ResultString
                | Ty::ResultFloat
                | Ty::Record(_)
                | Ty::Enum(_)
        )
    }
    pub fn elem(self) -> Option<Ty> {
        match self {
            Ty::ListInt | Ty::ArrayInt(_) => Some(Ty::Int),
            Ty::ListString | Ty::ArrayString(_) => Some(Ty::String),
            Ty::ListFloat => Some(Ty::Float),
            Ty::ListBool => Some(Ty::Bool),
            _ => None,
        }
    }
    pub fn option_of(t: Ty) -> Option<Ty> {
        match t {
            Ty::Int => Some(Ty::OptionInt),
            Ty::String => Some(Ty::OptionString),
            Ty::Float => Some(Ty::OptionFloat),
            Ty::Bool => Some(Ty::OptionBool),
            _ => None,
        }
    }
    pub fn option_elem(self) -> Option<Ty> {
        match self {
            Ty::OptionInt => Some(Ty::Int),
            Ty::OptionString => Some(Ty::String),
            Ty::OptionFloat => Some(Ty::Float),
            Ty::OptionBool => Some(Ty::Bool),
            _ => None,
        }
    }
    pub fn result_of(t: Ty) -> Option<Ty> {
        match t {
            Ty::Int => Some(Ty::ResultInt),
            Ty::String => Some(Ty::ResultString),
            Ty::Float => Some(Ty::ResultFloat),
            _ => None,
        }
    }
    pub fn result_elem(self) -> Option<Ty> {
        match self {
            Ty::ResultInt => Some(Ty::Int),
            Ty::ResultString => Some(Ty::String),
            Ty::ResultFloat => Some(Ty::Float),
            _ => None,
        }
    }
}

use std::cell::RefCell;
use std::rc::Rc;
/// Insertion-ordered hash map: entries preserve iteration order,
/// index gives O(1) lookup (G4 map contract).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OrderedMap<V> {
    pub entries: Vec<(String, V)>,
    index: std::collections::HashMap<String, usize>,
}
impl<V: Clone> OrderedMap<V> {
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
            index: Default::default(),
        }
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn get(&self, k: &str) -> Option<&V> {
        self.index.get(k).map(|&i| &self.entries[i].1)
    }
    pub fn contains(&self, k: &str) -> bool {
        self.index.contains_key(k)
    }
    pub fn put(&mut self, k: String, v: V) -> Option<V> {
        if let Some(&i) = self.index.get(&k) {
            return Some(std::mem::replace(&mut self.entries[i].1, v));
        }
        self.index.insert(k.clone(), self.entries.len());
        self.entries.push((k, v));
        None
    }
    pub fn remove(&mut self, k: &str) -> Option<V> {
        let i = self.index.remove(k)?;
        let (_, v) = self.entries.remove(i);
        for (key, idx) in self.index.iter_mut() {
            if *idx > i {
                *idx -= 1;
            }
            let _ = key;
        }
        Some(v)
    }
    pub fn keys(&self) -> Vec<String> {
        self.entries.iter().map(|e| e.0.clone()).collect()
    }
    pub fn iter(&self) -> std::slice::Iter<'_, (String, V)> {
        self.entries.iter()
    }
}
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Int(i64),
    UInt(u64),
    Float(f64),
    Bool(bool),
    String(String),
    Unit,
    ListInt(Rc<RefCell<Vec<i64>>>),
    ListString(Rc<RefCell<Vec<String>>>),
    ListFloat(Rc<RefCell<Vec<f64>>>),
    ListBool(Rc<RefCell<Vec<bool>>>),
    MapStringInt(Rc<RefCell<OrderedMap<i64>>>),
    MapStringString(Rc<RefCell<OrderedMap<String>>>),
    OptionVal(Option<Box<Value>>),
    ResultVal(std::result::Result<Box<Value>, String>),
    Record(u16, Rc<RefCell<Vec<Value>>>),
    EnumVal(u16, u16, Option<Box<Value>>),
}
impl Value {
    pub fn ty(&self) -> Ty {
        match self {
            Value::Int(_) => Ty::Int,
            Value::UInt(_) => Ty::UInt,
            Value::Float(_) => Ty::Float,
            Value::Bool(_) => Ty::Bool,
            Value::String(_) => Ty::String,
            Value::Unit => Ty::Unit,
            Value::ListInt(_) => Ty::ListInt,
            Value::ListString(_) => Ty::ListString,
            Value::ListFloat(_) => Ty::ListFloat,
            Value::ListBool(_) => Ty::ListBool,
            Value::MapStringInt(_) => Ty::MapStringInt,
            Value::MapStringString(_) => Ty::MapStringString,
            // Option/Result element type is context-typed in HIR; literal
            // values never carry these, so Int is a placeholder for IR consts.
            Value::OptionVal(v) => v
                .as_ref()
                .map(|x| Ty::option_of(x.ty()).unwrap_or(Ty::OptionInt))
                .unwrap_or(Ty::OptionInt),
            Value::ResultVal(v) => match v {
                Ok(x) => Ty::result_of(x.ty()).unwrap_or(Ty::ResultInt),
                Err(_) => Ty::ResultInt,
            },
            Value::Record(id, _) => Ty::Record(*id),
            Value::EnumVal(id, _, _) => Ty::Enum(*id),
        }
    }
}
pub fn format_float(v: f64) -> String {
    if v.is_nan() {
        return "NaN".into();
    }
    if v.is_infinite() {
        return if v > 0.0 { "inf".into() } else { "-inf".into() };
    }
    let mut s = format!("{v:.6}");
    while s.contains('.') && s.ends_with('0') {
        s.pop();
    }
    if s.ends_with('.') {
        s.push('0');
    }
    s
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
    Struct,
    EnumKw,
    Match,
    For,
    In,
    Break,
    Continue,
    Id(String),
    Int(String),
    Float(String),
    UInt(String),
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
    // Mirror Python oracle check_source_limits: reject unary chains in
    // the lexer, before recursive descent, with OMX-LIMIT-006. This is
    // deterministic on every platform/stack size (Windows debug CI
    // overflowed at depth ~42 with 1 MiB main-thread stack).
    let mut unary_run = 0usize;
    let mut prev_operand = false;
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
        // QA-D9: explicit ASCII whitespace set, identical to oracle.
        // (byte as char).is_whitespace() misclassifies UTF-8 lead
        // bytes 0x85/0xA0 as Latin-1 whitespace.
        if matches!(b[i], b' ' | b'\t' | b'\n' | b'\r' | 0x0B | 0x0C) {
            adv(&mut i, &mut line, &mut col, 1, source);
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
            if j < b.len() && b[j] == b'u' {
                tok = Tok::UInt(source[i..j].to_string());
                len = j + 1 - i;
            } else if j + 1 < b.len() && b[j] == b'.' && b[j + 1].is_ascii_digit() {
                j += 1;
                while j < b.len() && b[j].is_ascii_digit() {
                    j += 1;
                }
                if j < b.len() && (b[j] == b'e' || b[j] == b'E') {
                    let mut k = j + 1;
                    if k < b.len() && (b[k] == b'-' || b[k] == b'+') {
                        k += 1;
                    }
                    if k < b.len() && b[k].is_ascii_digit() {
                        while k < b.len() && b[k].is_ascii_digit() {
                            k += 1;
                        }
                        j = k;
                    }
                }
                tok = Tok::Float(source[i..j].to_string());
                len = j - i;
            } else {
                tok = Tok::Int(source[i..j].to_string());
                len = j - i;
            }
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
                "struct" => Tok::Struct,
                "enum" => Tok::EnumKw,
                "match" => Tok::Match,
                "for" => Tok::For,
                "in" => Tok::In,
                "break" => Tok::Break,
                "continue" => Tok::Continue,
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
                "=>" => ("=>", 2),
                _ => match c {
                    '{' | '}' | '(' | ')' | '[' | ']' | '.' | ':' | ';' | ',' | '=' | '+' | '*'
                    | '/' | '%' | '<' | '>' | '!' | '-' => (
                        match c {
                            '{' => "{",
                            '}' => "}",
                            '(' => "(",
                            ')' => ")",
                            '[' => "[",
                            ']' => "]",
                            '.' => ".",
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
            if op == "{" || op == "(" || op == "[" {
                nesting += 1;
                if nesting > limits.max_nesting_depth {
                    return Err(err("OMX-LIMIT-005", "nesting depth exceeds limit", span));
                }
            }
            if op == "}" || op == ")" || op == "]" {
                nesting = nesting.saturating_sub(1);
            }
            tok = Tok::Op(op);
            len = n;
        }
        if matches!(tok, Tok::Op("!") | Tok::Op("-")) && !prev_operand {
            unary_run += 1;
            if unary_run > limits.max_expr_depth {
                return Err(err(
                    "OMX-LIMIT-006",
                    "unary/expression depth exceeds limit",
                    span,
                ));
            }
        } else {
            unary_run = 0;
        }
        prev_operand = matches!(
            tok,
            Tok::Id(_)
                | Tok::Int(_)
                | Tok::Float(_)
                | Tok::UInt(_)
                | Tok::Str(_)
                | Tok::True
                | Tok::False
                | Tok::Op("}")
                | Tok::Op(")")
        );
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
pub struct StructDecl {
    pub name: String,
    pub span: Span,
    pub fields: Vec<(String, Ty, Span)>,
}
#[derive(Clone, Debug)]
pub struct EnumDecl {
    pub name: String,
    pub span: Span,
    pub variants: Vec<(String, Option<Ty>, Span)>,
}
#[derive(Clone, Debug, Default)]
pub struct Program {
    pub functions: Vec<Function>,
    pub structs: Vec<StructDecl>,
    pub enums: Vec<EnumDecl>,
}
/// Typed contract obligation preserved AST->HIR->MIR->assurance for G6.
/// Enforcement is runtime-checked (MONITORED), never labelled proven.
#[derive(Clone, Debug, PartialEq)]
pub struct ContractObligation {
    pub kind: &'static str, // "requires" | "ensures"
    pub span: Span,
    pub expr: String,
    pub ty: Ty,
    pub enforcement: &'static str,
}
/// G5 ownership mode for parameters. Borrow = G4 default (compatible).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Borrow,
    Inout,
    Take,
}
impl Mode {
    pub fn rank(self) -> u8 {
        match self {
            Mode::Borrow => 0,
            Mode::Inout => 1,
            Mode::Take => 2,
        }
    }
}
#[derive(Clone, Debug)]
pub struct Function {
    pub name: String,
    pub span: Span,
    pub params: Vec<(String, Ty, Span)>,
    pub param_modes: Vec<Mode>,
    pub result: Ty,
    pub body: Vec<Stmt>,
    pub contracts: Vec<ContractObligation>,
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
    For {
        name: String,
        iter: Expr,
        body: Vec<Stmt>,
    },
    Match {
        scrut: Expr,
        arms: Vec<MatchArm>,
    },
    Break,
    Continue,
    FieldAssign {
        name: String,
        field: String,
        expr: Expr,
    },
    IndexAssign {
        name: String,
        index: Expr,
        expr: Expr,
    },
    Expr(Expr),
}
#[derive(Clone, Debug)]
pub enum Pattern {
    Wildcard,
    Binding(String),
    Bool(bool),
    Int(i64),
    Str(String),
    SomePat(Option<String>),
    NonePat,
    OkPat(Option<String>),
    ErrPat(Option<String>),
    Variant(String, Option<String>),
}
#[derive(Clone, Debug)]
pub struct MatchArm {
    pub pattern: Pattern,
    pub span: Span,
    pub body: Vec<Stmt>,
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
    List(Vec<Expr>),
    Index {
        base: Box<Expr>,
        index: Box<Expr>,
    },
    Field {
        base: Box<Expr>,
        field: String,
    },
    RecordLit {
        name: String,
        fields: Vec<(String, Expr)>,
    },
    EnumCtor {
        enum_name: String,
        variant: String,
        arg: Option<Box<Expr>>,
    },
    MatchExpr {
        scrut: Box<Expr>,
        arms: Vec<MatchArmExpr>,
    },
}
#[derive(Clone, Debug)]
pub struct MatchArmExpr {
    pub pattern: Pattern,
    pub span: Span,
    pub expr: Expr,
}
#[derive(Clone, Debug)]
pub struct Expr {
    pub span: Span,
    pub kind: ExprKind,
}

// ---- Contracts (VER): requires/ensures/assert, runtime-checked ----
// Desugared in the parser to `assert` builtin calls so HIR/MIR/verifier/
// codegen/oracle share one semantics. Contract expressions must be
// side-effect free: calls are rejected except old(param) in ensures.
// Status is runtime-checked, never claimed proven (G6 owns proof).
fn contract_check_pure(e: &Expr, allow_old: bool) -> Result<()> {
    match &e.kind {
        ExprKind::Call { name, args } => {
            if allow_old
                && name == "old"
                && args.len() == 1
                && matches!(args[0].kind, ExprKind::Name(_))
            {
                return Ok(());
            }
            Err(err(
                "OMX-COMP-001",
                "contract expression must be side-effect free (no calls except old(param))",
                e.span,
            ))
        }
        ExprKind::Unary { expr, .. } => contract_check_pure(expr, allow_old),
        ExprKind::Binary { left, right, .. } => {
            contract_check_pure(left, allow_old)?;
            contract_check_pure(right, allow_old)
        }
        ExprKind::Index { base, index } => {
            contract_check_pure(base, allow_old)?;
            contract_check_pure(index, allow_old)
        }
        ExprKind::Field { base, .. } => contract_check_pure(base, allow_old),
        ExprKind::List(items) => {
            for i in items {
                contract_check_pure(i, allow_old)?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}
fn contract_rewrite_old(e: &mut Expr, olds: &mut Vec<String>) {
    match &mut e.kind {
        ExprKind::Call { name, args } if name == "old" && args.len() == 1 => {
            if let ExprKind::Name(n) = &args[0].kind {
                if !olds.contains(n) {
                    olds.push(n.clone());
                }
                e.kind = ExprKind::Name(format!("__old_{n}"));
            }
        }
        ExprKind::Unary { expr, .. } => contract_rewrite_old(expr, olds),
        ExprKind::Binary { left, right, .. } => {
            contract_rewrite_old(left, olds);
            contract_rewrite_old(right, olds);
        }
        ExprKind::Index { base, index } => {
            contract_rewrite_old(base, olds);
            contract_rewrite_old(index, olds);
        }
        ExprKind::Field { base, .. } => contract_rewrite_old(base, olds),
        ExprKind::List(items) => {
            for i in items {
                contract_rewrite_old(i, olds);
            }
        }
        _ => {}
    }
}
fn assert_stmt(e: Expr) -> Stmt {
    let span = e.span;
    Stmt {
        span,
        kind: StmtKind::Expr(Expr {
            span,
            kind: ExprKind::Call {
                name: "assert".into(),
                args: vec![e],
            },
        }),
    }
}
fn contract_rewrite_returns(stmts: &mut Vec<Stmt>, ensures: &[Expr], result_ty: Ty) {
    let mut out = Vec::new();
    for mut st in stmts.drain(..) {
        match &mut st.kind {
            StmtKind::Return(expr) => {
                if ensures.is_empty() {
                    out.push(st);
                    continue;
                }
                let span = st.span;
                if result_ty != Ty::Unit {
                    let e = expr.take().unwrap_or(Expr {
                        span,
                        kind: ExprKind::Literal(Value::Unit),
                    });
                    out.push(Stmt {
                        span,
                        kind: StmtKind::Bind {
                            name: "result".into(),
                            declared: None,
                            expr: e,
                            mutable: false,
                        },
                    });
                    for en in ensures {
                        out.push(assert_stmt(en.clone()));
                    }
                    out.push(Stmt {
                        span,
                        kind: StmtKind::Return(Some(Expr {
                            span,
                            kind: ExprKind::Name("result".into()),
                        })),
                    });
                } else {
                    for en in ensures {
                        out.push(assert_stmt(en.clone()));
                    }
                    out.push(st);
                }
            }
            StmtKind::If { yes, no, .. } => {
                contract_rewrite_returns(yes, ensures, result_ty);
                contract_rewrite_returns(no, ensures, result_ty);
                out.push(st);
            }
            StmtKind::While { body, .. } | StmtKind::For { body, .. } => {
                contract_rewrite_returns(body, ensures, result_ty);
                out.push(st);
            }
            StmtKind::Match { arms, .. } => {
                for a in arms {
                    contract_rewrite_returns(&mut a.body, ensures, result_ty);
                }
                out.push(st);
            }
            _ => out.push(st),
        }
    }
    *stmts = out;
}

struct Parser {
    type_names: std::collections::HashMap<String, Ty>,
    toks: Vec<Token>,
    i: usize,
    limits: Limits,
    expr_depth: usize,
    block_depth: usize,
    stmt_depth: usize,
    typ_depth: usize,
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
        self.typ_depth += 1;
        if self.typ_depth > self.limits.max_ast_depth {
            self.typ_depth -= 1;
            return Err(err(
                "OMX-LIMIT-006",
                "type nesting depth exceeds limit",
                self.peek().span,
            ));
        }
        let r = self.typ_inner();
        self.typ_depth -= 1;
        r
    }
    #[inline(never)]
    fn typ_inner(&mut self) -> Result<Ty> {
        let (s, span) = self.need_id()?;
        let simple = match s.as_str() {
            "Int" => Some(Ty::Int),
            "UInt" => Some(Ty::UInt),
            "Float" => Some(Ty::Float),
            "Bool" => Some(Ty::Bool),
            "String" => Some(Ty::String),
            "Unit" => Some(Ty::Unit),
            "ListInt" => Some(Ty::ListInt),
            "ListString" => Some(Ty::ListString),
            "ListFloat" => Some(Ty::ListFloat),
            "ListBool" => Some(Ty::ListBool),
            "MapStringInt" => Some(Ty::MapStringInt),
            "MapStringString" => Some(Ty::MapStringString),
            "OptionInt" => Some(Ty::OptionInt),
            "OptionString" => Some(Ty::OptionString),
            "OptionFloat" => Some(Ty::OptionFloat),
            "OptionBool" => Some(Ty::OptionBool),
            "ResultInt" => Some(Ty::ResultInt),
            "ResultString" => Some(Ty::ResultString),
            "ResultFloat" => Some(Ty::ResultFloat),
            _ => self.type_names.get(&s).copied(),
        };
        if let Some(t) = simple {
            return Ok(t);
        }
        if (s == "List" || s == "Option" || s == "Result" || s == "Map" || s == "Array")
            && self.accept_op("<")
        {
            let a = self.typ()?;
            let out = match s.as_str() {
                "List" => match a {
                    Ty::Int => Ty::ListInt,
                    Ty::String => Ty::ListString,
                    Ty::Float => Ty::ListFloat,
                    Ty::Bool => Ty::ListBool,
                    _ => return Err(err("OMX-TYPE-001", "unsupported List element type", span)),
                },
                "Option" => Ty::option_of(a)
                    .ok_or_else(|| err("OMX-TYPE-001", "unsupported Option element type", span))?,
                "Result" => {
                    self.need_op(",")?;
                    let e = self.typ()?;
                    if e != Ty::String {
                        return Err(err(
                            "OMX-TYPE-001",
                            "Result error type must be String in G4",
                            span,
                        ));
                    }
                    Ty::result_of(a)
                        .ok_or_else(|| err("OMX-TYPE-001", "unsupported Result type", span))?
                }
                "Map" => {
                    if a != Ty::String {
                        return Err(err("OMX-TYPE-001", "Map key must be String in G4", span));
                    }
                    self.need_op(",")?;
                    match self.typ()? {
                        Ty::Int => Ty::MapStringInt,
                        Ty::String => Ty::MapStringString,
                        _ => return Err(err("OMX-TYPE-001", "unsupported Map value type", span)),
                    }
                }
                _ => {
                    self.need_op(",")?;
                    let t = self.take();
                    let n = match t.tok {
                        Tok::Int(ref x) => x
                            .parse::<u16>()
                            .map_err(|_| err("OMX-TYPE-001", "array size out of range", t.span))?,
                        _ => {
                            return Err(err(
                                "OMX-TYPE-001",
                                "array size must be integer literal",
                                t.span,
                            ))
                        }
                    };
                    match a {
                        Ty::Int => Ty::ArrayInt(n),
                        Ty::String => Ty::ArrayString(n),
                        _ => {
                            return Err(err("OMX-TYPE-001", "unsupported Array element type", span))
                        }
                    }
                }
            };
            self.need_op(">")?;
            return Ok(out);
        }
        Err(err("OMX-TYPE-001", format!("unknown type {s}"), span))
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
    fn program(&mut self) -> Result<Program> {
        // Pre-scan declarations so types resolve regardless of order.
        {
            let mut i = 0;
            let (mut sid, mut eid) = (0u16, 0u16);
            while i + 1 < self.toks.len() {
                match (&self.toks[i].tok, &self.toks[i + 1].tok) {
                    (Tok::Struct, Tok::Id(n)) => {
                        self.type_names.insert(n.clone(), Ty::Record(sid));
                        sid += 1;
                    }
                    (Tok::EnumKw, Tok::Id(n)) => {
                        self.type_names.insert(n.clone(), Ty::Enum(eid));
                        eid += 1;
                    }
                    _ => {}
                }
                i += 1;
            }
        }
        let mut prog = Program::default();
        while self.peek().tok != Tok::Eof {
            let r: Result<()> = (|| match self.peek().tok {
                Tok::Struct => {
                    prog.structs.push(self.struct_decl()?);
                    Ok(())
                }
                Tok::EnumKw => {
                    prog.enums.push(self.enum_decl()?);
                    Ok(())
                }
                _ => {
                    prog.functions.push(self.function()?);
                    Ok(())
                }
            })();
            if let Err(e) = r {
                if !self.recovering {
                    return Err(e);
                }
                self.diags.push(e);
                if self.diags.len() >= 20 {
                    break;
                }
                while self.peek().tok != Tok::Eof
                    && !matches!(self.peek().tok, Tok::Fn | Tok::Struct | Tok::EnumKw)
                {
                    self.take();
                }
            }
        }
        Ok(prog)
    }
    fn struct_decl(&mut self) -> Result<StructDecl> {
        let t = self.take();
        let (name, span) = self.need_id()?;
        self.need_op("{")?;
        let mut fields = Vec::new();
        while self.peek().tok != Tok::Op("}") {
            let (f, fs) = self.need_id()?;
            self.need_op(":")?;
            let ty = self.typ()?;
            fields.push((f, ty, fs));
            if !self.accept_op(",") {
                break;
            }
        }
        self.need_op("}")?;
        let _ = t;
        Ok(StructDecl { name, span, fields })
    }
    fn enum_decl(&mut self) -> Result<EnumDecl> {
        self.take();
        let (name, span) = self.need_id()?;
        self.need_op("{")?;
        let mut variants = Vec::new();
        while self.peek().tok != Tok::Op("}") {
            let (v, vs) = self.need_id()?;
            let payload = if self.accept_op("(") {
                let ty = self.typ()?;
                self.need_op(")")?;
                Some(ty)
            } else {
                None
            };
            variants.push((v, payload, vs));
            if !self.accept_op(",") {
                break;
            }
        }
        self.need_op("}")?;
        Ok(EnumDecl {
            name,
            span,
            variants,
        })
    }
    fn pattern(&mut self) -> Result<Pattern> {
        let t = self.take();
        match t.tok {
            Tok::Id(ref n) if n == "_" => Ok(Pattern::Wildcard),
            Tok::True => Ok(Pattern::Bool(true)),
            Tok::False => Ok(Pattern::Bool(false)),
            Tok::Int(ref x) => {
                Ok(Pattern::Int(x.parse().map_err(|_| {
                    err("OMX-TYPE-002", "integer out of range", t.span)
                })?))
            }
            Tok::Op("-") => {
                let n = self.take();
                match n.tok {
                    Tok::Int(ref x) => {
                        Ok(Pattern::Int(-x.parse::<i64>().map_err(|_| {
                            err("OMX-TYPE-002", "integer out of range", t.span)
                        })?))
                    }
                    _ => Err(err("OMX-COMP-001", "expected pattern", t.span)),
                }
            }
            Tok::Str(x) => Ok(Pattern::Str(x)),
            Tok::Id(n) => {
                let bind = |p: &mut Self| -> Result<Option<String>> {
                    if p.accept_op("(") {
                        let (b, _) = p.need_id()?;
                        p.need_op(")")?;
                        Ok(if b == "_" { None } else { Some(b) })
                    } else {
                        Ok(None)
                    }
                };
                match n.as_str() {
                    "Some" => Ok(Pattern::SomePat(bind(self)?)),
                    "None" => Ok(Pattern::NonePat),
                    "Ok" => Ok(Pattern::OkPat(bind(self)?)),
                    "Err" => Ok(Pattern::ErrPat(bind(self)?)),
                    _ => {
                        if self.accept_op(".") {
                            let (v, _) = self.need_id()?;
                            return Ok(Pattern::Variant(v, bind(self)?));
                        }
                        if self.peek().tok == Tok::Op("(") {
                            let b = bind(self)?;
                            return Ok(Pattern::Variant(n, b));
                        }
                        // Capitalized name = unit variant, lowercase = binding.
                        if n.chars()
                            .next()
                            .map(|c| c.is_ascii_uppercase())
                            .unwrap_or(false)
                        {
                            Ok(Pattern::Variant(n, None))
                        } else {
                            Ok(Pattern::Binding(n))
                        }
                    }
                }
            }
            _ => Err(err("OMX-COMP-001", "expected pattern", t.span)),
        }
    }
    fn function(&mut self) -> Result<Function> {
        let t = self.take();
        if t.tok != Tok::Fn {
            return Err(err("OMX-COMP-001", "expected fn", t.span));
        }
        let (name, span) = self.need_id()?;
        self.need_op("(")?;
        let mut params = Vec::new();
        let mut param_modes = Vec::new();
        if self.peek().tok != Tok::Op(")") {
            loop {
                // G5: optional take/inout mode before param name.
                let mode = match &self.peek().tok {
                    Tok::Id(s) if s == "take" => {
                        self.take();
                        Mode::Take
                    }
                    Tok::Id(s) if s == "inout" => {
                        self.take();
                        Mode::Inout
                    }
                    _ => Mode::Borrow,
                };
                param_modes.push(mode);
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
        let mut requires = Vec::new();
        let mut ensures = Vec::new();
        let mut contracts = Vec::new();
        loop {
            let kw = match &self.peek().tok {
                Tok::Id(w) if w == "requires" => Some(true),
                Tok::Id(w) if w == "ensures" => Some(false),
                _ => None,
            };
            let Some(is_req) = kw else { break };
            self.take();
            let e = self.expr(0)?;
            contract_check_pure(&e, !is_req)?;
            contracts.push(ContractObligation {
                kind: if is_req { "requires" } else { "ensures" },
                span: e.span,
                expr: format!("{:?}", e.kind),
                ty: Ty::Bool,
                enforcement: "runtime-checked",
            });
            if is_req {
                requires.push(e);
            } else {
                ensures.push(e);
            }
        }
        let mut body = self.block()?;
        if !requires.is_empty() || !ensures.is_empty() {
            let mut olds = Vec::new();
            for e in ensures.iter_mut() {
                contract_rewrite_old(e, &mut olds);
            }
            let mut prefix = Vec::new();
            for n in &olds {
                prefix.push(Stmt {
                    span,
                    kind: StmtKind::Bind {
                        name: format!("__old_{n}"),
                        declared: None,
                        expr: Expr {
                            span,
                            kind: ExprKind::Name(n.clone()),
                        },
                        mutable: false,
                    },
                });
            }
            for e in requires {
                prefix.push(assert_stmt(e));
            }
            contract_rewrite_returns(&mut body, &ensures, result);
            // Implicit fallthrough return: check ensures with result
            // bound only when Unit (non-Unit fallthrough is a type error
            // downstream if reachable without return).
            if result == Ty::Unit {
                for e in &ensures {
                    body.push(assert_stmt(e.clone()));
                }
            }
            prefix.extend(body);
            body = prefix;
        }
        Ok(Function {
            name,
            span,
            params,
            param_modes,
            result,
            body,
            contracts,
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
        // Bounds else-if chains and nested statements deterministically
        // before stack exhaustion (block_depth alone misses else-if).
        self.stmt_depth += 1;
        if self.stmt_depth > self.limits.max_ast_depth {
            self.stmt_depth -= 1;
            return Err(err(
                "OMX-LIMIT-006",
                "statement nesting depth exceeds limit",
                self.peek().span,
            ));
        }
        let r = self.stmt_inner();
        self.stmt_depth -= 1;
        r
    }
    #[inline(never)]
    #[allow(unused_variables, unreachable_code)] // extracted-arm bindings
    fn stmt_inner(&mut self) -> Result<Stmt> {
        let t = self.peek().clone();
        match t.tok {
            Tok::Let | Tok::Var => self.parse_stmt_0_tok_let_tok_var(t),
            Tok::Return => self.parse_stmt_1_tok_return(t),
            Tok::If => self.parse_stmt_2_tok_if(t),
            Tok::While => self.parse_stmt_3_tok_while(t),
            Tok::For => self.parse_stmt_4_tok_for(t),
            Tok::Match => self.parse_stmt_5_tok_match(t),
            Tok::Break => self.parse_stmt_6_tok_break(t),
            Tok::Continue => self.parse_stmt_7_tok_continue(t),
            Tok::Id(ref name)
                if self.toks.get(self.i + 1).map(|x| &x.tok) == Some(&Tok::Op("."))
                    && matches!(self.toks.get(self.i + 2).map(|x| &x.tok), Some(Tok::Id(_)))
                    && self.toks.get(self.i + 3).map(|x| &x.tok) == Some(&Tok::Op("=")) =>
            {
                let name = name.clone();
                self.take();
                self.take();
                let (field, _) = self.need_id()?;
                self.need_op("=")?;
                let expr = self.expr(1)?;
                self.need_op(";")?;
                Ok(Stmt {
                    span: t.span,
                    kind: StmtKind::FieldAssign { name, field, expr },
                })
            }
            Tok::Id(ref name)
                if self.toks.get(self.i + 1).map(|x| &x.tok) == Some(&Tok::Op("[")) && {
                    let mut depth = 0usize;
                    let mut j = self.i + 1;
                    let mut is_assign = false;
                    while j < self.toks.len() {
                        match &self.toks[j].tok {
                            Tok::Op("[") => depth += 1,
                            Tok::Op("]") => {
                                depth -= 1;
                                if depth == 0 {
                                    is_assign =
                                        self.toks.get(j + 1).map(|x| &x.tok) == Some(&Tok::Op("="));
                                    break;
                                }
                            }
                            Tok::Eof => break,
                            _ => {}
                        }
                        j += 1;
                    }
                    is_assign
                } =>
            {
                let name = name.clone();
                self.take();
                self.need_op("[")?;
                let index = self.expr(1)?;
                self.need_op("]")?;
                self.need_op("=")?;
                let expr = self.expr(1)?;
                self.need_op(";")?;
                Ok(Stmt {
                    span: t.span,
                    kind: StmtKind::IndexAssign { name, index, expr },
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
            _ => self.parse_stmt_8_(t),
        }
    }
    #[inline(never)]
    #[allow(unused_variables, unreachable_code)]
    fn parse_stmt_0_tok_let_tok_var(&mut self, t: Token) -> Result<Stmt> {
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
    #[inline(never)]
    #[allow(unused_variables, unreachable_code)]
    fn parse_stmt_1_tok_return(&mut self, t: Token) -> Result<Stmt> {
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
    #[inline(never)]
    #[allow(unused_variables, unreachable_code)]
    fn parse_stmt_2_tok_if(&mut self, t: Token) -> Result<Stmt> {
        self.take();
        let cond = self.expr(1)?;
        let yes = self.block()?;
        let no = if self.peek().tok == Tok::Else {
            self.take();
            if self.peek().tok == Tok::If {
                vec![self.stmt()?]
            } else {
                self.block()?
            }
        } else {
            Vec::new()
        };
        Ok(Stmt {
            span: t.span,
            kind: StmtKind::If { cond, yes, no },
        })
    }
    #[inline(never)]
    #[allow(unused_variables, unreachable_code)]
    fn parse_stmt_3_tok_while(&mut self, t: Token) -> Result<Stmt> {
        self.take();
        let cond = self.expr(1)?;
        let body = self.block()?;
        Ok(Stmt {
            span: t.span,
            kind: StmtKind::While { cond, body },
        })
    }
    #[inline(never)]
    #[allow(unused_variables, unreachable_code)]
    fn parse_stmt_4_tok_for(&mut self, t: Token) -> Result<Stmt> {
        self.take();
        let (name, _) = self.need_id()?;
        if self.take().tok != Tok::In {
            return Err(err("OMX-COMP-001", "expected in", t.span));
        }
        let iter = self.expr(1)?;
        let body = self.block()?;
        Ok(Stmt {
            span: t.span,
            kind: StmtKind::For { name, iter, body },
        })
    }
    #[inline(never)]
    #[allow(unused_variables, unreachable_code)]
    fn parse_stmt_5_tok_match(&mut self, t: Token) -> Result<Stmt> {
        self.take();
        let scrut = self.expr(1)?;
        self.need_op("{")?;
        let mut arms = Vec::new();
        while self.peek().tok != Tok::Op("}") {
            let ps = self.peek().span;
            let pattern = self.pattern()?;
            self.need_op("=>")?;
            let body = self.block()?;
            arms.push(MatchArm {
                pattern,
                span: ps,
                body,
            });
        }
        self.need_op("}")?;
        Ok(Stmt {
            span: t.span,
            kind: StmtKind::Match { scrut, arms },
        })
    }
    #[inline(never)]
    #[allow(unused_variables, unreachable_code)]
    fn parse_stmt_6_tok_break(&mut self, t: Token) -> Result<Stmt> {
        self.take();
        self.need_op(";")?;
        Ok(Stmt {
            span: t.span,
            kind: StmtKind::Break,
        })
    }
    #[inline(never)]
    #[allow(unused_variables, unreachable_code)]
    fn parse_stmt_7_tok_continue(&mut self, t: Token) -> Result<Stmt> {
        self.take();
        self.need_op(";")?;
        Ok(Stmt {
            span: t.span,
            kind: StmtKind::Continue,
        })
    }
    #[inline(never)]
    #[allow(unused_variables, unreachable_code)]
    fn parse_stmt_8_(&mut self, t: Token) -> Result<Stmt> {
        let expr = self.expr(1)?;
        self.need_op(";")?;
        Ok(Stmt {
            span: t.span,
            kind: StmtKind::Expr(expr),
        })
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
    /// Stack-safe prefix parsing: a run of `!`/`-` is consumed
    /// iteratively, not by recursive descent. Logical depth accounting
    /// is preserved exactly: k prefix ops plus the operand occupy
    /// expr_depth + k levels, rejected with OMX-LIMIT-006 beyond the
    /// limit (the lexer pre-check normally rejects long runs first).
    #[inline(never)]
    fn prefix_expr(&mut self, first_op: &'static str, first_span: Span) -> Result<Expr> {
        let mut ops: Vec<(&'static str, Span)> = vec![(first_op, first_span)];
        loop {
            match self.peek().tok {
                Tok::Op("!") => {
                    let t = self.take();
                    ops.push(("!", t.span));
                }
                Tok::Op("-") => {
                    let t = self.take();
                    ops.push(("-", t.span));
                }
                _ => break,
            }
            if self.expr_depth + ops.len() > self.limits.max_expr_depth {
                return Err(err(
                    "OMX-LIMIT-006",
                    "expression depth exceeds limit",
                    self.peek().span,
                ));
            }
        }
        // i64::MIN literal: innermost `-` directly before the literal.
        let mut base = if ops.last().map(|o| o.0) == Some("-")
            && matches!(&self.peek().tok, Tok::Int(v) if v == "9223372036854775808")
        {
            self.take();
            let (_, span) = ops.pop().unwrap();
            Expr {
                span,
                kind: ExprKind::Literal(Value::Int(i64::MIN)),
            }
        } else {
            self.expr(7)?
        };
        for (op, span) in ops.into_iter().rev() {
            base = Expr {
                span,
                kind: ExprKind::Unary {
                    op,
                    expr: Box::new(base),
                },
            };
        }
        Ok(base)
    }
    #[inline(never)]
    #[allow(unused_variables, unreachable_code)] // extracted-arm bindings
    fn expr_inner(&mut self, min: u8) -> Result<Expr> {
        let t = self.take();
        let span = t.span;
        let left = match &t.tok {
            Tok::Op("!") => self.prefix_expr("!", t.span)?,
            Tok::Op("-") => self.prefix_expr("-", t.span)?,
            Tok::Op("(") => self.parse_expr_0_tok_op(t)?,
            Tok::Int(_) => self.parse_expr_1_tok_int_s(t)?,
            Tok::Str(s) => Expr {
                span,
                kind: ExprKind::Literal(Value::String(s.clone())),
            },
            Tok::Float(_) => self.parse_expr_2_tok_float_x(t)?,
            Tok::UInt(_) => self.parse_expr_3_tok_uint_x(t)?,
            Tok::Op("[") => self.parse_expr_4_tok_op(t)?,
            Tok::Match => self.parse_expr_5_tok_match(t)?,
            Tok::True => Expr {
                span,
                kind: ExprKind::Literal(Value::Bool(true)),
            },
            Tok::False => Expr {
                span,
                kind: ExprKind::Literal(Value::Bool(false)),
            },
            Tok::Id(_) => self.parse_expr_6_tok_id_name(t)?,
            _ => return Err(err("OMX-COMP-001", "expected expression", t.span)),
        };
        self.finish_expr(left, span, min)
    }
    #[inline(never)]
    fn finish_expr(&mut self, mut left: Expr, span: Span, min: u8) -> Result<Expr> {
        loop {
            if self.accept_op("[") {
                let idx = self.expr(1)?;
                self.need_op("]")?;
                left = Expr {
                    span,
                    kind: ExprKind::Index {
                        base: Box::new(left),
                        index: Box::new(idx),
                    },
                };
            } else if self.peek().tok == Tok::Op(".") {
                // Field access (not float, lexer handled).
                self.take();
                let (field, _) = self.need_id()?;
                left = Expr {
                    span,
                    kind: ExprKind::Field {
                        base: Box::new(left),
                        field,
                    },
                };
            } else {
                break;
            }
        }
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
    #[inline(never)]
    #[allow(unused_variables, unreachable_code)]
    fn parse_expr_0_tok_op(&mut self, t: Token) -> Result<Expr> {
        let Tok::Op("(") = t.tok else { unreachable!() };
        Ok({
            let e = self.expr(1)?;
            self.need_op(")")?;
            e
        })
    }
    #[inline(never)]
    #[allow(unused_variables, unreachable_code)]
    fn parse_expr_1_tok_int_s(&mut self, t: Token) -> Result<Expr> {
        let Tok::Int(s) = t.tok else { unreachable!() };
        Ok({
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
        })
    }
    #[inline(never)]
    #[allow(unused_variables, unreachable_code)]
    fn parse_expr_2_tok_float_x(&mut self, t: Token) -> Result<Expr> {
        let Tok::Float(x) = t.tok else { unreachable!() };
        Ok({
            let v: f64 = x
                .parse()
                .map_err(|_| err("OMX-TYPE-002", "float out of range", t.span))?;
            if !v.is_finite() {
                return Err(err("OMX-TYPE-002", "float literal must be finite", t.span));
            }
            Expr {
                span: t.span,
                kind: ExprKind::Literal(Value::Float(v)),
            }
        })
    }
    #[inline(never)]
    #[allow(unused_variables, unreachable_code)]
    fn parse_expr_3_tok_uint_x(&mut self, t: Token) -> Result<Expr> {
        let Tok::UInt(x) = t.tok else { unreachable!() };
        Ok({
            let v: u64 = x
                .parse()
                .map_err(|_| err("OMX-TYPE-002", "unsigned integer out of range", t.span))?;
            Expr {
                span: t.span,
                kind: ExprKind::Literal(Value::UInt(v)),
            }
        })
    }
    #[inline(never)]
    #[allow(unused_variables, unreachable_code)]
    fn parse_expr_4_tok_op(&mut self, t: Token) -> Result<Expr> {
        let Tok::Op("[") = t.tok else { unreachable!() };
        Ok({
            let mut items = Vec::new();
            if self.peek().tok != Tok::Op("]") {
                loop {
                    items.push(self.expr(1)?);
                    if !self.accept_op(",") {
                        break;
                    }
                    if self.peek().tok == Tok::Op("]") {
                        break;
                    }
                }
            }
            self.need_op("]")?;
            Expr {
                span: t.span,
                kind: ExprKind::List(items),
            }
        })
    }
    #[inline(never)]
    #[allow(unused_variables, unreachable_code)]
    fn parse_expr_5_tok_match(&mut self, t: Token) -> Result<Expr> {
        let Tok::Match = t.tok else { unreachable!() };
        Ok({
            let scrut = self.expr(1)?;
            self.need_op("{")?;
            let mut arms = Vec::new();
            while self.peek().tok != Tok::Op("}") {
                let ps = self.peek().span;
                let pattern = self.pattern()?;
                self.need_op("=>")?;
                let expr = self.expr(1)?;
                arms.push(MatchArmExpr {
                    pattern,
                    span: ps,
                    expr,
                });
                if !self.accept_op(",") {
                    break;
                }
            }
            self.need_op("}")?;
            Expr {
                span: t.span,
                kind: ExprKind::MatchExpr {
                    scrut: Box::new(scrut),
                    arms,
                },
            }
        })
    }
    #[inline(never)]
    #[allow(unused_variables, unreachable_code)]
    fn parse_expr_6_tok_id_name(&mut self, t: Token) -> Result<Expr> {
        let Tok::Id(name) = t.tok else { unreachable!() };
        if matches!(self.type_names.get(&name), Some(Ty::Record(_)))
            && self.peek().tok == Tok::Op("{")
        {
            self.parse_record_lit(name, t.span)
        } else if matches!(self.type_names.get(&name), Some(Ty::Enum(_)))
            && self.peek().tok == Tok::Op(".")
        {
            self.parse_enum_ctor(name, t.span)
        } else if self.peek().tok == Tok::Op("(") {
            self.parse_call(name, t.span)
        } else {
            Ok(Expr {
                span: t.span,
                kind: ExprKind::Name(name),
            })
        }
    }
    #[inline(never)]
    fn parse_record_lit(&mut self, name: String, span: Span) -> Result<Expr> {
        self.take();
        let mut fields = Vec::new();
        while self.peek().tok != Tok::Op("}") {
            let (f, _) = self.need_id()?;
            self.need_op(":")?;
            let e = self.expr(1)?;
            fields.push((f, e));
            if !self.accept_op(",") {
                break;
            }
        }
        self.need_op("}")?;
        Ok(Expr {
            span,
            kind: ExprKind::RecordLit { name, fields },
        })
    }
    #[inline(never)]
    fn parse_enum_ctor(&mut self, name: String, span: Span) -> Result<Expr> {
        self.take();
        let (variant, _) = self.need_id()?;
        let arg = if self.accept_op("(") {
            let e = self.expr(1)?;
            self.need_op(")")?;
            Some(Box::new(e))
        } else {
            None
        };
        Ok(Expr {
            span,
            kind: ExprKind::EnumCtor {
                enum_name: name,
                variant,
                arg,
            },
        })
    }
    #[inline(never)]
    fn parse_call(&mut self, name: String, span: Span) -> Result<Expr> {
        self.take();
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
        Ok(Expr {
            span,
            kind: ExprKind::Call { name, args },
        })
    }
}

pub fn parse(source: &str, limits: &Limits) -> Result<Program> {
    limits.validate()?;
    let toks = lex(source, limits)?;
    let prog = Parser {
        type_names: Default::default(),
        toks,
        i: 0,
        limits: *limits,
        expr_depth: 0,
        block_depth: 0,
        stmt_depth: 0,
        typ_depth: 0,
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
                ExprKind::List(items) => {
                    for a in items {
                        stack.push((a, d + 1));
                    }
                }
                ExprKind::Index { base, index } => {
                    stack.push((base, d + 1));
                    stack.push((index, d + 1));
                }
                ExprKind::Field { base, .. } => stack.push((base, d + 1)),
                ExprKind::RecordLit { fields, .. } => {
                    for (_, a) in fields {
                        stack.push((a, d + 1));
                    }
                }
                ExprKind::EnumCtor { arg: Some(a), .. } => stack.push((a, d + 1)),
                ExprKind::MatchExpr { scrut, arms } => {
                    stack.push((scrut, d + 1));
                    for a in arms {
                        stack.push((&a.expr, d + 1));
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
            StmtKind::For { iter, body, .. } => {
                expr_depth(iter, limits)?;
                for x in body {
                    stmt_depth(x, limits)?;
                }
                Ok(())
            }
            StmtKind::Match { scrut, arms } => {
                expr_depth(scrut, limits)?;
                for a in arms {
                    for x in &a.body {
                        stmt_depth(x, limits)?;
                    }
                }
                Ok(())
            }
            StmtKind::FieldAssign { expr, .. } => expr_depth(expr, limits),
            StmtKind::IndexAssign { index, expr, .. } => {
                expr_depth(index, limits)?;
                expr_depth(expr, limits)
            }
            StmtKind::Break | StmtKind::Continue => Ok(()),
        }
    }
    for f in &prog.functions {
        for s in &f.body {
            stmt_depth(s, limits)?;
        }
    }
    Ok(prog)
}

pub fn parse_bytes(bytes: &[u8], limits: &Limits) -> Result<Program> {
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
pub fn parse_recovering(source: &str, limits: &Limits) -> (Program, Vec<Diagnostic>) {
    if let Err(e) = limits.validate() {
        return (Program::default(), vec![e]);
    }
    let toks = match lex(source, limits) {
        Ok(t) => t,
        Err(e) => return (Program::default(), vec![e]),
    };
    let mut parser = Parser {
        type_names: Default::default(),
        toks,
        i: 0,
        limits: *limits,
        expr_depth: 0,
        block_depth: 0,
        stmt_depth: 0,
        typ_depth: 0,
        diags: Vec::new(),
        recovering: true,
    };
    let funcs = parser.program().unwrap_or_default();
    parser.diags.truncate(20);
    (funcs, parser.diags)
}
