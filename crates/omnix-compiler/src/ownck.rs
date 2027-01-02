//! G5 ownership checker over real MIR CFG (opt-in via take/inout params).
//! GC retained; G4 programs (all Borrow) are unchanged: consumption only
//! happens at `take` call arguments, which G4 source cannot express.
//! Dataflow: must-init state per local joined at CFG merges; loops via
//! fixpoint, so take-in-loop and branch-merge maybe-moved are caught.
//! Drop plan per Return: deterministic reverse-decl order; Maybe locals
//! are conditional (runtime drop flag required in codegen, not yet emitted).
use crate::diagnostics::{Diagnostic, Result, Span};
use crate::mir::{InstrKind, MirFunction, MirProgram, Terminator};
use crate::syntax::{Mode, Ty};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum St {
    Uninit,
    Init,
    Moved,
    Maybe, // Init on some paths, Moved/Uninit on others
}
fn join(a: St, b: St) -> St {
    if a == b {
        a
    } else {
        St::Maybe
    }
}
pub fn is_copy(ty: Ty) -> bool {
    matches!(ty, Ty::Int | Ty::UInt | Ty::Float | Ty::Bool | Ty::Unit)
}
fn needs_drop(ty: Ty) -> bool {
    !is_copy(ty)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DropPlan {
    /// (block, unconditional drops, conditional drops needing drop flags)
    pub returns: Vec<(usize, Vec<usize>, Vec<usize>)>,
}

pub fn verify_own(p: &MirProgram) -> Result<BTreeMap<String, DropPlan>> {
    let modes: BTreeMap<&str, &[Mode]> = p
        .functions
        .iter()
        .map(|f| (f.name.as_str(), f.param_modes.as_slice()))
        .collect();
    let mut plans = BTreeMap::new();
    for f in &p.functions {
        plans.insert(f.name.clone(), check_fn(f, &modes)?);
    }
    Ok(plans)
}

fn check_fn(f: &MirFunction, modes: &BTreeMap<&str, &[Mode]>) -> Result<DropPlan> {
    let n = f.locals.len();
    let nb = f.blocks.len();
    if nb == 0 {
        return Ok(DropPlan::default());
    }
    // successors
    let succ: Vec<Vec<usize>> = f
        .blocks
        .iter()
        .map(|b| match &b.term {
            Some(Terminator::Goto(t)) => vec![*t],
            Some(Terminator::Branch { yes, no, .. }) => vec![*yes, *no],
            _ => vec![],
        })
        .collect();
    let mut entry: Vec<Option<Vec<St>>> = vec![None; nb];
    let mut init = vec![St::Uninit; n];
    for &pr in &f.params {
        if pr < n {
            init[pr] = St::Init;
        }
    }
    entry[0] = Some(init);
    // Opt-in fn (any take/inout param): named->named non-Copy assignment
    // is a move. All-Borrow fns keep exact G4 aliasing semantics.
    let opt_in = f.param_modes.iter().any(|m| *m != Mode::Borrow);
    // Locals aliased by non-Copy Copy (G4 GC aliasing): excluded from drop
    // plan, GC owns them. Only unaliased owners are drop-planned.
    let mut aliased: BTreeSet<usize> = BTreeSet::new();
    for b in &f.blocks {
        for ins in &b.instrs {
            if let InstrKind::Copy(src) = ins.kind {
                if src < n && !is_copy(f.locals[src].ty) {
                    // Named->named copy aliases; named->temp is a use.
                    if let Some(d) = ins.dest {
                        if d < n && !f.locals[d].temp && !f.locals[src].temp {
                            let src_borrowed = f
                                .params
                                .iter()
                                .position(|&x| x == src)
                                .and_then(|i| f.param_modes.get(i).copied())
                                .is_some_and(|m| m != Mode::Take);
                            if !(opt_in && !src_borrowed) {
                                aliased.insert(src);
                                aliased.insert(d);
                            }
                        }
                    }
                }
            }
        }
    }
    // Temp provenance: dest -> copied-from local (resolve take args).
    let mut provenance: BTreeMap<usize, usize> = BTreeMap::new();
    for b in &f.blocks {
        for ins in &b.instrs {
            if let (InstrKind::Copy(src), Some(d)) = (ins.kind.clone(), ins.dest) {
                provenance.insert(d, src);
            }
        }
    }
    let resolve = |mut l: usize| -> usize {
        for _ in 0..16 {
            match provenance.get(&l) {
                Some(&s) if f.locals.get(l).map(|x| x.temp).unwrap_or(false) => l = s,
                _ => break,
            }
        }
        l
    };
    let param_mode = |l: usize| -> Option<Mode> {
        f.params
            .iter()
            .position(|&x| x == l)
            .and_then(|i| f.param_modes.get(i).copied())
    };
    let mut errors: BTreeSet<(usize, usize, &'static str)> = BTreeSet::new();
    let mut first_err: Option<Diagnostic> = None;
    let mut plan = DropPlan::default();
    // Fixpoint; bounded by blocks * locals state changes.
    for _ in 0..(nb * (n + 2) + 4) {
        let mut changed = false;
        plan = DropPlan::default();
        for bi in 0..nb {
            let Some(mut st) = entry[bi].clone() else {
                continue;
            };
            let block = &f.blocks[bi];
            let use_local = |st: &[St],
                             l: usize,
                             span: Span,
                             errors: &mut BTreeSet<_>,
                             fe: &mut Option<Diagnostic>| {
                if l >= n {
                    return;
                }
                let (code, msg) = match st[l] {
                    St::Moved => ("OMX-OWN-001", "use of moved value"),
                    St::Maybe => ("OMX-OWN-002", "use of possibly-moved value"),
                    _ => return,
                };
                if errors.insert((span.byte_offset, l, code)) && fe.is_none() {
                    *fe = Some(Diagnostic::new(
                        code,
                        format!("{msg}: {}", f.locals[l].name),
                        span,
                    ));
                }
            };
            for ins in &block.instrs {
                match &ins.kind {
                    InstrKind::Const(_) => {}
                    InstrKind::Copy(s) => {
                        use_local(&st, *s, ins.span, &mut errors, &mut first_err);
                        if opt_in
                            && *s < n
                            && !is_copy(f.locals[*s].ty)
                            && !f.locals[*s].temp
                            && !matches!(param_mode(*s), Some(Mode::Borrow) | Some(Mode::Inout))
                            && ins
                                .dest
                                .is_some_and(|d| d < n && d != *s && !f.locals[d].temp)
                        {
                            st[*s] = St::Moved;
                        }
                    }
                    InstrKind::Binary { left, right, .. } => {
                        use_local(&st, *left, ins.span, &mut errors, &mut first_err);
                        use_local(&st, *right, ins.span, &mut errors, &mut first_err);
                    }
                    InstrKind::Unary { expr, .. } => {
                        use_local(&st, *expr, ins.span, &mut errors, &mut first_err)
                    }
                    InstrKind::Print(s) => {
                        use_local(&st, *s, ins.span, &mut errors, &mut first_err)
                    }
                    InstrKind::Builtin { args, .. } => {
                        for a in args {
                            use_local(&st, *a, ins.span, &mut errors, &mut first_err);
                        }
                    }
                    InstrKind::Call { name, args } => {
                        let cm = modes.get(name.as_str()).copied().unwrap_or(&[]);
                        for (i, a) in args.iter().enumerate() {
                            use_local(&st, *a, ins.span, &mut errors, &mut first_err);
                            if cm.get(i) == Some(&Mode::Take) && *a < n && !is_copy(f.locals[*a].ty)
                            {
                                let ra = resolve(*a);
                                if param_mode(ra) == Some(Mode::Borrow)
                                    && errors.insert((ins.span.byte_offset, ra, "OMX-OWN-003"))
                                    && first_err.is_none()
                                {
                                    first_err = Some(Diagnostic::new(
                                        "OMX-OWN-003",
                                        format!(
                                            "move out of borrowed parameter: {}",
                                            f.locals[ra].name
                                        ),
                                        ins.span,
                                    ));
                                }
                                st[*a] = St::Moved;
                                if ra < n {
                                    st[ra] = St::Moved;
                                }
                            }
                        }
                    }
                }
                if let Some(d) = ins.dest {
                    if d < n {
                        st[d] = St::Init;
                    }
                }
            }
            match &block.term {
                Some(Terminator::Branch { cond, .. }) => {
                    use_local(&st, *cond, block.span, &mut errors, &mut first_err)
                }
                Some(Terminator::Return(v)) => {
                    if let Some(v) = v {
                        use_local(&st, *v, block.span, &mut errors, &mut first_err);
                    }
                    let mut uncond = vec![];
                    let mut cond_drops = vec![];
                    for l in (0..n).rev() {
                        if f.locals[l].temp || !needs_drop(f.locals[l].ty) || aliased.contains(&l) {
                            continue;
                        }
                        // Borrow/Inout params are caller-owned: never dropped here.
                        if matches!(param_mode(l), Some(Mode::Borrow) | Some(Mode::Inout)) {
                            continue;
                        }
                        if Some(l) == *v {
                            continue; // returned value moves out, not dropped
                        }
                        match st[l] {
                            St::Init => uncond.push(l),
                            St::Maybe => cond_drops.push(l),
                            _ => {}
                        }
                    }
                    // Inout params must be Init at return (caller gets a value back).
                    for (i, &pr) in f.params.iter().enumerate() {
                        if f.param_modes.get(i) == Some(&Mode::Inout)
                            && pr < n
                            && st[pr] != St::Init
                            && errors.insert((block.span.byte_offset, pr, "OMX-OWN-004"))
                            && first_err.is_none()
                        {
                            first_err = Some(Diagnostic::new(
                                "OMX-OWN-004",
                                format!("inout parameter not reinitialized: {}", f.locals[pr].name),
                                block.span,
                            ));
                        }
                    }
                    plan.returns.push((bi, uncond, cond_drops));
                }
                _ => {}
            }
            for &s in &succ[bi] {
                if s >= nb {
                    continue;
                }
                match &mut entry[s] {
                    None => {
                        entry[s] = Some(st.clone());
                        changed = true;
                    }
                    Some(cur) => {
                        for i in 0..n {
                            let j = join(cur[i], st[i]);
                            if j != cur[i] {
                                cur[i] = j;
                                changed = true;
                            }
                        }
                    }
                }
            }
        }
        if !changed {
            break;
        }
        // Errors from non-final iterations may be spurious (state only
        // worsens Init->Maybe, never Moved->Init, so Moved errors are
        // stable; Maybe errors are also stable once seen). Keep them.
    }
    if let Some(e) = first_err {
        return Err(e);
    }
    Ok(plan)
}
