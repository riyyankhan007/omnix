//! COMP-03/04, LANG-03/12/13, EFF-01 + G4: resolution + type checking.
use crate::builtins;
use crate::diagnostics::{Diagnostic, Result, Span};
use crate::syntax::{
    ContractObligation, EnumDecl, Expr, ExprKind, Pattern, Program, Stmt, StmtKind, StructDecl, Ty,
    Value,
};
use std::collections::{BTreeSet, HashMap};

#[derive(Clone, Debug)]
pub struct LocalDecl {
    pub name: String,
    pub ty: Ty,
    pub mutable: bool,
    pub param: bool,
}
#[derive(Clone, Debug)]
pub struct HirArm {
    pub pattern: Pattern,
    pub binding: Option<usize>,
    pub span: Span,
    pub body: Vec<HirStmt>,
}
#[derive(Clone, Debug)]
pub struct HirArmExpr {
    pub pattern: Pattern,
    pub binding: Option<usize>,
    pub span: Span,
    pub expr: HirExpr,
}
#[derive(Clone, Debug)]
pub enum HirExprKind {
    Literal(Value),
    Local(usize),
    Call {
        name: String,
        args: Vec<HirExpr>,
    },
    Builtin {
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
    List(Vec<HirExpr>),
    Match {
        scrut: Box<HirExpr>,
        arms: Vec<HirArmExpr>,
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
    For {
        local: usize,
        iter: HirExpr,
        body: Vec<HirStmt>,
    },
    Match {
        scrut: HirExpr,
        arms: Vec<HirArm>,
    },
    Break,
    Continue,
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
    pub param_modes: Vec<crate::syntax::Mode>,
    pub result: Ty,
    pub locals: Vec<LocalDecl>,
    pub body: Vec<HirStmt>,
    pub effects: BTreeSet<&'static str>,
    pub contracts: Vec<ContractObligation>,
}
#[derive(Clone, Debug)]
pub struct HirProgram {
    pub functions: Vec<HirFunction>,
    pub structs: Vec<StructDecl>,
    pub enums: Vec<EnumDecl>,
}
impl HirProgram {
    pub fn get(&self, name: &str) -> Option<&HirFunction> {
        self.functions.iter().find(|f| f.name == name)
    }
}
fn err(code: &'static str, msg: impl Into<String>, span: Span) -> Diagnostic {
    Diagnostic::new(code, msg, span)
}

struct Checker {
    sigs: HashMap<String, (Vec<Ty>, Ty)>,
    structs: Vec<StructDecl>,
    enums: Vec<EnumDecl>,
    locals: Vec<LocalDecl>,
    scopes: Vec<HashMap<String, usize>>,
    result: Ty,
    effects: BTreeSet<&'static str>,
    loop_depth: usize,
}
impl Checker {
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
    fn add_local(&mut self, name: &str, ty: Ty, mutable: bool) -> usize {
        let id = self.locals.len();
        self.locals.push(LocalDecl {
            name: name.into(),
            ty,
            mutable,
            param: false,
        });
        self.scopes.last_mut().unwrap().insert(name.into(), id);
        id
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
    fn pattern_binding(
        &mut self,
        pat: &Pattern,
        scrut_ty: Ty,
        span: Span,
    ) -> Result<Option<usize>> {
        // Returns binding local if pattern binds; validates pattern vs type.
        let bind_ty: Option<(String, Ty)> = match pat {
            Pattern::Wildcard => None,
            Pattern::Binding(n) => Some((n.clone(), scrut_ty)),
            Pattern::Bool(_) => {
                self.expect(scrut_ty, Ty::Bool, span)?;
                None
            }
            Pattern::Int(_) => {
                self.expect(scrut_ty, Ty::Int, span)?;
                None
            }
            Pattern::Str(_) => {
                self.expect(scrut_ty, Ty::String, span)?;
                None
            }
            Pattern::SomePat(b) => {
                let e = scrut_ty
                    .option_elem()
                    .ok_or_else(|| err("OMX-COMP-001", "Some pattern on non-Option", span))?;
                b.clone().map(|n| (n, e))
            }
            Pattern::NonePat => {
                if scrut_ty.option_elem().is_none() {
                    return Err(err("OMX-COMP-001", "None pattern on non-Option", span));
                }
                None
            }
            Pattern::OkPat(b) => {
                let e = scrut_ty
                    .result_elem()
                    .ok_or_else(|| err("OMX-COMP-001", "Ok pattern on non-Result", span))?;
                b.clone().map(|n| (n, e))
            }
            Pattern::ErrPat(b) => {
                if scrut_ty.result_elem().is_none() {
                    return Err(err("OMX-COMP-001", "Err pattern on non-Result", span));
                }
                b.clone().map(|n| (n, Ty::String))
            }
            Pattern::Variant(v, b) => {
                let Ty::Enum(id) = scrut_ty else {
                    return Err(err("OMX-COMP-001", "variant pattern on non-enum", span));
                };
                let decl = self
                    .enums
                    .get(id as usize)
                    .ok_or_else(|| err("OMX-COMP-001", "unknown enum", span))?
                    .clone();
                let (_, payload, _) = decl
                    .variants
                    .iter()
                    .find(|(n, _, _)| n == v)
                    .ok_or_else(|| err("OMX-COMP-001", format!("unknown variant {v}"), span))?;
                match (payload, b) {
                    (Some(t), Some(n)) => Some((n.clone(), *t)),
                    (Some(_), None) => None,
                    (None, Some(_)) => {
                        return Err(err("OMX-COMP-001", "unit variant cannot bind", span))
                    }
                    (None, None) => None,
                }
            }
        };
        Ok(bind_ty.map(|(n, t)| self.add_local(&n, t, false)))
    }
    fn check_exhaustive(&self, patterns: &[&Pattern], scrut_ty: Ty, span: Span) -> Result<()> {
        if patterns
            .iter()
            .any(|p| matches!(p, Pattern::Wildcard | Pattern::Binding(_)))
        {
            return Ok(());
        }
        let covered = match scrut_ty {
            Ty::Bool => {
                patterns.iter().any(|p| matches!(p, Pattern::Bool(true)))
                    && patterns.iter().any(|p| matches!(p, Pattern::Bool(false)))
            }
            t if t.option_elem().is_some() => {
                patterns.iter().any(|p| matches!(p, Pattern::SomePat(_)))
                    && patterns.iter().any(|p| matches!(p, Pattern::NonePat))
            }
            t if t.result_elem().is_some() => {
                patterns.iter().any(|p| matches!(p, Pattern::OkPat(_)))
                    && patterns.iter().any(|p| matches!(p, Pattern::ErrPat(_)))
            }
            Ty::Enum(id) => {
                let decl = &self.enums[id as usize];
                decl.variants.iter().all(|(v, _, _)| {
                    patterns
                        .iter()
                        .any(|p| matches!(p,Pattern::Variant(n,_) if n==v))
                })
            }
            _ => false,
        };
        if covered {
            Ok(())
        } else {
            Err(err(
                "OMX-COMP-001",
                "non-exhaustive match: add missing arms or _",
                span,
            ))
        }
    }
    #[allow(unused_variables, unreachable_code)] // extracted-arm bindings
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
                let e = self.expr_expected(expr, *declared)?;
                if let Some(d) = declared {
                    self.expect(e.ty, *d, s.span)?;
                }
                if e.ty == Ty::Unit {
                    return Err(err("OMX-COMP-001", "cannot bind Unit", s.span));
                }
                let id = self.add_local(name, e.ty, *mutable);
                (HirStmtKind::Bind { local: id, expr: e }, false)
            }
            StmtKind::Assign { name, expr } => return self.hir_stmt_0_stmtkind_assign_name_expr(s),
            StmtKind::FieldAssign { name, field, expr } => {
                return self.hir_stmt_1_stmtkind_fieldassign_name_field_expr(s)
            }
            StmtKind::IndexAssign { name, index, expr } => {
                return self.hir_stmt_2_stmtkind_indexassign_name_index_expr(s)
            }
            StmtKind::Return(_) => return self.hir_stmt_3_stmtkind_return_expr(s),
            StmtKind::If { cond, yes, no } => return self.hir_stmt_4_stmtkind_if_cond_yes_no(s),
            StmtKind::While { cond, body } => return self.hir_stmt_5_stmtkind_while_cond_body(s),
            StmtKind::For { name, iter, body } => {
                return self.hir_stmt_6_stmtkind_for_name_iter_body(s)
            }
            StmtKind::Match { scrut, arms } => return self.hir_stmt_7_stmtkind_match_scrut_arms(s),
            StmtKind::Break => return self.hir_stmt_8_stmtkind_break(s),
            StmtKind::Continue => return self.hir_stmt_9_stmtkind_continue(s),
            StmtKind::Expr(expr) => (HirStmtKind::Expr(self.expr(expr)?), false),
        };
        Ok((HirStmt { span: s.span, kind }, returned))
    }
    #[inline(never)]
    #[allow(unused_variables, unreachable_code)]
    fn hir_stmt_0_stmtkind_assign_name_expr(&mut self, s: &Stmt) -> Result<(HirStmt, bool)> {
        let StmtKind::Assign { name, expr } = &s.kind else {
            unreachable!()
        };
        let (kind, diverges) = {
            let id = self.lookup(name, s.span)?;
            if !self.locals[id].mutable {
                return Err(err(
                    "OMX-COMP-001",
                    "cannot assign to immutable binding",
                    s.span,
                ));
            }
            let want = self.locals[id].ty;
            let e = self.expr_expected(expr, Some(want))?;
            self.expect(e.ty, want, s.span)?;
            (HirStmtKind::Assign { local: id, expr: e }, false)
        };
        Ok((HirStmt { span: s.span, kind }, diverges))
    }
    #[inline(never)]
    #[allow(unused_variables, unreachable_code)]
    fn hir_stmt_1_stmtkind_fieldassign_name_field_expr(
        &mut self,
        s: &Stmt,
    ) -> Result<(HirStmt, bool)> {
        let StmtKind::FieldAssign { name, field, expr } = &s.kind else {
            unreachable!()
        };
        let (kind, diverges) = {
            let id = self.lookup(name, s.span)?;
            if !self.locals[id].mutable {
                return Err(err(
                    "OMX-COMP-001",
                    "field assignment requires var binding",
                    s.span,
                ));
            }
            let Ty::Record(rid) = self.locals[id].ty else {
                return Err(err(
                    "OMX-COMP-001",
                    "field assignment on non-record",
                    s.span,
                ));
            };
            let decl = self.structs[rid as usize].clone();
            let (idx, fty) = decl
                .fields
                .iter()
                .enumerate()
                .find(|(_, f)| &f.0 == field)
                .map(|(i, f)| (i, f.1))
                .ok_or_else(|| err("OMX-COMP-001", format!("unknown field {field}"), s.span))?;
            let e = self.expr_expected(expr, Some(fty))?;
            self.expect(e.ty, fty, s.span)?;
            self.effects.insert("mutation");
            let call = HirExpr {
                ty: Ty::Unit,
                span: s.span,
                kind: HirExprKind::Builtin {
                    name: format!("field_set_{rid}_{idx}"),
                    args: vec![
                        HirExpr {
                            ty: Ty::Record(rid),
                            span: s.span,
                            kind: HirExprKind::Local(id),
                        },
                        e,
                    ],
                },
            };
            (HirStmtKind::Expr(call), false)
        };
        Ok((HirStmt { span: s.span, kind }, diverges))
    }
    #[inline(never)]
    #[allow(unused_variables, unreachable_code)]
    fn hir_stmt_2_stmtkind_indexassign_name_index_expr(
        &mut self,
        s: &Stmt,
    ) -> Result<(HirStmt, bool)> {
        let StmtKind::IndexAssign { name, index, expr } = &s.kind else {
            unreachable!()
        };
        let (kind, diverges) = {
            let id = self.lookup(name, s.span)?;
            let lty = self.locals[id].ty;
            // B2-4: fixed arrays are immutable through indexing; the
            // length contract would otherwise need a mutable alias.
            if matches!(lty, Ty::ArrayInt(_) | Ty::ArrayString(_)) {
                return Err(err(
                    "OMX-COMP-001",
                    "index assignment on fixed Array is not supported",
                    s.span,
                ));
            }
            let elem = lty
                .elem()
                .ok_or_else(|| err("OMX-COMP-001", "index assignment on non-list", s.span))?;
            let idx = self.expr(index)?;
            self.expect(idx.ty, Ty::Int, s.span)?;
            let e = self.expr_expected(expr, Some(elem))?;
            self.expect(e.ty, elem, s.span)?;
            let bname = match elem {
                Ty::Int => "index_set_int",
                Ty::String => "index_set_string",
                _ => {
                    return Err(err(
                        "OMX-COMP-001",
                        "index assignment supports Int/String lists in G4",
                        s.span,
                    ))
                }
            };
            self.effects.insert("mutation");
            let call = HirExpr {
                ty: Ty::Unit,
                span: s.span,
                kind: HirExprKind::Builtin {
                    name: bname.into(),
                    args: vec![
                        HirExpr {
                            ty: lty,
                            span: s.span,
                            kind: HirExprKind::Local(id),
                        },
                        idx,
                        e,
                    ],
                },
            };
            (HirStmtKind::Expr(call), false)
        };
        Ok((HirStmt { span: s.span, kind }, diverges))
    }
    #[inline(never)]
    #[allow(unused_variables, unreachable_code)]
    fn hir_stmt_3_stmtkind_return_expr(&mut self, s: &Stmt) -> Result<(HirStmt, bool)> {
        let StmtKind::Return(expr) = &s.kind else {
            unreachable!()
        };
        let (kind, diverges) = {
            let e = match expr {
                Some(x) => Some(self.expr_expected(x, Some(self.result))?),
                None => None,
            };
            self.expect(
                e.as_ref().map(|x| x.ty).unwrap_or(Ty::Unit),
                self.result,
                s.span,
            )?;
            (HirStmtKind::Return(e), true)
        };
        Ok((HirStmt { span: s.span, kind }, diverges))
    }
    #[inline(never)]
    #[allow(unused_variables, unreachable_code)]
    fn hir_stmt_4_stmtkind_if_cond_yes_no(&mut self, s: &Stmt) -> Result<(HirStmt, bool)> {
        let StmtKind::If { cond, yes, no } = &s.kind else {
            unreachable!()
        };
        let (kind, diverges) = {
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
        };
        Ok((HirStmt { span: s.span, kind }, diverges))
    }
    #[inline(never)]
    #[allow(unused_variables, unreachable_code)]
    fn hir_stmt_5_stmtkind_while_cond_body(&mut self, s: &Stmt) -> Result<(HirStmt, bool)> {
        let StmtKind::While { cond, body } = &s.kind else {
            unreachable!()
        };
        let (kind, diverges) = {
            let c = self.expr(cond)?;
            self.expect(c.ty, Ty::Bool, s.span)?;
            self.loop_depth += 1;
            let r = self.block(body, true);
            self.loop_depth -= 1;
            let (b, _) = r?;
            (HirStmtKind::While { cond: c, body: b }, false)
        };
        Ok((HirStmt { span: s.span, kind }, diverges))
    }
    #[inline(never)]
    #[allow(unused_variables, unreachable_code)]
    fn hir_stmt_6_stmtkind_for_name_iter_body(&mut self, s: &Stmt) -> Result<(HirStmt, bool)> {
        let StmtKind::For { name, iter, body } = &s.kind else {
            unreachable!()
        };
        let (kind, diverges) = {
            let it = self.expr(iter)?;
            let elem = it
                .ty
                .elem()
                .ok_or_else(|| err("OMX-COMP-001", "for requires a list/array", s.span))?;
            // MIR lowering snapshots the iterable at entry (allocation),
            // including when it is an Array parameter with no other
            // allocating expression in the function.
            self.effects.insert("allocation");
            self.scopes.push(HashMap::new());
            let local = self.add_local(name, elem, false);
            self.loop_depth += 1;
            // Body shares the loop scope (binding visible), nested decls ok.
            let mut out = Vec::new();
            let mut res = Ok(());
            for st in body {
                match self.stmt(st) {
                    Ok((h, _)) => out.push(h),
                    Err(e) => {
                        res = Err(e);
                        break;
                    }
                }
            }
            self.loop_depth -= 1;
            self.scopes.pop();
            res?;
            (
                HirStmtKind::For {
                    local,
                    iter: it,
                    body: out,
                },
                false,
            )
        };
        Ok((HirStmt { span: s.span, kind }, diverges))
    }
    #[inline(never)]
    #[allow(unused_variables, unreachable_code)]
    fn hir_stmt_7_stmtkind_match_scrut_arms(&mut self, s: &Stmt) -> Result<(HirStmt, bool)> {
        let StmtKind::Match { scrut, arms } = &s.kind else {
            unreachable!()
        };
        let (kind, diverges) = {
            let sc = self.expr(scrut)?;
            self.check_exhaustive(
                &arms.iter().map(|a| &a.pattern).collect::<Vec<_>>(),
                sc.ty,
                s.span,
            )?;
            let mut harms = Vec::new();
            let mut all_return = !arms.is_empty();
            for a in arms {
                self.scopes.push(HashMap::new());
                let binding = self.pattern_binding(&a.pattern, sc.ty, a.span);
                let r = match binding {
                    Ok(b) => {
                        let mut out = Vec::new();
                        let mut ret = false;
                        let mut res = Ok(());
                        for st in &a.body {
                            if ret {
                                res = Err(err("OMX-COMP-001", "unreachable statement", st.span));
                                break;
                            }
                            match self.stmt(st) {
                                Ok((h, r)) => {
                                    out.push(h);
                                    ret = r;
                                }
                                Err(e) => {
                                    res = Err(e);
                                    break;
                                }
                            }
                        }
                        res.map(|_| (b, out, ret))
                    }
                    Err(e) => Err(e),
                };
                self.scopes.pop();
                let (binding, body, ret) = r?;
                all_return = all_return && ret;
                harms.push(HirArm {
                    pattern: a.pattern.clone(),
                    binding,
                    span: a.span,
                    body,
                });
            }
            (
                HirStmtKind::Match {
                    scrut: sc,
                    arms: harms,
                },
                all_return,
            )
        };
        Ok((HirStmt { span: s.span, kind }, diverges))
    }
    #[inline(never)]
    #[allow(unused_variables, unreachable_code)]
    fn hir_stmt_8_stmtkind_break(&mut self, s: &Stmt) -> Result<(HirStmt, bool)> {
        let StmtKind::Break = &s.kind else {
            unreachable!()
        };
        let (kind, diverges) = {
            if self.loop_depth == 0 {
                return Err(err("OMX-COMP-001", "break outside loop", s.span));
            }
            (HirStmtKind::Break, false)
        };
        Ok((HirStmt { span: s.span, kind }, diverges))
    }
    #[inline(never)]
    #[allow(unused_variables, unreachable_code)]
    fn hir_stmt_9_stmtkind_continue(&mut self, s: &Stmt) -> Result<(HirStmt, bool)> {
        let StmtKind::Continue = &s.kind else {
            unreachable!()
        };
        let (kind, diverges) = {
            if self.loop_depth == 0 {
                return Err(err("OMX-COMP-001", "continue outside loop", s.span));
            }
            (HirStmtKind::Continue, false)
        };
        Ok((HirStmt { span: s.span, kind }, diverges))
    }
    /// Does MIR `default_value(ty)` push elements (Array default, or a
    /// record/enum default containing one)? Bounded; cyclic decls are
    /// rejected by the verifier and cannot recurse forever here.
    fn default_pushes(&self, ty: Ty, depth: usize) -> bool {
        if depth > 64 {
            return true;
        }
        match ty {
            Ty::ArrayInt(_) | Ty::ArrayString(_) => true,
            Ty::Record(id) => self
                .structs
                .get(id as usize)
                .map(|d| d.fields.iter().any(|f| self.default_pushes(f.1, depth + 1)))
                .unwrap_or(false),
            Ty::Enum(id) => self
                .enums
                .get(id as usize)
                .and_then(|d| d.variants.first())
                .and_then(|v| v.1)
                .map(|t| self.default_pushes(t, depth + 1))
                .unwrap_or(false),
            _ => false,
        }
    }
    fn builtin(&mut self, name: &str, args: Vec<HirExpr>, span: Span) -> Result<HirExpr> {
        let spec = builtins::lookup(name)
            .ok_or_else(|| err("OMX-COMP-001", format!("unknown builtin {name}"), span))?;
        if args.len() != spec.params.len()
            || args
                .iter()
                .zip(spec.params)
                .any(|(a, t)| !builtins::arg_compatible(name, a.ty, *t))
        {
            return Err(err(
                "OMX-COMP-001",
                format!("invalid arguments for {name}: expected {:?}", spec.params),
                span,
            ));
        }
        if let Some(e) = spec.effect {
            self.effects.insert(e);
        }
        Ok(HirExpr {
            ty: spec.result,
            span,
            kind: HirExprKind::Builtin {
                name: name.into(),
                args,
            },
        })
    }
    fn expr(&mut self, e: &Expr) -> Result<HirExpr> {
        self.expr_expected(e, None)
    }
    #[allow(unused_variables, unreachable_code)] // extracted-arm bindings
    fn expr_expected(&mut self, e: &Expr, expected: Option<Ty>) -> Result<HirExpr> {
        let (ty, kind) = match &e.kind {
            ExprKind::Literal(v) => return self.hir_expr_exprkind_literal_v(e, expected),
            ExprKind::Name(name) => return self.hir_expr_exprkind_name_name(e, expected),
            ExprKind::List(items) => return self.hir_expr_exprkind_list_items(e, expected),
            ExprKind::Index { base, index } => {
                return self.hir_expr_exprkind_index_base_index(e, expected)
            }
            ExprKind::Field { base, field } => {
                return self.hir_expr_exprkind_field_base_field(e, expected)
            }
            ExprKind::RecordLit { name, fields } => {
                return self.hir_expr_exprkind_recordlit_name_fields(e, expected)
            }
            ExprKind::EnumCtor {
                enum_name,
                variant,
                arg,
            } => {
                let eid = self
                    .enums
                    .iter()
                    .position(|d| &d.name == enum_name)
                    .ok_or_else(|| {
                        err("OMX-COMP-001", format!("unknown enum {enum_name}"), e.span)
                    })? as u16;
                let decl = self.enums[eid as usize].clone();
                let (tag, payload) = decl
                    .variants
                    .iter()
                    .enumerate()
                    .find(|(_, v)| &v.0 == variant)
                    .map(|(i, v)| (i, v.1))
                    .ok_or_else(|| {
                        err("OMX-COMP-001", format!("unknown variant {variant}"), e.span)
                    })?;
                let args = match (payload, arg) {
                    (Some(t), Some(a)) => {
                        let h = self.expr_expected(a, Some(t))?;
                        self.expect(h.ty, t, e.span)?;
                        vec![h]
                    }
                    (None, None) => vec![HirExpr {
                        ty: Ty::Int,
                        span: e.span,
                        kind: HirExprKind::Literal(Value::Int(0)),
                    }],
                    _ => return Err(err("OMX-COMP-001", "variant payload mismatch", e.span)),
                };
                self.effects.insert("allocation");
                return Ok(HirExpr {
                    ty: Ty::Enum(eid),
                    span: e.span,
                    kind: HirExprKind::Builtin {
                        name: format!("enum_make_{eid}_{tag}"),
                        args,
                    },
                });
            }
            ExprKind::MatchExpr { scrut, arms } => {
                return self.hir_expr_exprkind_matchexpr_scrut_arms(e, expected)
            }
            ExprKind::Call { name, args } => {
                return self.hir_expr_exprkind_call_name_args(e, expected)
            }
            ExprKind::Unary { op, expr } => {
                return self.hir_expr_exprkind_unary_op_expr(e, expected)
            }
            ExprKind::Binary { op, left, right } => {
                return self.hir_expr_exprkind_binary_op_left_right(e, expected)
            }
        };
        Ok(HirExpr {
            ty,
            span: e.span,
            kind,
        })
    }
    #[inline(never)]
    #[allow(unused_variables, unreachable_code)]
    fn hir_expr_exprkind_literal_v(&mut self, e: &Expr, expected: Option<Ty>) -> Result<HirExpr> {
        let ExprKind::Literal(v) = &e.kind else {
            unreachable!()
        };
        let (ty, kind) = {
            // Integer literals adapt to expected UInt/Float (non-negative).
            match (v, expected) {
                (Value::Int(i), Some(Ty::UInt)) if *i >= 0 => {
                    (Ty::UInt, HirExprKind::Literal(Value::UInt(*i as u64)))
                }
                (Value::Int(i), Some(Ty::Float)) => {
                    (Ty::Float, HirExprKind::Literal(Value::Float(*i as f64)))
                }
                _ => (v.ty(), HirExprKind::Literal(v.clone())),
            }
        };
        Ok(HirExpr {
            ty,
            span: e.span,
            kind,
        })
    }
    #[inline(never)]
    #[allow(unused_variables, unreachable_code)]
    fn hir_expr_exprkind_name_name(&mut self, e: &Expr, expected: Option<Ty>) -> Result<HirExpr> {
        let ExprKind::Name(name) = &e.kind else {
            unreachable!()
        };
        let (ty, kind) = {
            if name == "None" {
                let want = expected.ok_or_else(|| {
                    err("OMX-COMP-001", "None needs a declared Option type", e.span)
                })?;
                let elem = want.option_elem().ok_or_else(|| {
                    err("OMX-COMP-001", "None used where Option expected", e.span)
                })?;
                let suffix = match elem {
                    Ty::Int => "int",
                    Ty::String => "string",
                    Ty::Float => "float",
                    Ty::Bool => "bool",
                    _ => unreachable!(),
                };
                return self.builtin(&format!("option_none_{suffix}"), vec![], e.span);
            }
            let id = self.lookup(name, e.span)?;
            (self.locals[id].ty, HirExprKind::Local(id))
        };
        Ok(HirExpr {
            ty,
            span: e.span,
            kind,
        })
    }
    #[inline(never)]
    #[allow(unused_variables, unreachable_code)]
    fn hir_expr_exprkind_list_items(&mut self, e: &Expr, expected: Option<Ty>) -> Result<HirExpr> {
        let ExprKind::List(items) = &e.kind else {
            unreachable!()
        };
        let (ty, kind) = {
            let elem_expected = expected.and_then(|t| t.elem());
            if items.is_empty() && elem_expected.is_none() {
                return Err(err(
                    "OMX-COMP-001",
                    "empty list needs a declared type, e.g. let xs: List<Int> = [];",
                    e.span,
                ));
            }
            let mut h = Vec::new();
            for it in items {
                h.push(self.expr_expected(it, elem_expected)?);
            }
            let elem = elem_expected.or_else(|| h.first().map(|x| x.ty)).unwrap();
            for x in &h {
                self.expect(x.ty, elem, e.span)?;
            }
            let ty = match expected {
                Some(t @ Ty::ArrayInt(n)) => {
                    if h.len() != n as usize {
                        return Err(err(
                            "OMX-COMP-001",
                            format!("array literal has {} elements, type requires {n}", h.len()),
                            e.span,
                        ));
                    }
                    t
                }
                Some(t @ Ty::ArrayString(n)) => {
                    if h.len() != n as usize {
                        return Err(err(
                            "OMX-COMP-001",
                            format!("array literal has {} elements, type requires {n}", h.len()),
                            e.span,
                        ));
                    }
                    t
                }
                _ => match elem {
                    Ty::Int => Ty::ListInt,
                    Ty::String => Ty::ListString,
                    Ty::Float => Ty::ListFloat,
                    Ty::Bool => Ty::ListBool,
                    _ => {
                        return Err(err(
                            "OMX-COMP-001",
                            "list element type not supported in G4",
                            e.span,
                        ))
                    }
                },
            };
            self.effects.insert("allocation");
            self.effects.insert("mutation"); // lowering pushes elements
            (ty, HirExprKind::List(h))
        };
        Ok(HirExpr {
            ty,
            span: e.span,
            kind,
        })
    }
    #[inline(never)]
    #[allow(unused_variables, unreachable_code)]
    fn hir_expr_exprkind_index_base_index(
        &mut self,
        e: &Expr,
        expected: Option<Ty>,
    ) -> Result<HirExpr> {
        let ExprKind::Index { base, index } = &e.kind else {
            unreachable!()
        };
        let (ty, kind) = {
            let b = self.expr(base)?;
            let i = self.expr(index)?;
            self.expect(i.ty, Ty::Int, e.span)?;
            if b.ty == Ty::String {
                let call = self.builtin("str_get", vec![b, i], e.span)?;
                return Ok(call);
            }
            let elem = b.ty.elem().ok_or_else(|| {
                err(
                    "OMX-COMP-001",
                    "indexing requires list/array/String",
                    e.span,
                )
            })?;
            let name = match elem {
                Ty::Int => "index_int",
                Ty::String => "index_string",
                Ty::Float => "index_float",
                Ty::Bool => "index_bool",
                _ => unreachable!(),
            };
            // B2-3: no retyping of the index base; arg_compatible
            // admits Array<T,N> for the read-only index_* builtin,
            // which traps on bounds.
            return self.builtin(name, vec![b, i], e.span);
        };
        Ok(HirExpr {
            ty,
            span: e.span,
            kind,
        })
    }
    #[inline(never)]
    #[allow(unused_variables, unreachable_code)]
    fn hir_expr_exprkind_field_base_field(
        &mut self,
        e: &Expr,
        expected: Option<Ty>,
    ) -> Result<HirExpr> {
        let ExprKind::Field { base, field } = &e.kind else {
            unreachable!()
        };
        let (ty, kind) = {
            let b = self.expr(base)?;
            let Ty::Record(rid) = b.ty else {
                return Err(err("OMX-COMP-001", "field access on non-record", e.span));
            };
            let decl = self.structs[rid as usize].clone();
            let (idx, fty) = decl
                .fields
                .iter()
                .enumerate()
                .find(|(_, f)| &f.0 == field)
                .map(|(i, f)| (i, f.1))
                .ok_or_else(|| err("OMX-COMP-001", format!("unknown field {field}"), e.span))?;
            return Ok(HirExpr {
                ty: fty,
                span: e.span,
                kind: HirExprKind::Builtin {
                    name: format!("field_get_{rid}_{idx}"),
                    args: vec![b],
                },
            });
        };
        Ok(HirExpr {
            ty,
            span: e.span,
            kind,
        })
    }
    #[inline(never)]
    #[allow(unused_variables, unreachable_code)]
    fn hir_expr_exprkind_recordlit_name_fields(
        &mut self,
        e: &Expr,
        expected: Option<Ty>,
    ) -> Result<HirExpr> {
        let ExprKind::RecordLit { name, fields } = &e.kind else {
            unreachable!()
        };
        let (ty, kind) = {
            let rid = self
                .structs
                .iter()
                .position(|d| &d.name == name)
                .ok_or_else(|| err("OMX-COMP-001", format!("unknown record {name}"), e.span))?
                as u16;
            let decl = self.structs[rid as usize].clone();
            if fields.len() != decl.fields.len() {
                return Err(err(
                    "OMX-COMP-001",
                    "record literal must provide every field exactly once",
                    e.span,
                ));
            }
            let mut args = Vec::new();
            for (fname, fty, _) in &decl.fields {
                let (_, fe) = fields
                    .iter()
                    .find(|(n, _)| n == fname)
                    .ok_or_else(|| err("OMX-COMP-001", format!("missing field {fname}"), e.span))?;
                let h = self.expr_expected(fe, Some(*fty))?;
                self.expect(h.ty, *fty, e.span)?;
                args.push(h);
            }
            self.effects.insert("allocation");
            return Ok(HirExpr {
                ty: Ty::Record(rid),
                span: e.span,
                kind: HirExprKind::Builtin {
                    name: format!("record_make_{rid}"),
                    args,
                },
            });
        };
        Ok(HirExpr {
            ty,
            span: e.span,
            kind,
        })
    }
    #[inline(never)]
    #[allow(unused_variables, unreachable_code)]
    fn hir_expr_exprkind_matchexpr_scrut_arms(
        &mut self,
        e: &Expr,
        expected: Option<Ty>,
    ) -> Result<HirExpr> {
        let ExprKind::MatchExpr { scrut, arms } = &e.kind else {
            unreachable!()
        };
        let (ty, kind) = {
            let sc = self.expr(scrut)?;
            self.check_exhaustive(
                &arms.iter().map(|a| &a.pattern).collect::<Vec<_>>(),
                sc.ty,
                e.span,
            )?;
            let mut harms = Vec::new();
            let mut result_ty = expected;
            for a in arms {
                self.scopes.push(HashMap::new());
                let r = self
                    .pattern_binding(&a.pattern, sc.ty, a.span)
                    .and_then(|b| {
                        let h = self.expr_expected(&a.expr, result_ty)?;
                        Ok((b, h))
                    });
                self.scopes.pop();
                let (binding, h) = r?;
                match result_ty {
                    None => result_ty = Some(h.ty),
                    Some(t) => self.expect(h.ty, t, a.span)?,
                }
                harms.push(HirArmExpr {
                    pattern: a.pattern.clone(),
                    binding,
                    span: a.span,
                    expr: h,
                });
            }
            let ty = result_ty.ok_or_else(|| err("OMX-COMP-001", "match with no arms", e.span))?;
            // MIR lowering initializes the match result with a default
            // value before branching; heap defaults allocate (Array
            // defaults build + convert), String/Unit/scalar do not.
            if ty.is_heap() && ty != Ty::String {
                self.effects.insert("allocation");
                if self.default_pushes(ty, 0) {
                    self.effects.insert("mutation"); // default pushes
                }
            }
            (
                ty,
                HirExprKind::Match {
                    scrut: Box::new(sc),
                    arms: harms,
                },
            )
        };
        Ok(HirExpr {
            ty,
            span: e.span,
            kind,
        })
    }
    #[inline(never)]
    #[allow(unused_variables, unreachable_code)]
    fn hir_ctor_call(
        &mut self,
        e: &Expr,
        expected: Option<Ty>,
        name: &str,
        args: &[Expr],
    ) -> Result<Option<HirExpr>> {
        if name == "Some" || name == "Ok" {
            if args.len() != 1 {
                return Err(err(
                    "OMX-COMP-001",
                    format!("{name} expects one argument"),
                    e.span,
                ));
            }
            let elem_expected = expected.and_then(|t| {
                if name == "Some" {
                    t.option_elem()
                } else {
                    t.result_elem()
                }
            });
            let a = self.expr_expected(&args[0], elem_expected)?;
            let suffix = match a.ty {
                Ty::Int => "int",
                Ty::String => "string",
                Ty::Float => "float",
                Ty::Bool => "bool",
                _ => {
                    return Err(err(
                        "OMX-COMP-001",
                        format!("{name} payload type not supported in G4"),
                        e.span,
                    ));
                }
            };
            if name == "Ok" && a.ty == Ty::Bool {
                return Err(err(
                    "OMX-COMP-001",
                    "Result<Bool,String> not supported in G4",
                    e.span,
                ));
            }
            let bname = format!(
                "{}_{suffix}",
                if name == "Some" {
                    "option_some"
                } else {
                    "result_ok"
                }
            );
            return self.builtin(&bname, vec![a], e.span).map(Some);
        }
        if name == "None" || name == "Err" {
            let want = expected.ok_or_else(|| {
                err(
                    "OMX-COMP-001",
                    format!("{name} needs a declared Option/Result type"),
                    e.span,
                )
            })?;
            if name == "None" {
                if !args.is_empty() {
                    return Err(err(
                        "OMX-COMP-001",
                        "None takes no arguments; write None, not None()",
                        e.span,
                    ));
                }
                let elem = want.option_elem().ok_or_else(|| {
                    err("OMX-COMP-001", "None used where Option expected", e.span)
                })?;
                let suffix = match elem {
                    Ty::Int => "int",
                    Ty::String => "string",
                    Ty::Float => "float",
                    Ty::Bool => "bool",
                    _ => unreachable!(),
                };
                return self
                    .builtin(&format!("option_none_{suffix}"), vec![], e.span)
                    .map(Some);
            }
            if args.len() != 1 {
                return Err(err(
                    "OMX-COMP-001",
                    "Err expects one String argument",
                    e.span,
                ));
            }
            let elem = want
                .result_elem()
                .ok_or_else(|| err("OMX-COMP-001", "Err used where Result expected", e.span))?;
            let a = self.expr(&args[0])?;
            self.expect(a.ty, Ty::String, e.span)?;
            let suffix = match elem {
                Ty::Int => "int",
                Ty::String => "string",
                Ty::Float => "float",
                _ => unreachable!(),
            };
            return self
                .builtin(&format!("result_err_{suffix}"), vec![a], e.span)
                .map(Some);
        }
        Ok(None)
    }
    #[inline(never)]
    #[allow(unused_variables, unreachable_code)]
    fn hir_expr_exprkind_call_name_args(
        &mut self,
        e: &Expr,
        expected: Option<Ty>,
    ) -> Result<HirExpr> {
        let ExprKind::Call { name, args } = &e.kind else {
            unreachable!()
        };
        let (ty, kind) = {
            // Constructors with expected-type inference.
            if let Some(r) = self.hir_ctor_call(e, expected, name, args)? {
                return Ok(r);
            }
            // B2-3: propagate parameter types into user-call arguments
            // so an array literal (or None) can be passed directly:
            // f([1,2]) for fn f(a: Array<Int,2>). Alias names keep
            // their existing resolution precedence.
            const ALIASES: &[&str] = &[
                "len",
                "push",
                "pop",
                "get",
                "set",
                "remove",
                "sort",
                "contains",
                "map_put",
                "map_get",
                "map_contains",
                "map_keys",
                "map_remove",
                "map_len",
                "string_len",
                "string_bytes",
                "string_slice",
                "string_contains",
                "string_split",
                "string_join",
                "string_upper",
                "string_lower",
                "string_trim",
                "string_get",
                "string_cmp",
            ];
            if name != "print"
                && builtins::lookup(name).is_none()
                && !ALIASES.contains(&name.as_str())
            {
                if let Some((params, result)) = self.sigs.get(name).cloned() {
                    if params.len() == args.len() {
                        let mut hargs = Vec::new();
                        for (a, t) in args.iter().zip(&params) {
                            let h = self.expr_expected(a, Some(*t))?;
                            self.expect(h.ty, *t, e.span)?;
                            hargs.push(h);
                        }
                        return Ok(HirExpr {
                            ty: result,
                            span: e.span,
                            kind: HirExprKind::Call {
                                name: name.clone(),
                                args: hargs,
                            },
                        });
                    }
                }
            }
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
                self.effects.insert("output");
                (
                    Ty::Unit,
                    HirExprKind::Print(Box::new(hargs.into_iter().next().unwrap())),
                )
            } else if let Some(spec) = builtins::lookup(name) {
                let _ = spec;
                return self.builtin(name, hargs, e.span);
            } else if let Some(canon) =
                builtins::alias(name, &hargs.iter().map(|a| a.ty).collect::<Vec<_>>())
            {
                return self.builtin(canon, hargs, e.span);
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
        };
        Ok(HirExpr {
            ty,
            span: e.span,
            kind,
        })
    }
    #[inline(never)]
    #[allow(unused_variables, unreachable_code)]
    fn hir_expr_exprkind_unary_op_expr(
        &mut self,
        e: &Expr,
        expected: Option<Ty>,
    ) -> Result<HirExpr> {
        let ExprKind::Unary { op, expr } = &e.kind else {
            unreachable!()
        };
        let (ty, kind) = {
            let h = self.expr(expr)?;
            let ty = match (*op, h.ty) {
                ("!", Ty::Bool) => Ty::Bool,
                ("-", Ty::Int) => Ty::Int,
                ("-", Ty::Float) => Ty::Float,
                _ => {
                    return Err(err(
                        "OMX-COMP-001",
                        format!("unary {op} not supported for {}", h.ty.name()),
                        e.span,
                    ))
                }
            };
            (
                ty,
                HirExprKind::Unary {
                    op,
                    expr: Box::new(h),
                },
            )
        };
        Ok(HirExpr {
            ty,
            span: e.span,
            kind,
        })
    }
    #[inline(never)]
    #[allow(unused_variables, unreachable_code)]
    fn hir_expr_exprkind_binary_op_left_right(
        &mut self,
        e: &Expr,
        expected: Option<Ty>,
    ) -> Result<HirExpr> {
        let ExprKind::Binary { op, left, right } = &e.kind else {
            unreachable!()
        };
        let (ty, kind) = {
            let l = self.expr(left)?;
            let r = self.expr(right)?;
            self.expect(r.ty, l.ty, e.span)?;
            let ty = match *op {
                "&&" | "||" => {
                    self.expect(l.ty, Ty::Bool, e.span)?;
                    Ty::Bool
                }
                "==" | "!=" => {
                    if !matches!(l.ty, Ty::Int | Ty::UInt | Ty::Float | Ty::Bool | Ty::String) {
                        return Err(err(
                            "OMX-COMP-001",
                            "equality supports Int/UInt/Float/Bool/String in G4",
                            e.span,
                        ));
                    }
                    Ty::Bool
                }
                "+" if l.ty == Ty::String => Ty::String,
                "<" | ">" | "<=" | ">=" => {
                    if !matches!(l.ty, Ty::Int | Ty::UInt | Ty::Float | Ty::String) {
                        return Err(err(
                            "OMX-COMP-001",
                            "comparison supports Int/UInt/Float/String",
                            e.span,
                        ));
                    }
                    Ty::Bool
                }
                "+" | "-" | "*" | "/" | "%" => {
                    if !matches!(l.ty, Ty::Int | Ty::UInt | Ty::Float) {
                        return Err(err(
                            "OMX-COMP-001",
                            "arithmetic supports Int/UInt/Float",
                            e.span,
                        ));
                    }
                    if *op == "%" && l.ty == Ty::Float {
                        return Err(err("OMX-COMP-001", "% not supported for Float", e.span));
                    }
                    l.ty
                }
                _ => {
                    return Err(err(
                        "OMX-COMP-001",
                        format!("unknown operator {op}"),
                        e.span,
                    ))
                }
            };
            if *op == "+" && l.ty == Ty::String {
                self.effects.insert("allocation");
            }
            (
                ty,
                HirExprKind::Binary {
                    op,
                    left: Box::new(l),
                    right: Box::new(r),
                },
            )
        };
        Ok(HirExpr {
            ty,
            span: e.span,
            kind,
        })
    }
}

pub fn check(prog: &Program) -> Result<HirProgram> {
    // Declaration validation.
    let mut type_names = HashMap::new();
    for d in &prog.structs {
        if type_names.insert(d.name.clone(), ()).is_some() {
            return Err(err("OMX-RESOLVE-002", "duplicate type declaration", d.span));
        }
        let mut seen = std::collections::HashSet::new();
        for (f, ty, span) in &d.fields {
            if !seen.insert(f) {
                return Err(err("OMX-COMP-001", "duplicate field", *span));
            }
            if *ty == Ty::Unit {
                return Err(err("OMX-COMP-001", "Unit field not supported", *span));
            }
        }
        if d.fields.is_empty() || d.fields.len() > 64 {
            return Err(err(
                "OMX-COMP-001",
                "record must have 1..=64 fields",
                d.span,
            ));
        }
    }
    for d in &prog.enums {
        if type_names.insert(d.name.clone(), ()).is_some() {
            return Err(err("OMX-RESOLVE-002", "duplicate type declaration", d.span));
        }
        let mut seen = std::collections::HashSet::new();
        for (v, payload, span) in &d.variants {
            if !seen.insert(v) {
                return Err(err("OMX-COMP-001", "duplicate variant", *span));
            }
            if *payload == Some(Ty::Unit) {
                return Err(err("OMX-COMP-001", "Unit payload not supported", *span));
            }
        }
        if d.variants.is_empty() || d.variants.len() > 256 {
            return Err(err(
                "OMX-COMP-001",
                "enum must have 1..=256 variants",
                d.span,
            ));
        }
    }
    let mut sigs = HashMap::new();
    for f in &prog.functions {
        if f.name == "print" || builtins::lookup(&f.name).is_some() || sigs.contains_key(&f.name) {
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
    let main = prog
        .functions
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
    for f in &prog.functions {
        let mut c = Checker {
            sigs: sigs.clone(),
            structs: prog.structs.clone(),
            enums: prog.enums.clone(),
            locals: Vec::new(),
            scopes: vec![HashMap::new()],
            result: f.result,
            effects: BTreeSet::new(),
            loop_depth: 0,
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
        out.push(HirFunction {
            name: f.name.clone(),
            span: f.span,
            params,
            param_modes: f.param_modes.clone(),
            result: f.result,
            locals: c.locals,
            body,
            effects: c.effects,
            contracts: f.contracts.clone(),
        });
    }
    // EFF-01 transitive fixpoint.
    loop {
        let snapshot: HashMap<String, BTreeSet<&'static str>> = out
            .iter()
            .map(|f| (f.name.clone(), f.effects.clone()))
            .collect();
        let mut changed = false;
        for f in out.iter_mut() {
            fn expr(e: &HirExpr, acc: &mut Vec<String>) {
                match &e.kind {
                    HirExprKind::Call { name, args } => {
                        acc.push(name.clone());
                        for a in args {
                            expr(a, acc);
                        }
                    }
                    HirExprKind::Builtin { args, .. } => {
                        for a in args {
                            expr(a, acc);
                        }
                    }
                    HirExprKind::Print(a) | HirExprKind::Unary { expr: a, .. } => expr(a, acc),
                    HirExprKind::Binary { left, right, .. } => {
                        expr(left, acc);
                        expr(right, acc);
                    }
                    HirExprKind::List(items) => {
                        for a in items {
                            expr(a, acc);
                        }
                    }
                    HirExprKind::Match { scrut, arms } => {
                        expr(scrut, acc);
                        for a in arms {
                            expr(&a.expr, acc);
                        }
                    }
                    _ => {}
                }
            }
            fn stmts(v: &[HirStmt], acc: &mut Vec<String>) {
                for s in v {
                    match &s.kind {
                        HirStmtKind::Bind { expr: e, .. }
                        | HirStmtKind::Assign { expr: e, .. }
                        | HirStmtKind::Expr(e) => expr(e, acc),
                        HirStmtKind::Return(Some(e)) => expr(e, acc),
                        HirStmtKind::Return(None) => {}
                        HirStmtKind::If { cond, yes, no } => {
                            expr(cond, acc);
                            stmts(yes, acc);
                            stmts(no, acc);
                        }
                        HirStmtKind::While { cond, body } => {
                            expr(cond, acc);
                            stmts(body, acc);
                        }
                        HirStmtKind::For { iter, body, .. } => {
                            expr(iter, acc);
                            stmts(body, acc);
                        }
                        HirStmtKind::Match { scrut, arms } => {
                            expr(scrut, acc);
                            for a in arms {
                                stmts(&a.body, acc);
                            }
                        }
                        HirStmtKind::Break | HirStmtKind::Continue => {}
                    }
                }
            }
            let mut names = Vec::new();
            stmts(&f.body, &mut names);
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
    Ok(HirProgram {
        functions: out,
        structs: prog.structs.clone(),
        enums: prog.enums.clone(),
    })
}

pub fn dump_hir(p: &HirProgram) -> String {
    let mut s = String::from("hir version 2\n");
    for d in &p.structs {
        s.push_str(&format!(
            "struct {} fields={:?}\n",
            d.name,
            d.fields
                .iter()
                .map(|f| format!("{}:{}", f.0, f.1.name()))
                .collect::<Vec<_>>()
        ));
    }
    for d in &p.enums {
        s.push_str(&format!(
            "enum {} variants={:?}\n",
            d.name,
            d.variants.iter().map(|v| v.0.clone()).collect::<Vec<_>>()
        ));
    }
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
            s.push_str(&format!(
                "{ind}{}: {:?}\n",
                e.ty.name(),
                std::mem::discriminant(&e.kind)
            ));
            match &e.kind {
                HirExprKind::Call { args, .. } | HirExprKind::Builtin { args, .. } => {
                    for a in args {
                        expr(a, s, &format!("{ind}  "));
                    }
                }
                HirExprKind::Print(a) | HirExprKind::Unary { expr: a, .. } => {
                    expr(a, s, &format!("{ind}  "))
                }
                HirExprKind::Binary { left, right, .. } => {
                    expr(left, s, &format!("{ind}  "));
                    expr(right, s, &format!("{ind}  "));
                }
                HirExprKind::List(items) => {
                    for a in items {
                        expr(a, s, &format!("{ind}  "));
                    }
                }
                HirExprKind::Match { scrut, arms } => {
                    expr(scrut, s, &format!("{ind}  "));
                    for a in arms {
                        expr(&a.expr, s, &format!("{ind}  "));
                    }
                }
                _ => {}
            }
        }
        fn stmts(v: &[HirStmt], s: &mut String, ind: &str) {
            for st in v {
                s.push_str(&format!("{ind}{:?}\n", std::mem::discriminant(&st.kind)));
                match &st.kind {
                    HirStmtKind::Bind { expr: e, .. }
                    | HirStmtKind::Assign { expr: e, .. }
                    | HirStmtKind::Expr(e) => expr(e, s, &format!("{ind}  ")),
                    HirStmtKind::Return(Some(e)) => expr(e, s, &format!("{ind}  ")),
                    HirStmtKind::If { cond, yes, no } => {
                        expr(cond, s, &format!("{ind}  "));
                        stmts(yes, s, &format!("{ind}  "));
                        stmts(no, s, &format!("{ind}  "));
                    }
                    HirStmtKind::While { cond, body } => {
                        expr(cond, s, &format!("{ind}  "));
                        stmts(body, s, &format!("{ind}  "));
                    }
                    HirStmtKind::For { iter, body, .. } => {
                        expr(iter, s, &format!("{ind}  "));
                        stmts(body, s, &format!("{ind}  "));
                    }
                    HirStmtKind::Match { scrut, arms } => {
                        expr(scrut, s, &format!("{ind}  "));
                        for a in arms {
                            stmts(&a.body, s, &format!("{ind}  "));
                        }
                    }
                    _ => {}
                }
            }
        }
        stmts(&f.body, &mut s, "  ");
    }
    s
}
