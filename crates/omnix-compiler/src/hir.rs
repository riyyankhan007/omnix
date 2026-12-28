//! COMP-03/04, LANG-03/12/13, EFF-01: resolution + type checking -> typed HIR.
use crate::diagnostics::{Diagnostic, Result, Span};
use crate::syntax::{Expr, ExprKind, Function, Stmt, StmtKind, Ty, Value};
use std::collections::{BTreeSet, HashMap};

#[derive(Clone, Debug)]
pub struct LocalDecl {
    pub name: String,
    pub ty: Ty,
    pub mutable: bool,
    pub param: bool,
}
#[derive(Clone, Debug)]
pub enum HirExprKind {
    Literal(Value),
    Local(usize),
    Call {
        name: String,
        args: Vec<HirExpr>,
    },
    Print(Box<HirExpr>),
    Unary {
        op: &'static str,
        expr: Box<HirExpr>,
    },
    Binary {
        op: &'static str,
        left: Box<HirExpr>,
        right: Box<HirExpr>,
    },
}
#[derive(Clone, Debug)]
pub struct HirExpr {
    pub ty: Ty,
    pub span: Span,
    pub kind: HirExprKind,
}
#[derive(Clone, Debug)]
pub enum HirStmtKind {
    Bind {
        local: usize,
        expr: HirExpr,
    },
    Assign {
        local: usize,
        expr: HirExpr,
    },
    Return(Option<HirExpr>),
    If {
        cond: HirExpr,
        yes: Vec<HirStmt>,
        no: Vec<HirStmt>,
    },
    While {
        cond: HirExpr,
        body: Vec<HirStmt>,
    },
    Expr(HirExpr),
}
#[derive(Clone, Debug)]
pub struct HirStmt {
    pub span: Span,
    pub kind: HirStmtKind,
}
#[derive(Clone, Debug)]
pub struct HirFunction {
    pub name: String,
    pub span: Span,
    pub params: Vec<usize>,
    pub result: Ty,
    pub locals: Vec<LocalDecl>,
    pub body: Vec<HirStmt>,
    pub effects: BTreeSet<&'static str>,
}
#[derive(Clone, Debug)]
pub struct HirProgram {
    pub functions: Vec<HirFunction>,
}
impl HirProgram {
    pub fn get(&self, name: &str) -> Option<&HirFunction> {
        self.functions.iter().find(|f| f.name == name)
    }
}

fn err(code: &'static str, msg: impl Into<String>, span: Span) -> Diagnostic {
    Diagnostic::new(code, msg, span)
}

struct Checker<'a> {
    sigs: HashMap<String, (Vec<Ty>, Ty)>,
    locals: Vec<LocalDecl>,
    scopes: Vec<HashMap<String, usize>>,
    result: Ty,
    direct_effect: bool,
    _m: std::marker::PhantomData<&'a ()>,
}
impl Checker<'_> {
    fn expect(&self, actual: Ty, expected: Ty, span: Span) -> Result<()> {
        if actual != expected {
            return Err(err(
                "OMX-COMP-001",
                format!("expected {}, got {}", expected.name(), actual.name()),
                span,
            ));
        }
        Ok(())
    }
    fn lookup(&self, name: &str, span: Span) -> Result<usize> {
        for s in self.scopes.iter().rev() {
            if let Some(id) = s.get(name) {
                return Ok(*id);
            }
        }
        Err(err(
            "OMX-RESOLVE-001",
            format!("undefined variable {name}"),
            span,
        ))
    }
    fn block(&mut self, body: &[Stmt], nested: bool) -> Result<(Vec<HirStmt>, bool)> {
        if nested {
            self.scopes.push(HashMap::new());
        }
        let mut out = Vec::new();
        let mut returned = false;
        let mut result = Ok(());
        for s in body {
            if returned {
                result = Err(err("OMX-COMP-001", "unreachable statement", s.span));
                break;
            }
            match self.stmt(s) {
                Ok((h, r)) => {
                    out.push(h);
                    returned = r;
                }
                Err(e) => {
                    result = Err(e);
                    break;
                }
            }
        }
        if nested {
            self.scopes.pop();
        }
        result?;
        Ok((out, returned))
    }
    fn stmt(&mut self, s: &Stmt) -> Result<(HirStmt, bool)> {
        let (kind, returned) = match &s.kind {
            StmtKind::Bind {
                name,
                declared,
                expr,
                mutable,
            } => {
                if self.scopes.last().unwrap().contains_key(name) {
                    return Err(err("OMX-COMP-001", "duplicate variable", s.span));
                }
                let e = self.expr(expr)?;
                if let Some(d) = declared {
                    self.expect(e.ty, *d, s.span)?;
                }
                if e.ty == Ty::Unit {
                    return Err(err("OMX-COMP-001", "cannot bind Unit", s.span));
                }
                let id = self.locals.len();
                self.locals.push(LocalDecl {
                    name: name.clone(),
                    ty: e.ty,
                    mutable: *mutable,
                    param: false,
                });
                self.scopes.last_mut().unwrap().insert(name.clone(), id);
                (HirStmtKind::Bind { local: id, expr: e }, false)
            }
            StmtKind::Assign { name, expr } => {
                let id = self.lookup(name, s.span)?;
                if !self.locals[id].mutable {
                    return Err(err(
                        "OMX-COMP-001",
                        "cannot assign to immutable binding",
                        s.span,
                    ));
                }
                let e = self.expr(expr)?;
                self.expect(e.ty, self.locals[id].ty, s.span)?;
                (HirStmtKind::Assign { local: id, expr: e }, false)
            }
            StmtKind::Return(expr) => {
                let e = match expr {
                    Some(x) => Some(self.expr(x)?),
                    None => None,
                };
                self.expect(
                    e.as_ref().map(|x| x.ty).unwrap_or(Ty::Unit),
                    self.result,
                    s.span,
                )?;
                (HirStmtKind::Return(e), true)
            }
            StmtKind::If { cond, yes, no } => {
                let c = self.expr(cond)?;
                self.expect(c.ty, Ty::Bool, s.span)?;
                let (y, yr) = self.block(yes, true)?;
                let (n, nr) = self.block(no, true)?;
                (
                    HirStmtKind::If {
                        cond: c,
                        yes: y,
                        no: n,
                    },
                    yr && nr,
                )
            }
            StmtKind::While { cond, body } => {
                let c = self.expr(cond)?;
                self.expect(c.ty, Ty::Bool, s.span)?;
                let (b, _) = self.block(body, true)?;
                (HirStmtKind::While { cond: c, body: b }, false)
            }
            StmtKind::Expr(expr) => (HirStmtKind::Expr(self.expr(expr)?), false),
        };
        Ok((HirStmt { span: s.span, kind }, returned))
    }
    fn expr(&mut self, e: &Expr) -> Result<HirExpr> {
        let (ty, kind) = match &e.kind {
            ExprKind::Literal(v) => (v.ty(), HirExprKind::Literal(v.clone())),
            ExprKind::Name(name) => {
                let id = self.lookup(name, e.span)?;
                (self.locals[id].ty, HirExprKind::Local(id))
            }
            ExprKind::Call { name, args } => {
                let mut hargs = Vec::new();
                for a in args {
                    hargs.push(self.expr(a)?);
                }
                if name == "print" {
                    if hargs.len() != 1 || hargs[0].ty == Ty::Unit {
                        return Err(err(
                            "OMX-COMP-001",
                            "print expects one non-Unit value",
                            e.span,
                        ));
                    }
                    self.direct_effect = true;
                    (
                        Ty::Unit,
                        HirExprKind::Print(Box::new(hargs.into_iter().next().unwrap())),
                    )
                } else {
                    let (params, result) = self.sigs.get(name).cloned().ok_or_else(|| {
                        err("OMX-COMP-001", format!("unknown function {name}"), e.span)
                    })?;
                    if hargs.iter().map(|a| a.ty).collect::<Vec<_>>() != params {
                        return Err(err(
                            "OMX-COMP-001",
                            format!("invalid arguments for {name}"),
                            e.span,
                        ));
                    }
                    (
                        result,
                        HirExprKind::Call {
                            name: name.clone(),
                            args: hargs,
                        },
                    )
                }
            }
            ExprKind::Unary { op, expr } => {
                let h = self.expr(expr)?;
                let ty = if *op == "!" { Ty::Bool } else { Ty::Int };
                self.expect(h.ty, ty, e.span)?;
                (
                    ty,
                    HirExprKind::Unary {
                        op,
                        expr: Box::new(h),
                    },
                )
            }
            ExprKind::Binary { op, left, right } => {
                let l = self.expr(left)?;
                let r = self.expr(right)?;
                self.expect(r.ty, l.ty, e.span)?;
                let ty = match *op {
                    "&&" | "||" => {
                        self.expect(l.ty, Ty::Bool, e.span)?;
                        Ty::Bool
                    }
                    "==" | "!=" => {
                        if l.ty == Ty::Unit {
                            return Err(err("OMX-COMP-001", "Unit cannot be compared", e.span));
                        }
                        Ty::Bool
                    }
                    "+" if l.ty == Ty::String => Ty::String,
                    "<" | ">" | "<=" | ">=" => {
                        self.expect(l.ty, Ty::Int, e.span)?;
                        Ty::Bool
                    }
                    _ => {
                        self.expect(l.ty, Ty::Int, e.span)?;
                        Ty::Int
                    }
                };
                (
                    ty,
                    HirExprKind::Binary {
                        op,
                        left: Box::new(l),
                        right: Box::new(r),
                    },
                )
            }
        };
        Ok(HirExpr {
            ty,
            span: e.span,
            kind,
        })
    }
}

pub fn check(funcs: &[Function]) -> Result<HirProgram> {
    let mut sigs = HashMap::new();
    for f in funcs {
        if f.name == "print" || sigs.contains_key(&f.name) {
            return Err(err(
                "OMX-RESOLVE-002",
                "duplicate or reserved function",
                f.span,
            ));
        }
        sigs.insert(
            f.name.clone(),
            (f.params.iter().map(|p| p.1).collect::<Vec<_>>(), f.result),
        );
    }
    let main = funcs
        .iter()
        .find(|f| f.name == "main")
        .ok_or_else(|| err("OMX-RESOLVE-003", "missing fn main()", Span::default()))?;
    if !main.params.is_empty() || main.result != Ty::Unit {
        return Err(err(
            "OMX-TYPE-003",
            "main must have signature fn main() -> Unit",
            main.span,
        ));
    }
    let mut out = Vec::new();
    for f in funcs {
        let mut c = Checker {
            sigs: sigs.clone(),
            locals: Vec::new(),
            scopes: vec![HashMap::new()],
            result: f.result,
            direct_effect: false,
            _m: std::marker::PhantomData,
        };
        let mut params = Vec::new();
        for (name, ty, span) in &f.params {
            if c.scopes[0].contains_key(name) {
                return Err(err("OMX-COMP-001", "duplicate parameter", *span));
            }
            if *ty == Ty::Unit {
                return Err(err(
                    "OMX-COMP-001",
                    "Unit parameters are not supported",
                    *span,
                ));
            }
            let id = c.locals.len();
            params.push(id);
            c.locals.push(LocalDecl {
                name: name.clone(),
                ty: *ty,
                mutable: false,
                param: true,
            });
            c.scopes[0].insert(name.clone(), id);
        }
        let (body, returned) = c.block(&f.body, false)?;
        if !returned && f.result != Ty::Unit {
            return Err(err("OMX-COMP-001", "not all paths return a value", f.span));
        }
        let mut effects = BTreeSet::new();
        if c.direct_effect {
            effects.insert("output");
        }
        out.push(HirFunction {
            name: f.name.clone(),
            span: f.span,
            params,
            result: f.result,
            locals: c.locals,
            body,
            effects,
        });
    }
    // EFF-01 transitive effect fixpoint over call graph.
    loop {
        let snapshot: HashMap<String, BTreeSet<&'static str>> = out
            .iter()
            .map(|f| (f.name.clone(), f.effects.clone()))
            .collect();
        let mut changed = false;
        for f in out.iter_mut() {
            fn calls(stmts: &[HirStmt], acc: &mut Vec<String>) {
                fn expr(e: &HirExpr, acc: &mut Vec<String>) {
                    match &e.kind {
                        HirExprKind::Call { name, args } => {
                            acc.push(name.clone());
                            for a in args {
                                expr(a, acc);
                            }
                        }
                        HirExprKind::Print(a) | HirExprKind::Unary { expr: a, .. } => expr(a, acc),
                        HirExprKind::Binary { left, right, .. } => {
                            expr(left, acc);
                            expr(right, acc);
                        }
                        _ => {}
                    }
                }
                for s in stmts {
                    match &s.kind {
                        HirStmtKind::Bind { expr: e, .. }
                        | HirStmtKind::Assign { expr: e, .. }
                        | HirStmtKind::Expr(e) => expr(e, acc),
                        HirStmtKind::Return(Some(e)) => expr(e, acc),
                        HirStmtKind::Return(None) => {}
                        HirStmtKind::If { cond, yes, no } => {
                            expr(cond, acc);
                            calls(yes, acc);
                            calls(no, acc);
                        }
                        HirStmtKind::While { cond, body } => {
                            expr(cond, acc);
                            calls(body, acc);
                        }
                    }
                }
            }
            let mut names = Vec::new();
            calls(&f.body, &mut names);
            for n in names {
                if let Some(eff) = snapshot.get(&n) {
                    for e in eff {
                        if f.effects.insert(e) {
                            changed = true;
                        }
                    }
                }
            }
        }
        if !changed {
            break;
        }
    }
    Ok(HirProgram { functions: out })
}

pub fn dump_hir(p: &HirProgram) -> String {
    let mut s = String::from("hir version 1\n");
    for f in &p.functions {
        s.push_str(&format!(
            "fn {} -> {} effects={:?}\n",
            f.name,
            f.result.name(),
            f.effects
        ));
        for (i, l) in f.locals.iter().enumerate() {
            s.push_str(&format!(
                "  local %{i} {}: {}{}\n",
                l.name,
                l.ty.name(),
                if l.mutable { " mut" } else { "" }
            ));
        }
        fn expr(e: &HirExpr, s: &mut String, ind: &str) {
            s.push_str(&format!("{ind}{}: ", e.ty.name()));
            match &e.kind {
                HirExprKind::Literal(v) => s.push_str(&format!("{v:?}\n")),
                HirExprKind::Local(id) => s.push_str(&format!("%{id}\n")),
                HirExprKind::Call { name, args } => {
                    s.push_str(&format!("call {name}\n"));
                    for a in args {
                        expr(a, s, &format!("{ind}  "));
                    }
                }
                HirExprKind::Print(a) => {
                    s.push_str("print\n");
                    expr(a, s, &format!("{ind}  "));
                }
                HirExprKind::Unary { op, expr: a } => {
                    s.push_str(&format!("unary {op}\n"));
                    expr(a, s, &format!("{ind}  "));
                }
                HirExprKind::Binary { op, left, right } => {
                    s.push_str(&format!("binary {op}\n"));
                    expr(left, s, &format!("{ind}  "));
                    expr(right, s, &format!("{ind}  "));
                }
            }
        }
        fn stmts(v: &[HirStmt], s: &mut String, ind: &str) {
            for st in v {
                match &st.kind {
                    HirStmtKind::Bind { local, expr: e } => {
                        s.push_str(&format!("{ind}bind %{local}\n"));
                        expr(e, s, &format!("{ind}  "));
                    }
                    HirStmtKind::Assign { local, expr: e } => {
                        s.push_str(&format!("{ind}assign %{local}\n"));
                        expr(e, s, &format!("{ind}  "));
                    }
                    HirStmtKind::Return(Some(e)) => {
                        s.push_str(&format!("{ind}return\n"));
                        expr(e, s, &format!("{ind}  "));
                    }
                    HirStmtKind::Return(None) => s.push_str(&format!("{ind}return unit\n")),
                    HirStmtKind::If { cond, yes, no } => {
                        s.push_str(&format!("{ind}if\n"));
                        expr(cond, s, &format!("{ind}  "));
                        stmts(yes, s, &format!("{ind}  "));
                        s.push_str(&format!("{ind}else\n"));
                        stmts(no, s, &format!("{ind}  "));
                    }
                    HirStmtKind::While { cond, body } => {
                        s.push_str(&format!("{ind}while\n"));
                        expr(cond, s, &format!("{ind}  "));
                        stmts(body, s, &format!("{ind}  "));
                    }
                    HirStmtKind::Expr(e) => {
                        s.push_str(&format!("{ind}expr\n"));
                        expr(e, s, &format!("{ind}  "));
                    }
                }
            }
        }
        stmts(&f.body, &mut s, "  ");
    }
    s
}
