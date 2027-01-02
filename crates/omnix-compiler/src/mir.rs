//! COMP-05/07: MIR — explicit CFG, typed locals, checked ops, traps in interp.
//! IR schema version 1 (debug dump; binary serialization is G3 prep, docs/G3.md).
use crate::diagnostics::Span;
use crate::hir::{HirArmExpr, HirExpr, HirExprKind, HirFunction, HirProgram, HirStmt, HirStmtKind};
use crate::syntax::{ContractObligation, EnumDecl, Pattern, StructDecl};
use crate::syntax::{Ty, Value};
use std::collections::BTreeSet;

pub const IR_VERSION: u32 = 2;

#[derive(Clone, Debug)]
pub struct MirLocal {
    pub name: String,
    pub ty: Ty,
    pub mutable: bool,
    pub param: bool,
    pub temp: bool,
}
#[derive(Clone, Debug)]
pub enum InstrKind {
    Const(Value),
    Copy(usize),
    Binary {
        op: &'static str,
        left: usize,
        right: usize,
    },
    Unary {
        op: &'static str,
        expr: usize,
    },
    Call {
        name: String,
        args: Vec<usize>,
    },
    Builtin {
        name: String,
        args: Vec<usize>,
    },
    Print(usize),
}
#[derive(Clone, Debug)]
pub struct Instr {
    pub dest: Option<usize>,
    pub kind: InstrKind,
    pub span: Span,
}
#[derive(Clone, Debug)]
pub enum Terminator {
    Goto(usize),
    Branch { cond: usize, yes: usize, no: usize },
    Return(Option<usize>),
    Unreachable,
}
#[derive(Clone, Debug)]
pub struct Block {
    pub instrs: Vec<Instr>,
    pub term: Option<Terminator>,
    pub span: Span,
}
#[derive(Clone, Debug)]
pub struct MirFunction {
    pub name: String,
    pub span: Span,
    pub params: Vec<usize>,
    pub param_modes: Vec<crate::syntax::Mode>,
    pub result: Ty,
    pub locals: Vec<MirLocal>,
    pub blocks: Vec<Block>,
    pub effects: BTreeSet<&'static str>,
    pub contracts: Vec<ContractObligation>,
}
#[derive(Clone, Debug)]
pub struct MirProgram {
    pub version: u32,
    pub functions: Vec<MirFunction>,
    pub structs: Vec<StructDecl>,
    pub enums: Vec<EnumDecl>,
}
impl MirProgram {
    pub fn get(&self, name: &str) -> Option<&MirFunction> {
        self.functions.iter().find(|f| f.name == name)
    }
}

fn const_string(e: &HirExpr) -> Option<String> {
    match &e.kind {
        HirExprKind::Literal(Value::String(s)) => Some(s.clone()),
        HirExprKind::Binary { op, left, right } if *op == "+" => {
            let mut l = const_string(left)?;
            l.push_str(&const_string(right)?);
            Some(l)
        }
        _ => None,
    }
}

struct Builder {
    locals: Vec<MirLocal>,
    blocks: Vec<Block>,
    cur: usize,
    span: Span,
    loops: Vec<(usize, usize)>, // (continue target, break target)
    enums: Vec<EnumDecl>,
    structs: Vec<StructDecl>,
}
impl Builder {
    fn new_block(&mut self) -> usize {
        self.blocks.push(Block {
            instrs: Vec::new(),
            term: None,
            span: self.span,
        });
        self.blocks.len() - 1
    }
    fn temp(&mut self, ty: Ty) -> usize {
        self.locals.push(MirLocal {
            name: format!("t{}", self.locals.len()),
            ty,
            mutable: false,
            param: false,
            temp: true,
        });
        self.locals.len() - 1
    }
    fn emit(&mut self, dest: Option<usize>, kind: InstrKind, span: Span) {
        self.blocks[self.cur]
            .instrs
            .push(Instr { dest, kind, span });
    }
    fn terminate(&mut self, t: Terminator) {
        if self.blocks[self.cur].term.is_none() {
            self.blocks[self.cur].term = Some(t);
        }
    }
    fn terminated(&self) -> bool {
        self.blocks[self.cur].term.is_some()
    }

    #[allow(unused_variables, unreachable_code)] // extracted-arm bindings
    fn expr(&mut self, e: &HirExpr) -> usize {
        match &e.kind {
            HirExprKind::Literal(_) => self.mir_expr_0_hirexprkind_literal_v(e),
            HirExprKind::Local(id) => *id,
            HirExprKind::Print(_) => self.mir_expr_1_hirexprkind_print_a(e),
            HirExprKind::Call { name, args } => self.mir_expr_2_hirexprkind_call_name_args(e),
            HirExprKind::Unary { op, expr } => self.mir_expr_3_hirexprkind_unary_op_expr(e),
            HirExprKind::Builtin { name, args } => self.mir_expr_4_hirexprkind_builtin_name_args(e),
            HirExprKind::List(_) => self.mir_expr_5_hirexprkind_list_items(e),
            HirExprKind::Match { scrut, arms } => self.mir_expr_6_hirexprkind_match_scrut_arms(e),
            HirExprKind::Binary { op, left, right } if *op == "&&" || *op == "||" => {
                // Short-circuit CFG; result initialized before branch (dominance).
                let d = self.temp(Ty::Bool);
                // d is a temp assigned in branches; mark mutable non-temp so
                // verifier's single-assignment rule applies only to true temps.
                self.locals[d].mutable = true;
                self.locals[d].temp = false;
                let init = *op != "&&";
                self.emit(Some(d), InstrKind::Const(Value::Bool(init)), e.span);
                let l = self.expr(left);
                let rhs_block = self.new_block();
                let merge = self.new_block();
                if *op == "&&" {
                    self.terminate(Terminator::Branch {
                        cond: l,
                        yes: rhs_block,
                        no: merge,
                    });
                } else {
                    self.terminate(Terminator::Branch {
                        cond: l,
                        yes: merge,
                        no: rhs_block,
                    });
                }
                self.cur = rhs_block;
                let r = self.expr(right);
                self.emit(Some(d), InstrKind::Copy(r), e.span);
                self.terminate(Terminator::Goto(merge));
                self.cur = merge;
                d
            }
            HirExprKind::Binary { op, left, right } => {
                // Constant-fold literal string concatenation: strings are
                // immutable, so "a"+"b" is exactly the literal "ab" with
                // no allocation, trap, or observable difference (length
                // limits apply to runtime values; a folded literal is
                // already bounded by source size). Non-constant operands
                // keep the checked runtime concat path unchanged.
                if *op == "+" {
                    if let Some(s) = const_string(e) {
                        let d = self.temp(e.ty);
                        self.emit(Some(d), InstrKind::Const(Value::String(s)), e.span);
                        return d;
                    }
                }
                let _ = (left, right);
                self.mir_expr_7_hirexprkind_binary_op_left_right(e)
            }
        }
    }
    #[inline(never)]
    #[allow(unused_variables, unreachable_code)]
    fn mir_expr_0_hirexprkind_literal_v(&mut self, e: &HirExpr) -> usize {
        let HirExprKind::Literal(v) = &e.kind else {
            unreachable!()
        };
        let d = self.temp(e.ty);
        self.emit(Some(d), InstrKind::Const(v.clone()), e.span);
        d
    }
    #[inline(never)]
    #[allow(unused_variables, unreachable_code)]
    fn mir_expr_1_hirexprkind_print_a(&mut self, e: &HirExpr) -> usize {
        let HirExprKind::Print(a) = &e.kind else {
            unreachable!()
        };
        let v = self.expr(a);
        self.emit(None, InstrKind::Print(v), e.span);
        let d = self.temp(Ty::Unit);
        self.emit(Some(d), InstrKind::Const(Value::Unit), e.span);
        d
    }
    #[inline(never)]
    #[allow(unused_variables, unreachable_code)]
    fn mir_expr_2_hirexprkind_call_name_args(&mut self, e: &HirExpr) -> usize {
        let HirExprKind::Call { name, args } = &e.kind else {
            unreachable!()
        };
        let mut ids = Vec::new();
        for a in args {
            ids.push(self.expr(a));
        }
        let d = self.temp(e.ty);
        self.emit(
            Some(d),
            InstrKind::Call {
                name: name.clone(),
                args: ids,
            },
            e.span,
        );
        d
    }
    #[inline(never)]
    #[allow(unused_variables, unreachable_code)]
    fn mir_expr_3_hirexprkind_unary_op_expr(&mut self, e: &HirExpr) -> usize {
        let HirExprKind::Unary { op, expr } = &e.kind else {
            unreachable!()
        };
        let v = self.expr(expr);
        let d = self.temp(e.ty);
        self.emit(Some(d), InstrKind::Unary { op, expr: v }, e.span);
        d
    }
    #[inline(never)]
    #[allow(unused_variables, unreachable_code)]
    fn mir_expr_4_hirexprkind_builtin_name_args(&mut self, e: &HirExpr) -> usize {
        let HirExprKind::Builtin { name, args } = &e.kind else {
            unreachable!()
        };
        let mut ids = Vec::new();
        for a in args {
            ids.push(self.expr(a));
        }
        let d = self.temp(e.ty);
        self.emit(
            Some(d),
            InstrKind::Builtin {
                name: name.clone(),
                args: ids,
            },
            e.span,
        );
        d
    }
    #[inline(never)]
    #[allow(unused_variables, unreachable_code)]
    fn mir_expr_5_hirexprkind_list_items(&mut self, e: &HirExpr) -> usize {
        let HirExprKind::List(items) = &e.kind else {
            unreachable!()
        };
        let ctor = match e.ty {
            Ty::ListInt | Ty::ArrayInt(_) => "list_int",
            Ty::ListString | Ty::ArrayString(_) => "list_string",
            Ty::ListFloat => "list_float",
            _ => "list_bool",
        };
        let list_ty = match e.ty {
            Ty::ArrayInt(_) => Ty::ListInt,
            Ty::ArrayString(_) => Ty::ListString,
            t => t,
        };
        let d = self.temp(list_ty);
        self.emit(
            Some(d),
            InstrKind::Builtin {
                name: ctor.into(),
                args: vec![],
            },
            e.span,
        );
        let push = match list_ty {
            Ty::ListInt => "push_int",
            Ty::ListString => "push_string",
            Ty::ListFloat => "push_float",
            _ => "push_bool",
        };
        for it in items {
            let v = self.expr(it);
            let u = self.temp(Ty::Unit);
            self.emit(
                Some(u),
                InstrKind::Builtin {
                    name: push.into(),
                    args: vec![d, v],
                },
                e.span,
            );
        }
        if list_ty != e.ty {
            // B2-1: convert via array_from_list_*_<n> (fresh copy,
            // runtime length trap), never a retyping Copy.
            let n = match e.ty {
                Ty::ArrayInt(n) | Ty::ArrayString(n) => n,
                _ => unreachable!(),
            };
            let conv = match e.ty {
                Ty::ArrayInt(_) => format!("array_from_list_int_{n}"),
                _ => format!("array_from_list_string_{n}"),
            };
            self.builtin_call(&conv, vec![d], e.ty, e.span)
        } else {
            d
        }
    }
    #[inline(never)]
    #[allow(unused_variables, unreachable_code)]
    fn mir_expr_6_hirexprkind_match_scrut_arms(&mut self, e: &HirExpr) -> usize {
        let HirExprKind::Match { scrut, arms } = &e.kind else {
            unreachable!()
        };
        let sc = self.expr(scrut);
        let result = self.temp(e.ty);
        self.locals[result].mutable = true;
        self.locals[result].temp = false;
        // Initialize before branching so merge use is dominated.
        let init = self.default_value(e.ty, e.span);
        self.emit(Some(result), InstrKind::Copy(init), e.span);
        let merge = self.new_block();
        self.match_arms_expr(sc, scrut.ty, arms, result, merge, e.span);
        self.cur = merge;
        result
    }
    #[inline(never)]
    #[allow(unused_variables, unreachable_code)]
    fn mir_expr_7_hirexprkind_binary_op_left_right(&mut self, e: &HirExpr) -> usize {
        let HirExprKind::Binary { op, left, right } = &e.kind else {
            unreachable!()
        };
        let l = self.expr(left);
        let r = self.expr(right);
        let d = self.temp(e.ty);
        self.emit(
            Some(d),
            InstrKind::Binary {
                op,
                left: l,
                right: r,
            },
            e.span,
        );
        d
    }

    fn default_value(&mut self, ty: Ty, span: Span) -> usize {
        let d = self.temp(ty);
        match ty {
            Ty::Int => self.emit(Some(d), InstrKind::Const(Value::Int(0)), span),
            Ty::UInt => self.emit(Some(d), InstrKind::Const(Value::UInt(0)), span),
            Ty::Float => self.emit(Some(d), InstrKind::Const(Value::Float(0.0)), span),
            Ty::Bool => self.emit(Some(d), InstrKind::Const(Value::Bool(false)), span),
            Ty::Unit => self.emit(Some(d), InstrKind::Const(Value::Unit), span),
            Ty::String => self.emit(
                Some(d),
                InstrKind::Const(Value::String(String::new())),
                span,
            ),
            Ty::ListInt => self.emit(
                Some(d),
                InstrKind::Builtin {
                    name: "list_int".into(),
                    args: vec![],
                },
                span,
            ),
            Ty::ListString => self.emit(
                Some(d),
                InstrKind::Builtin {
                    name: "list_string".into(),
                    args: vec![],
                },
                span,
            ),
            // B2-1: Array default is n element defaults converted via
            // array_from_list_*_<n>, not an empty list retyped as Array.
            Ty::ArrayInt(n) | Ty::ArrayString(n) => {
                let (list_ty, ctor, push, conv) = if matches!(ty, Ty::ArrayInt(_)) {
                    (
                        Ty::ListInt,
                        "list_int",
                        "push_int",
                        format!("array_from_list_int_{n}"),
                    )
                } else {
                    (
                        Ty::ListString,
                        "list_string",
                        "push_string",
                        format!("array_from_list_string_{n}"),
                    )
                };
                let list = self.temp(list_ty);
                self.emit(
                    Some(list),
                    InstrKind::Builtin {
                        name: ctor.into(),
                        args: vec![],
                    },
                    span,
                );
                for _ in 0..n {
                    let v = self.temp(list_ty.elem().unwrap());
                    let elem_default = if matches!(ty, Ty::ArrayInt(_)) {
                        Value::Int(0)
                    } else {
                        Value::String(String::new())
                    };
                    self.emit(Some(v), InstrKind::Const(elem_default), span);
                    let u = self.temp(Ty::Unit);
                    self.emit(
                        Some(u),
                        InstrKind::Builtin {
                            name: push.into(),
                            args: vec![list, v],
                        },
                        span,
                    );
                }
                self.emit(
                    Some(d),
                    InstrKind::Builtin {
                        name: conv,
                        args: vec![list],
                    },
                    span,
                );
            }
            Ty::ListFloat => self.emit(
                Some(d),
                InstrKind::Builtin {
                    name: "list_float".into(),
                    args: vec![],
                },
                span,
            ),
            Ty::ListBool => self.emit(
                Some(d),
                InstrKind::Builtin {
                    name: "list_bool".into(),
                    args: vec![],
                },
                span,
            ),
            Ty::MapStringInt => self.emit(
                Some(d),
                InstrKind::Builtin {
                    name: "map_string_int".into(),
                    args: vec![],
                },
                span,
            ),
            Ty::MapStringString => self.emit(
                Some(d),
                InstrKind::Builtin {
                    name: "map_string_string".into(),
                    args: vec![],
                },
                span,
            ),
            t if t.option_elem().is_some() => {
                let e = t.option_elem().unwrap();
                self.emit(
                    Some(d),
                    InstrKind::Builtin {
                        name: format!("option_none_{}", Self::suffix(e)),
                        args: vec![],
                    },
                    span,
                );
            }
            t if t.result_elem().is_some() => {
                let e = t.result_elem().unwrap();
                let msg = self.temp(Ty::String);
                self.emit(
                    Some(msg),
                    InstrKind::Const(Value::String(String::new())),
                    span,
                );
                self.emit(
                    Some(d),
                    InstrKind::Builtin {
                        name: format!("result_err_{}", Self::suffix(e)),
                        args: vec![msg],
                    },
                    span,
                );
            }
            Ty::Record(id) => {
                // Dummy record from field defaults (overwritten by every arm).
                let fields = self.structs_for_default(id);
                let mut args = Vec::new();
                for fty in fields {
                    args.push(self.default_value(fty, span));
                }
                self.emit(
                    Some(d),
                    InstrKind::Builtin {
                        name: format!("record_make_{id}"),
                        args,
                    },
                    span,
                );
            }
            Ty::Enum(id) => {
                let payload = self
                    .enums
                    .get(id as usize)
                    .and_then(|e| e.variants.first())
                    .and_then(|v| v.1);
                let arg = match payload {
                    Some(t) => self.default_value(t, span),
                    None => {
                        let z = self.temp(Ty::Int);
                        self.emit(Some(z), InstrKind::Const(Value::Int(0)), span);
                        z
                    }
                };
                self.emit(
                    Some(d),
                    InstrKind::Builtin {
                        name: format!("enum_make_{id}_0"),
                        args: vec![arg],
                    },
                    span,
                );
            }
            _ => self.emit(Some(d), InstrKind::Const(Value::Int(0)), span),
        }
        d
    }
    fn structs_for_default(&self, id: u16) -> Vec<Ty> {
        self.structs
            .get(id as usize)
            .map(|d| d.fields.iter().map(|f| f.1).collect())
            .unwrap_or_default()
    }
    fn builtin_call(&mut self, name: &str, args: Vec<usize>, ty: Ty, span: Span) -> usize {
        let d = self.temp(ty);
        self.emit(
            Some(d),
            InstrKind::Builtin {
                name: name.into(),
                args,
            },
            span,
        );
        d
    }
    fn suffix(ty: Ty) -> &'static str {
        match ty {
            Ty::Int => "int",
            Ty::String => "string",
            Ty::Float => "float",
            Ty::Bool => "bool",
            _ => "int",
        }
    }
    fn pattern_test(&mut self, pat: &Pattern, sc: usize, sc_ty: Ty, span: Span) -> usize {
        let truth = |b: &mut Self, v: bool| {
            let d = b.temp(Ty::Bool);
            b.emit(Some(d), InstrKind::Const(Value::Bool(v)), span);
            d
        };
        match pat {
            Pattern::Wildcard | Pattern::Binding(_) => truth(self, true),
            Pattern::Bool(v) => {
                let d = self.temp(Ty::Bool);
                self.emit(Some(d), InstrKind::Const(Value::Bool(*v)), span);
                let r = self.temp(Ty::Bool);
                self.emit(
                    Some(r),
                    InstrKind::Binary {
                        op: "==",
                        left: sc,
                        right: d,
                    },
                    span,
                );
                r
            }
            Pattern::Int(v) => {
                let d = self.temp(Ty::Int);
                self.emit(Some(d), InstrKind::Const(Value::Int(*v)), span);
                let r = self.temp(Ty::Bool);
                self.emit(
                    Some(r),
                    InstrKind::Binary {
                        op: "==",
                        left: sc,
                        right: d,
                    },
                    span,
                );
                r
            }
            Pattern::Str(v) => {
                let d = self.temp(Ty::String);
                self.emit(Some(d), InstrKind::Const(Value::String(v.clone())), span);
                let r = self.temp(Ty::Bool);
                self.emit(
                    Some(r),
                    InstrKind::Binary {
                        op: "==",
                        left: sc,
                        right: d,
                    },
                    span,
                );
                r
            }
            Pattern::SomePat(_) => {
                let e = sc_ty.option_elem().unwrap();
                self.builtin_call(
                    &format!("option_is_some_{}", Self::suffix(e)),
                    vec![sc],
                    Ty::Bool,
                    span,
                )
            }
            Pattern::NonePat => {
                let e = sc_ty.option_elem().unwrap();
                let v = self.builtin_call(
                    &format!("option_is_some_{}", Self::suffix(e)),
                    vec![sc],
                    Ty::Bool,
                    span,
                );
                let r = self.temp(Ty::Bool);
                self.emit(Some(r), InstrKind::Unary { op: "!", expr: v }, span);
                r
            }
            Pattern::OkPat(_) => {
                let e = sc_ty.result_elem().unwrap();
                self.builtin_call(
                    &format!("result_is_ok_{}", Self::suffix(e)),
                    vec![sc],
                    Ty::Bool,
                    span,
                )
            }
            Pattern::ErrPat(_) => {
                let e = sc_ty.result_elem().unwrap();
                let v = self.builtin_call(
                    &format!("result_is_ok_{}", Self::suffix(e)),
                    vec![sc],
                    Ty::Bool,
                    span,
                );
                let r = self.temp(Ty::Bool);
                self.emit(Some(r), InstrKind::Unary { op: "!", expr: v }, span);
                r
            }
            Pattern::Variant(v, _) => {
                let Ty::Enum(id) = sc_ty else {
                    return truth(self, false);
                };
                let tag = self.enums[id as usize]
                    .variants
                    .iter()
                    .position(|x| &x.0 == v)
                    .unwrap_or(usize::MAX);
                let t = self.builtin_call(&format!("enum_tag_{id}"), vec![sc], Ty::Int, span);
                let d = self.temp(Ty::Int);
                self.emit(Some(d), InstrKind::Const(Value::Int(tag as i64)), span);
                let r = self.temp(Ty::Bool);
                self.emit(
                    Some(r),
                    InstrKind::Binary {
                        op: "==",
                        left: t,
                        right: d,
                    },
                    span,
                );
                r
            }
        }
    }
    fn pattern_bind(
        &mut self,
        pat: &Pattern,
        binding: Option<usize>,
        sc: usize,
        sc_ty: Ty,
        span: Span,
    ) {
        let Some(local) = binding else {
            return;
        };
        let ty = self.locals[local].ty;
        let v = match pat {
            Pattern::Binding(_) => sc,
            Pattern::SomePat(_) => self.builtin_call(
                &format!("option_unwrap_{}", Self::suffix(ty)),
                vec![sc],
                ty,
                span,
            ),
            Pattern::OkPat(_) => self.builtin_call(
                &format!("result_unwrap_{}", Self::suffix(ty)),
                vec![sc],
                ty,
                span,
            ),
            Pattern::ErrPat(_) => {
                let e = sc_ty.result_elem().unwrap();
                self.builtin_call(
                    &format!("result_err_msg_{}", Self::suffix(e)),
                    vec![sc],
                    Ty::String,
                    span,
                )
            }
            Pattern::Variant(v, _) => {
                let Ty::Enum(id) = sc_ty else {
                    return;
                };
                let tag = self.enums[id as usize]
                    .variants
                    .iter()
                    .position(|x| &x.0 == v)
                    .unwrap_or(0);
                self.builtin_call(&format!("enum_payload_{id}_{tag}"), vec![sc], ty, span)
            }
            _ => return,
        };
        if v != local {
            self.emit(Some(local), InstrKind::Copy(v), span);
        }
    }
    fn match_arms_expr(
        &mut self,
        sc: usize,
        sc_ty: Ty,
        arms: &[HirArmExpr],
        result: usize,
        merge: usize,
        span: Span,
    ) {
        for (i, arm) in arms.iter().enumerate() {
            let cond = self.pattern_test(&arm.pattern, sc, sc_ty, arm.span);
            let yes = self.new_block();
            let next = self.new_block();
            self.terminate(Terminator::Branch {
                cond,
                yes,
                no: next,
            });
            self.cur = yes;
            self.pattern_bind(&arm.pattern, arm.binding, sc, sc_ty, arm.span);
            let v = self.expr(&arm.expr);
            if !self.terminated() {
                if v != result {
                    self.emit(Some(result), InstrKind::Copy(v), arm.span);
                }
                self.terminate(Terminator::Goto(merge));
            }
            self.cur = next;
            if i + 1 == arms.len() {
                // Exhaustiveness checked in HIR; defensively unreachable.
                self.terminate(Terminator::Unreachable);
            }
        }
        let _ = span;
    }
    fn stmts(&mut self, v: &[HirStmt]) {
        for s in v {
            if self.terminated() {
                break;
            } // checker already rejects unreachable source
            self.span = s.span;
            match &s.kind {
                HirStmtKind::Bind { local, expr } | HirStmtKind::Assign { local, expr } => {
                    let v = self.expr(expr);
                    if v != *local {
                        self.emit(Some(*local), InstrKind::Copy(v), s.span);
                    }
                }
                HirStmtKind::Return(e) => {
                    let v = e.as_ref().map(|x| self.expr(x));
                    self.terminate(Terminator::Return(v));
                }
                HirStmtKind::Expr(e) => {
                    self.expr(e);
                }
                HirStmtKind::If { cond, yes, no } => {
                    let c = self.expr(cond);
                    let yes_b = self.new_block();
                    let no_b = self.new_block();
                    let merge = self.new_block();
                    self.terminate(Terminator::Branch {
                        cond: c,
                        yes: yes_b,
                        no: no_b,
                    });
                    self.cur = yes_b;
                    self.stmts(yes);
                    self.terminate(Terminator::Goto(merge));
                    self.cur = no_b;
                    self.stmts(no);
                    self.terminate(Terminator::Goto(merge));
                    self.cur = merge;
                }
                HirStmtKind::While { cond, body } => {
                    let header = self.new_block();
                    let body_b = self.new_block();
                    let exit = self.new_block();
                    self.terminate(Terminator::Goto(header));
                    self.cur = header;
                    let c = self.expr(cond);
                    self.terminate(Terminator::Branch {
                        cond: c,
                        yes: body_b,
                        no: exit,
                    });
                    self.cur = body_b;
                    self.loops.push((header, exit));
                    self.stmts(body);
                    self.loops.pop();
                    self.terminate(Terminator::Goto(header));
                    self.cur = exit;
                }
                HirStmtKind::For { local, iter, body } => {
                    // Snapshot length at entry; index-based iteration.
                    let list = self.expr(iter);
                    let list_ty = match iter.ty {
                        Ty::ArrayInt(_) => Ty::ListInt,
                        Ty::ArrayString(_) => Ty::ListString,
                        t => t,
                    };
                    // QA-D3 specified semantics: for-in iterates a snapshot
                    // taken at entry; body mutation of the source list does
                    // not affect iteration (oracle parity). B2-3: snapshot
                    // directly on the Array local (read-only builtin),
                    // no retyping Copy to a List local.
                    let snap_name = match list_ty {
                        Ty::ListInt => "snapshot_int",
                        Ty::ListString => "snapshot_string",
                        Ty::ListFloat => "snapshot_float",
                        _ => "snapshot_bool",
                    };
                    let list_local = self.builtin_call(snap_name, vec![list], list_ty, s.span);
                    let len_name = match list_ty {
                        Ty::ListInt => "len_int",
                        Ty::ListString => "len_string",
                        Ty::ListFloat => "len_float",
                        _ => "len_bool",
                    };
                    let len = self.builtin_call(len_name, vec![list_local], Ty::Int, s.span);
                    let idx = self.temp(Ty::Int);
                    self.locals[idx].mutable = true;
                    self.locals[idx].temp = false;
                    self.emit(Some(idx), InstrKind::Const(Value::Int(0)), s.span);
                    let header = self.new_block();
                    let body_b = self.new_block();
                    let incr = self.new_block();
                    let exit = self.new_block();
                    self.terminate(Terminator::Goto(header));
                    self.cur = header;
                    let cond = self.temp(Ty::Bool);
                    self.emit(
                        Some(cond),
                        InstrKind::Binary {
                            op: "<",
                            left: idx,
                            right: len,
                        },
                        s.span,
                    );
                    self.terminate(Terminator::Branch {
                        cond,
                        yes: body_b,
                        no: exit,
                    });
                    self.cur = body_b;
                    let elem = self.locals[*local].ty;
                    let idx_name = match elem {
                        Ty::Int => "index_int",
                        Ty::String => "index_string",
                        Ty::Float => "index_float",
                        _ => "index_bool",
                    };
                    let v = self.builtin_call(idx_name, vec![list_local, idx], elem, s.span);
                    self.emit(Some(*local), InstrKind::Copy(v), s.span);
                    self.loops.push((incr, exit));
                    self.stmts(body);
                    self.loops.pop();
                    self.terminate(Terminator::Goto(incr));
                    self.cur = incr;
                    let one = self.temp(Ty::Int);
                    self.emit(Some(one), InstrKind::Const(Value::Int(1)), s.span);
                    let next = self.temp(Ty::Int);
                    self.emit(
                        Some(next),
                        InstrKind::Binary {
                            op: "+",
                            left: idx,
                            right: one,
                        },
                        s.span,
                    );
                    self.emit(Some(idx), InstrKind::Copy(next), s.span);
                    self.terminate(Terminator::Goto(header));
                    self.cur = exit;
                }
                HirStmtKind::Match { scrut, arms } => {
                    let sc = self.expr(scrut);
                    let merge = self.new_block();
                    for (i, arm) in arms.iter().enumerate() {
                        let cond = self.pattern_test(&arm.pattern, sc, scrut.ty, arm.span);
                        let yes = self.new_block();
                        let next = self.new_block();
                        self.terminate(Terminator::Branch {
                            cond,
                            yes,
                            no: next,
                        });
                        self.cur = yes;
                        self.pattern_bind(&arm.pattern, arm.binding, sc, scrut.ty, arm.span);
                        self.stmts(&arm.body);
                        self.terminate(Terminator::Goto(merge));
                        self.cur = next;
                        if i + 1 == arms.len() {
                            self.terminate(Terminator::Unreachable);
                        }
                    }
                    self.cur = merge;
                }
                HirStmtKind::Break => {
                    let target = self.loops.last().map(|l| l.1).unwrap_or(self.cur);
                    self.terminate(Terminator::Goto(target));
                }
                HirStmtKind::Continue => {
                    let target = self.loops.last().map(|l| l.0).unwrap_or(self.cur);
                    self.terminate(Terminator::Goto(target));
                }
            }
        }
    }
}

pub fn lower(p: &HirProgram) -> MirProgram {
    let mut functions = Vec::new();
    for f in &p.functions {
        functions.push(lower_fn(f, &p.enums, &p.structs));
    }
    MirProgram {
        version: IR_VERSION,
        functions,
        structs: p.structs.clone(),
        enums: p.enums.clone(),
    }
}
fn lower_fn(f: &HirFunction, enums: &[EnumDecl], structs: &[StructDecl]) -> MirFunction {
    let locals = f
        .locals
        .iter()
        .map(|l| MirLocal {
            name: l.name.clone(),
            ty: l.ty,
            mutable: l.mutable,
            param: l.param,
            temp: false,
        })
        .collect();
    let mut b = Builder {
        locals,
        blocks: vec![Block {
            instrs: Vec::new(),
            term: None,
            span: f.span,
        }],
        cur: 0,
        span: f.span,
        loops: Vec::new(),
        enums: enums.to_vec(),
        structs: structs.to_vec(),
    };
    b.stmts(&f.body);
    if !b.terminated() {
        if f.result == Ty::Unit {
            b.terminate(Terminator::Return(None));
        } else {
            b.terminate(Terminator::Unreachable);
        }
    }
    // Any block left unterminated (merge after both-return) is Unreachable.
    for block in b.blocks.iter_mut() {
        if block.term.is_none() {
            block.term = Some(Terminator::Unreachable);
        }
    }
    MirFunction {
        name: f.name.clone(),
        span: f.span,
        params: f.params.clone(),
        param_modes: f.param_modes.clone(),
        result: f.result,
        locals: b.locals,
        blocks: b.blocks,
        effects: f.effects.clone(),
        contracts: f.contracts.clone(),
    }
}

pub fn dump_mir(p: &MirProgram) -> String {
    let mut s = format!("mir version {}\n", p.version);
    for f in &p.functions {
        s.push_str(&format!(
            "fn {} -> {} effects={:?}\n",
            f.name,
            f.result.name(),
            f.effects
        ));
        for (i, l) in f.locals.iter().enumerate() {
            s.push_str(&format!(
                "  local %{i} {}: {}{}{}\n",
                l.name,
                l.ty.name(),
                if l.mutable { " mut" } else { "" },
                if l.temp { " temp" } else { "" }
            ));
        }
        for (bi, b) in f.blocks.iter().enumerate() {
            s.push_str(&format!("  bb{bi}:\n"));
            for ins in &b.instrs {
                let dest = ins.dest.map(|d| format!("%{d} = ")).unwrap_or_default();
                s.push_str(&format!("    {dest}{:?}\n", ins.kind));
            }
            s.push_str(&format!("    {:?}\n", b.term.as_ref().unwrap()));
        }
    }
    s
}
