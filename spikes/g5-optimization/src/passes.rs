//! Semantics-preserving experimental optimization passes inspired by
//! established compiler techniques and Blood's homing pass (`H1`–`H7`).
//!
//! Every pass preserves checked traps, observable output, and drop order.

use crate::ir::{AllocKind, Instr, Op, OptFn, OptProgram, Term};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, Default)]
pub struct PassStats {
    pub constants_folded: usize,
    pub dead_removed: usize,
    pub hoisted_invariant: usize,
    pub inlined_calls: usize,
    pub stack_promoted: usize,
    pub sroa_eliminated: usize,
    pub copies_elided: usize,
    pub bounds_checks_elided: usize,
}

/// Runs the full experimental pass pipeline and reports transformation counts.
pub fn run_all(prog: &mut OptProgram) -> PassStats {
    let mut stats = PassStats::default();
    stats.inlined_calls += inline_small_calls(prog);
    for f in &mut prog.fns {
        stats.constants_folded += const_prop_fold(f);
        stats.stack_promoted += escape_and_stack_promote(f);
        stats.sroa_eliminated += sroa_pairs(f);
        stats.copies_elided += homing_copy_elision(f);
        stats.bounds_checks_elided += bounds_check_elim(f);
        stats.hoisted_invariant += licm_pure_consts(f);
        stats.dead_removed += dce(f);
    }
    stats
}

/// 1. Checked constant propagation & folding (never folds overflowing ops!).
pub fn const_prop_fold(f: &mut OptFn) -> usize {
    let mut folded = 0;
    let mut consts: HashMap<usize, i64> = HashMap::new();
    for b in &mut f.blocks {
        for ins in &mut b.instrs {
            match ins.op {
                Op::ConstInt(v) => {
                    if let Some(d) = ins.dest {
                        consts.insert(d, v);
                    }
                }
                Op::Copy(s) => {
                    if let (Some(d), Some(&v)) = (ins.dest, consts.get(&s)) {
                        ins.op = Op::ConstInt(v);
                        consts.insert(d, v);
                        folded += 1;
                    }
                }
                Op::CheckedAdd(a, b) => {
                    if let (Some(&va), Some(&vb)) = (consts.get(&a), consts.get(&b)) {
                        if let Some(sum) = va.checked_add(vb) {
                            ins.op = Op::ConstInt(sum);
                            if let Some(d) = ins.dest {
                                consts.insert(d, sum);
                            }
                            folded += 1;
                        }
                    }
                }
                Op::CheckedSub(a, b) => {
                    if let (Some(&va), Some(&vb)) = (consts.get(&a), consts.get(&b)) {
                        if let Some(diff) = va.checked_sub(vb) {
                            ins.op = Op::ConstInt(diff);
                            if let Some(d) = ins.dest {
                                consts.insert(d, diff);
                            }
                            folded += 1;
                        }
                    }
                }
                Op::CheckedMul(a, b) => {
                    if let (Some(&va), Some(&vb)) = (consts.get(&a), consts.get(&b)) {
                        if let Some(prod) = va.checked_mul(vb) {
                            ins.op = Op::ConstInt(prod);
                            if let Some(d) = ins.dest {
                                consts.insert(d, prod);
                            }
                            folded += 1;
                        }
                    }
                }
                _ => {}
            }
        }
    }
    folded
}

/// 2. Escape analysis & stack promotion for `AllocPair { kind: Heap }`.
pub fn escape_and_stack_promote(f: &mut OptFn) -> usize {
    let mut escaping: HashSet<usize> = HashSet::new();
    for b in &f.blocks {
        for ins in &b.instrs {
            match &ins.op {
                Op::Call { args, .. } => escaping.extend(args.iter().copied()),
                Op::Print(v) => {
                    escaping.insert(*v);
                }
                Op::Copy(s) => {
                    escaping.insert(*s);
                }
                Op::StoreDest { src, .. } => {
                    escaping.insert(*src);
                }
                _ => {}
            }
        }
        if let Term::Return(Some(v)) = b.term {
            escaping.insert(v);
        }
    }
    let mut promoted = 0;
    for b in &mut f.blocks {
        for ins in &mut b.instrs {
            if let (Some(d), Op::AllocPair { kind, .. }) = (ins.dest, &mut ins.op) {
                if *kind == AllocKind::Heap && !escaping.contains(&d) {
                    *kind = AllocKind::Stack;
                    promoted += 1;
                }
            }
        }
    }
    promoted
}

/// 3. Scalar replacement of aggregates (SROA) for non-escaping single-block pairs.
pub fn sroa_pairs(f: &mut OptFn) -> usize {
    let mut count = 0;
    for b in &mut f.blocks {
        let mut fields: HashMap<usize, (usize, usize)> = HashMap::new();
        for ins in &mut b.instrs {
            if let (Some(d), Op::AllocPair { kind: AllocKind::Stack, f0, f1 }) = (ins.dest, &mut ins.op) {
                fields.insert(d, (*f0, *f1));
                ins.op = Op::AllocPair {
                    kind: AllocKind::ScalarReplaced,
                    f0: *f0,
                    f1: *f1,
                };
                count += 1;
            } else if let Op::LoadField { base, field } = ins.op {
                if let Some(&(f0, f1)) = fields.get(&base) {
                    ins.op = Op::Copy(if field == 0 { f0 } else { f1 });
                }
            }
        }
    }
    count
}

/// 4. Blood-inspired H2/H6 homing copy elision (direct destination construction).
pub fn homing_copy_elision(f: &mut OptFn) -> usize {
    let mut elided = 0;
    for b in &mut f.blocks {
        let mut i = 0;
        while i + 1 < b.instrs.len() {
            let next_is_copy_of_cur = match (b.instrs[i].dest, &b.instrs[i + 1].op) {
                (Some(cur_d), Op::Copy(src)) if *src == cur_d => true,
                _ => false,
            };
            if next_is_copy_of_cur {
                let target_dest = b.instrs[i + 1].dest;
                b.instrs[i].dest = target_dest;
                b.instrs.remove(i + 1);
                elided += 1;
                continue;
            }
            i += 1;
        }
    }
    elided
}

/// 5. Proven redundant bounds-check elimination using constant interval facts.
pub fn bounds_check_elim(f: &mut OptFn) -> usize {
    let mut consts: HashMap<usize, i64> = HashMap::new();
    let mut elided = 0;
    for b in &mut f.blocks {
        for ins in &mut b.instrs {
            if let (Some(d), Op::ConstInt(v)) = (ins.dest, &ins.op) {
                consts.insert(d, *v);
            } else if let Op::BoundsCheck { index, len } = ins.op {
                if let Some(&idx_val) = consts.get(&index) {
                    if idx_val >= 0 && idx_val < len {
                        ins.op = Op::BoundsCheckElided { index, len };
                        elided += 1;
                    }
                }
            }
        }
    }
    elided
}

/// 6. Loop-invariant code motion for pure non-trapping constants from single-block loops.
pub fn licm_pure_consts(f: &mut OptFn) -> usize {
    if f.blocks.len() < 2 {
        return 0;
    }
    let mut hoisted = 0;
    let mut to_hoist: Vec<Instr> = Vec::new();
    for bi in 1..f.blocks.len() {
        let is_self_loop = matches!(
            f.blocks[bi].term,
            Term::Branch { yes, no, .. } if yes == bi || no == bi
        );
        if !is_self_loop {
            continue;
        }
        let mut kept = Vec::new();
        for ins in f.blocks[bi].instrs.drain(..) {
            if matches!(ins.op, Op::ConstInt(_) | Op::ConstBool(_)) {
                to_hoist.push(ins);
                hoisted += 1;
            } else {
                kept.push(ins);
            }
        }
        f.blocks[bi].instrs = kept;
    }
    if !to_hoist.is_empty() {
        f.blocks[0].instrs.extend(to_hoist);
    }
    hoisted
}

/// 7. Small-function inlining (single-block, trap-free return-constant helpers).
pub fn inline_small_calls(prog: &mut OptProgram) -> usize {
    let mut simple_consts: HashMap<String, i64> = HashMap::new();
    for f in &prog.fns {
        if f.params.is_empty() && f.blocks.len() == 1 {
            let b = &f.blocks[0];
            if b.instrs.len() == 1 {
                if let (Some(d), Op::ConstInt(v), Term::Return(Some(r))) =
                    (b.instrs[0].dest, &b.instrs[0].op, &b.term)
                {
                    if *r == d {
                        simple_consts.insert(f.name.clone(), *v);
                    }
                }
            }
        }
    }
    let mut inlined = 0;
    for f in &mut prog.fns {
        for b in &mut f.blocks {
            for ins in &mut b.instrs {
                if let Op::Call { callee, args } = &ins.op {
                    if args.is_empty() {
                        if let Some(&val) = simple_consts.get(callee) {
                            ins.op = Op::ConstInt(val);
                            inlined += 1;
                        }
                    }
                }
            }
        }
    }
    inlined
}

/// 8. Dead-code elimination (strictly preserves Print, traps, Drops, Calls).
pub fn dce(f: &mut OptFn) -> usize {
    let mut used: HashSet<usize> = HashSet::new();
    for b in &f.blocks {
        for ins in &b.instrs {
            match &ins.op {
                Op::Copy(a) | Op::Print(a) | Op::Drop(a) => {
                    used.insert(*a);
                }
                Op::CheckedAdd(a, c)
                | Op::CheckedSub(a, c)
                | Op::CheckedMul(a, c)
                | Op::CheckedDiv(a, c) => {
                    used.insert(*a);
                    used.insert(*c);
                }
                Op::AllocPair { f0, f1, .. } => {
                    used.insert(*f0);
                    used.insert(*f1);
                }
                Op::LoadField { base, .. } => {
                    used.insert(*base);
                }
                Op::StoreDest { src, .. } => {
                    used.insert(*src);
                }
                Op::BoundsCheck { index, .. } | Op::BoundsCheckElided { index, .. } => {
                    used.insert(*index);
                }
                Op::Call { args, .. } => used.extend(args.iter().copied()),
                Op::ConstInt(_) | Op::ConstBool(_) => {}
            }
        }
        match b.term {
            Term::Branch { cond, .. } => {
                used.insert(cond);
            }
            Term::Return(Some(v)) => {
                used.insert(v);
            }
            _ => {}
        }
    }
    let mut removed = 0;
    for b in &mut f.blocks {
        let before = b.instrs.len();
        b.instrs.retain(|ins| match (&ins.op, ins.dest) {
            (Op::ConstInt(_) | Op::ConstBool(_) | Op::Copy(_), Some(d)) => used.contains(&d),
            (Op::AllocPair { kind: AllocKind::ScalarReplaced, .. }, Some(d)) => used.contains(&d),
            _ => true, // Preserve side effects, traps, calls, drops, prints!
        });
        removed += before - b.instrs.len();
    }
    removed
}
