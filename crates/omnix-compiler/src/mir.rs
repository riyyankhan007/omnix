//! COMP-05/07: MIR — explicit CFG, typed locals, checked ops, traps in interp.
//! IR schema version 1 (debug dump; binary serialization is G3 prep, docs/G3.md).
use crate::diagnostics::Span;
use crate::hir::{HirExpr, HirExprKind, HirFunction, HirProgram, HirStmt, HirStmtKind};
use crate::syntax::{Ty, Value};
use std::collections::BTreeSet;

pub const IR_VERSION: u32 = 1;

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
    pub result: Ty,
    pub locals: Vec<MirLocal>,
    pub blocks: Vec<Block>,
    pub effects: BTreeSet<&'static str>,
}
#[derive(Clone, Debug)]
pub struct MirProgram {
    pub version: u32,
    pub functions: Vec<MirFunction>,
}
impl MirProgram {
    pub fn get(&self, name: &str) -> Option<&MirFunction> {
        self.functions.iter().find(|f| f.name == name)
    }
}

struct Builder {
    locals: Vec<MirLocal>,
    blocks: Vec<Block>,
    cur: usize,
    span: Span,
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

    fn expr(&mut self, e: &HirExpr) -> usize {
        match &e.kind {
            HirExprKind::Literal(v) => {
                let d = self.temp(e.ty);
                self.emit(Some(d), InstrKind::Const(v.clone()), e.span);
                d
            }
            HirExprKind::Local(id) => *id,
            HirExprKind::Print(a) => {
                let v = self.expr(a);
                self.emit(None, InstrKind::Print(v), e.span);
                let d = self.temp(Ty::Unit);
                self.emit(Some(d), InstrKind::Const(Value::Unit), e.span);
                d
            }
            HirExprKind::Call { name, args } => {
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
            HirExprKind::Unary { op, expr } => {
                let v = self.expr(expr);
                let d = self.temp(e.ty);
                self.emit(Some(d), InstrKind::Unary { op, expr: v }, e.span);
                d
            }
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
        }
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
                    self.stmts(body);
                    self.terminate(Terminator::Goto(header));
                    self.cur = exit;
                }
            }
        }
    }
}

pub fn lower(p: &HirProgram) -> MirProgram {
    let mut functions = Vec::new();
    for f in &p.functions {
        functions.push(lower_fn(f));
    }
    MirProgram {
        version: IR_VERSION,
        functions,
    }
}
fn lower_fn(f: &HirFunction) -> MirFunction {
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
        result: f.result,
        locals: b.locals,
        blocks: b.blocks,
        effects: f.effects.clone(),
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
