//! COMP-06/QA-05: MIR verifier — CFG, types, dominance, effects, calls.
//! Rejects malformed IR; verifier alone does not prove source semantics.
use crate::diagnostics::{Diagnostic, Result, Span};
use crate::mir::{InstrKind, MirFunction, MirProgram, Terminator};
use crate::syntax::Ty;
use std::collections::{BTreeSet, HashMap, HashSet};

fn err(msg: impl Into<String>, span: Span) -> Diagnostic {
    Diagnostic::new("OMX-IR-001", msg, span)
}

pub fn verify(p: &MirProgram) -> Result<()> {
    if p.version != crate::mir::IR_VERSION {
        return Err(err(
            format!("unsupported IR version {}", p.version),
            Span::default(),
        ));
    }
    let mut sigs: HashMap<&str, (Vec<Ty>, Ty, &BTreeSet<&'static str>)> = HashMap::new();
    for f in &p.functions {
        if sigs
            .insert(
                &f.name,
                (
                    f.params
                        .iter()
                        .map(|i| f.locals.get(*i).map(|l| l.ty).unwrap_or(Ty::Unit))
                        .collect(),
                    f.result,
                    &f.effects,
                ),
            )
            .is_some()
        {
            return Err(err(format!("duplicate function {}", f.name), f.span));
        }
    }
    if !sigs.contains_key("main") {
        return Err(err("missing main", Span::default()));
    }
    for f in &p.functions {
        verify_fn(p, f, &sigs)?;
    }
    Ok(())
}

fn successors(t: &Terminator) -> Vec<usize> {
    match t {
        Terminator::Goto(b) => vec![*b],
        Terminator::Branch { yes, no, .. } => vec![*yes, *no],
        _ => vec![],
    }
}

fn verify_fn(
    p: &MirProgram,
    f: &MirFunction,
    sigs: &HashMap<&str, (Vec<Ty>, Ty, &BTreeSet<&'static str>)>,
) -> Result<()> {
    if f.blocks.is_empty() {
        return Err(err("function has no blocks", f.span));
    }
    for (i, &param) in f.params.iter().enumerate() {
        let l = f
            .locals
            .get(param)
            .ok_or_else(|| err("param local out of range", f.span))?;
        if !l.param {
            return Err(err(format!("param {i} not marked param"), f.span));
        }
    }
    // Reachability + dominators (iterative bitsets).
    let n = f.blocks.len();
    let mut reachable = vec![false; n];
    let mut stack = vec![0usize];
    while let Some(b) = stack.pop() {
        if b >= n {
            return Err(err("block target out of range", f.span));
        }
        if !reachable[b] {
            reachable[b] = true;
            if let Some(t) = &f.blocks[b].term {
                stack.extend(successors(t));
            }
        }
    }
    let mut preds: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (i, b) in f.blocks.iter().enumerate() {
        if reachable[i] {
            if let Some(t) = &b.term {
                for s in successors(t) {
                    if s < n {
                        preds[s].push(i);
                    }
                }
            }
        }
    }
    let mut dom: Vec<HashSet<usize>> = (0..n)
        .map(|i| {
            if i == 0 {
                HashSet::from([0])
            } else if reachable[i] {
                (0..n).filter(|x| reachable[*x]).collect()
            } else {
                HashSet::new()
            }
        })
        .collect();
    loop {
        let mut changed = false;
        for i in 1..n {
            if !reachable[i] {
                continue;
            }
            let ps: Vec<usize> = preds[i].iter().cloned().filter(|x| reachable[*x]).collect();
            if ps.is_empty() {
                continue;
            }
            let mut new = dom[ps[0]].clone();
            for pr in &ps[1..] {
                new = new.intersection(&dom[*pr]).cloned().collect();
            }
            new.insert(i);
            if new != dom[i] {
                dom[i] = new;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    // Definitions: params in bb0; instr dests.
    let mut defs: HashMap<usize, Vec<(usize, usize)>> = HashMap::new(); // local -> (block,instr idx)
    for &param in &f.params {
        defs.entry(param).or_default().push((0, usize::MAX));
    }
    let mut temp_defs: HashMap<usize, usize> = HashMap::new();
    for (bi, b) in f.blocks.iter().enumerate() {
        if b.term.is_none() {
            return Err(err(format!("bb{bi} missing terminator"), b.span));
        }
        for (ii, ins) in b.instrs.iter().enumerate() {
            if let Some(d) = ins.dest {
                let l = f
                    .locals
                    .get(d)
                    .ok_or_else(|| err("dest local out of range", ins.span))?;
                if l.param {
                    return Err(err("assignment to parameter", ins.span));
                }
                if l.temp {
                    *temp_defs.entry(d).or_default() += 1;
                    if temp_defs[&d] > 1 {
                        return Err(err("temp defined more than once", ins.span));
                    }
                }
                defs.entry(d).or_default().push((bi, ii));
            }
        }
    }
    let ty_of = |id: usize, span: Span| -> Result<Ty> {
        f.locals
            .get(id)
            .map(|l| l.ty)
            .ok_or_else(|| err("local out of range", span))
    };
    let check_use = |id: usize, bi: usize, ii: usize, span: Span| -> Result<()> {
        ty_of(id, span)?;
        if !reachable[bi] {
            return Ok(());
        }
        let ds = defs
            .get(&id)
            .ok_or_else(|| err(format!("use of undefined local %{id}"), span))?;
        let dominated = ds
            .iter()
            .any(|(db, di)| dom[bi].contains(db) && (*db != bi || *di < ii || *di == usize::MAX));
        if !dominated {
            return Err(err(
                format!("use of %{id} not dominated by definition"),
                span,
            ));
        }
        Ok(())
    };
    let mut has_output = false;
    for (bi, b) in f.blocks.iter().enumerate() {
        for (ii, ins) in b.instrs.iter().enumerate() {
            let dest_ty = match ins.dest {
                Some(d) => Some(ty_of(d, ins.span)?),
                None => None,
            };
            let instr_ty: Option<Ty> = match &ins.kind {
                InstrKind::Const(v) => Some(v.ty()),
                InstrKind::Copy(src) => {
                    check_use(*src, bi, ii, ins.span)?;
                    Some(ty_of(*src, ins.span)?)
                }
                InstrKind::Unary { op, expr } => {
                    check_use(*expr, bi, ii, ins.span)?;
                    let t = ty_of(*expr, ins.span)?;
                    let want = if *op == "!" { Ty::Bool } else { Ty::Int };
                    if t != want {
                        return Err(err("unary operand type mismatch", ins.span));
                    }
                    Some(want)
                }
                InstrKind::Binary { op, left, right } => {
                    check_use(*left, bi, ii, ins.span)?;
                    check_use(*right, bi, ii, ins.span)?;
                    let (l, r) = (ty_of(*left, ins.span)?, ty_of(*right, ins.span)?);
                    if l != r {
                        return Err(err("binary operand type mismatch", ins.span));
                    }
                    Some(match *op {
                        "&&" | "||" => {
                            if l != Ty::Bool {
                                return Err(err("logic operand not Bool", ins.span));
                            }
                            Ty::Bool
                        }
                        "==" | "!=" => {
                            if l == Ty::Unit {
                                return Err(err("Unit compared", ins.span));
                            }
                            Ty::Bool
                        }
                        "+" if l == Ty::String => Ty::String,
                        "<" | ">" | "<=" | ">=" => {
                            if l != Ty::Int {
                                return Err(err("comparison operand not Int", ins.span));
                            }
                            Ty::Bool
                        }
                        "+" | "-" | "*" | "/" | "%" => {
                            if l != Ty::Int {
                                return Err(err("arithmetic operand not Int", ins.span));
                            }
                            Ty::Int
                        }
                        _ => return Err(err(format!("unknown binary op {op}"), ins.span)),
                    })
                }
                InstrKind::Call { name, args } => {
                    for a in args {
                        check_use(*a, bi, ii, ins.span)?;
                    }
                    let (params, result, eff) = sigs
                        .get(name.as_str())
                        .ok_or_else(|| err(format!("call to unknown function {name}"), ins.span))?;
                    if args.len() != params.len()
                        || args
                            .iter()
                            .zip(params)
                            .any(|(a, t)| ty_of(*a, ins.span).ok() != Some(*t))
                    {
                        return Err(err(format!("call argument mismatch for {name}"), ins.span));
                    }
                    if eff.contains("output") {
                        has_output = true;
                    }
                    Some(*result)
                }
                InstrKind::Print(a) => {
                    check_use(*a, bi, ii, ins.span)?;
                    if ty_of(*a, ins.span)? == Ty::Unit {
                        return Err(err("print of Unit", ins.span));
                    }
                    has_output = true;
                    None
                }
            };
            match (dest_ty, instr_ty) {
                (Some(d), Some(t)) if d != t => return Err(err("dest type mismatch", ins.span)),
                (None, Some(_)) => return Err(err("value instruction without dest", ins.span)),
                (Some(_), None) => return Err(err("void instruction with dest", ins.span)),
                _ => {}
            }
        }
        match b.term.as_ref().unwrap() {
            Terminator::Goto(t) => {
                if *t >= n {
                    return Err(err("goto target out of range", b.span));
                }
            }
            Terminator::Branch { cond, yes, no } => {
                check_use(*cond, bi, usize::MAX, b.span)?;
                if ty_of(*cond, b.span)? != Ty::Bool {
                    return Err(err("branch cond not Bool", b.span));
                }
                if *yes >= n || *no >= n {
                    return Err(err("branch target out of range", b.span));
                }
            }
            Terminator::Return(v) => match (v, f.result) {
                (None, Ty::Unit) => {}
                (Some(id), t) => {
                    check_use(*id, bi, usize::MAX, b.span)?;
                    if ty_of(*id, b.span)? != t {
                        return Err(err("return type mismatch", b.span));
                    }
                }
                _ => return Err(err("return value mismatch", b.span)),
            },
            Terminator::Unreachable => {}
        }
    }
    // EFF-01: declared effects must cover observed output effect.
    if has_output && !f.effects.contains("output") {
        return Err(err("function has output effect not in summary", f.span));
    }
    let _ = p;
    Ok(())
}
