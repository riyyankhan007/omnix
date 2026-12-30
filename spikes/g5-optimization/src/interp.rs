//! Reference interpreter for `OptProgram`, recording exact stdout, trap code,
//! allocation count, stack promotions, copies, drops, and bounds checks executed.

use crate::ir::{AllocKind, Op, OptProgram, Term};
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Val {
    Int(i64),
    Bool(bool),
    Pair(i64, i64),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trap {
    Overflow,
    DivZero,
    Bounds,
    MissingFn,
    TypeError,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExecTrace {
    pub stdout: Vec<String>,
    pub trap: Option<Trap>,
    pub heap_allocs: usize,
    pub stack_allocs: usize,
    pub sroa_allocs: usize,
    pub copies: usize,
    pub bounds_checks: usize,
    pub drops: Vec<usize>,
}

pub fn run(prog: &OptProgram) -> ExecTrace {
    let mut trace = ExecTrace::default();
    let _ = exec_fn(prog, "main", &mut trace);
    trace
}

fn exec_fn(prog: &OptProgram, name: &str, trace: &mut ExecTrace) -> Option<Val> {
    let f = match prog.get(name) {
        Some(f) => f,
        None => {
            trace.trap = Some(Trap::MissingFn);
            return None;
        }
    };
    let mut env: HashMap<usize, Val> = HashMap::new();
    let mut bi = 0usize;
    loop {
        let b = &f.blocks[bi];
        for ins in &b.instrs {
            match &ins.op {
                Op::ConstInt(v) => {
                    if let Some(d) = ins.dest {
                        env.insert(d, Val::Int(*v));
                    }
                }
                Op::ConstBool(v) => {
                    if let Some(d) = ins.dest {
                        env.insert(d, Val::Bool(*v));
                    }
                }
                Op::Copy(s) => {
                    trace.copies += 1;
                    let v = env.get(s)?.clone();
                    if let Some(d) = ins.dest {
                        env.insert(d, v);
                    }
                }
                Op::CheckedAdd(a, c) => match (env.get(a), env.get(c)) {
                    (Some(Val::Int(x)), Some(Val::Int(y))) => match x.checked_add(*y) {
                        Some(r) => {
                            if let Some(d) = ins.dest {
                                env.insert(d, Val::Int(r));
                            }
                        }
                        None => {
                            trace.trap = Some(Trap::Overflow);
                            return None;
                        }
                    },
                    _ => {
                        trace.trap = Some(Trap::TypeError);
                        return None;
                    }
                },
                Op::CheckedSub(a, c) => match (env.get(a), env.get(c)) {
                    (Some(Val::Int(x)), Some(Val::Int(y))) => match x.checked_sub(*y) {
                        Some(r) => {
                            if let Some(d) = ins.dest {
                                env.insert(d, Val::Int(r));
                            }
                        }
                        None => {
                            trace.trap = Some(Trap::Overflow);
                            return None;
                        }
                    },
                    _ => {
                        trace.trap = Some(Trap::TypeError);
                        return None;
                    }
                },
                Op::CheckedMul(a, c) => match (env.get(a), env.get(c)) {
                    (Some(Val::Int(x)), Some(Val::Int(y))) => match x.checked_mul(*y) {
                        Some(r) => {
                            if let Some(d) = ins.dest {
                                env.insert(d, Val::Int(r));
                            }
                        }
                        None => {
                            trace.trap = Some(Trap::Overflow);
                            return None;
                        }
                    },
                    _ => {
                        trace.trap = Some(Trap::TypeError);
                        return None;
                    }
                },
                Op::CheckedDiv(a, c) => match (env.get(a), env.get(c)) {
                    (Some(Val::Int(_)), Some(Val::Int(0))) => {
                        trace.trap = Some(Trap::DivZero);
                        return None;
                    }
                    (Some(Val::Int(x)), Some(Val::Int(y))) => match x.checked_div(*y) {
                        Some(r) => {
                            if let Some(d) = ins.dest {
                                env.insert(d, Val::Int(r));
                            }
                        }
                        None => {
                            trace.trap = Some(Trap::Overflow);
                            return None;
                        }
                    },
                    _ => {
                        trace.trap = Some(Trap::TypeError);
                        return None;
                    }
                },
                Op::AllocPair { kind, f0, f1 } => {
                    match kind {
                        AllocKind::Heap => trace.heap_allocs += 1,
                        AllocKind::Stack => trace.stack_allocs += 1,
                        AllocKind::ScalarReplaced => trace.sroa_allocs += 1,
                    }
                    let (Some(Val::Int(v0)), Some(Val::Int(v1))) = (env.get(f0), env.get(f1))
                    else {
                        trace.trap = Some(Trap::TypeError);
                        return None;
                    };
                    if let Some(d) = ins.dest {
                        env.insert(d, Val::Pair(*v0, *v1));
                    }
                }
                Op::LoadField { base, field } => {
                    if let Some(Val::Pair(v0, v1)) = env.get(base) {
                        if let Some(d) = ins.dest {
                            env.insert(d, Val::Int(if *field == 0 { *v0 } else { *v1 }));
                        }
                    } else {
                        trace.trap = Some(Trap::TypeError);
                        return None;
                    }
                }
                Op::StoreDest { dest_slot, src } => {
                    let v = env.get(src)?.clone();
                    env.insert(*dest_slot, v);
                }
                Op::BoundsCheck { index, len } => {
                    trace.bounds_checks += 1;
                    if let Some(Val::Int(i)) = env.get(index) {
                        if *i < 0 || *i >= *len {
                            trace.trap = Some(Trap::Bounds);
                            return None;
                        }
                    }
                }
                Op::BoundsCheckElided { .. } => {}
                Op::Drop(id) => trace.drops.push(*id),
                Op::Print(v) => match env.get(v) {
                    Some(Val::Int(n)) => trace.stdout.push(n.to_string()),
                    Some(Val::Bool(b)) => trace.stdout.push(b.to_string()),
                    Some(Val::Pair(a, c)) => trace.stdout.push(format!("({a}, {c})")),
                    None => {
                        trace.trap = Some(Trap::TypeError);
                        return None;
                    }
                },
                Op::Call { callee, .. } => {
                    let ret = exec_fn(prog, callee, trace)?;
                    if let Some(d) = ins.dest {
                        env.insert(d, ret);
                    }
                }
            }
        }
        match b.term {
            Term::Goto(next) => bi = next,
            Term::Branch { cond, yes, no } => match env.get(&cond) {
                Some(Val::Bool(true)) => bi = yes,
                Some(Val::Bool(false)) => bi = no,
                _ => {
                    trace.trap = Some(Trap::TypeError);
                    return None;
                }
            },
            Term::Return(None) => return None,
            Term::Return(Some(v)) => return env.get(&v).cloned(),
        }
    }
}
