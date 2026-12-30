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
    if p.functions.len() > 10_000 {
        return Err(err("function count exceeds IR limit", Span::default()));
    }
    // Declaration validation for hand-built/deserialized MIR (mirrors
    // HIR source checks): duplicate names/fields/variants, arity caps,
    // Unit fields/payloads, out-of-range Record/Enum ids, and direct
    // or indirect self-referential declarations (print recursion).
    {
        if p.structs.len() + p.enums.len() > 1_000 {
            return Err(err(
                "type declaration count exceeds IR limit",
                Span::default(),
            ));
        }
        let mut names = HashSet::new();
        let ty_ok = |t: Ty| match t {
            Ty::Record(id) => (id as usize) < p.structs.len(),
            Ty::Enum(id) => (id as usize) < p.enums.len(),
            Ty::ArrayInt(0) | Ty::ArrayString(0) => false,
            _ => true,
        };
        for d in &p.structs {
            if d.name.is_empty() || !names.insert(d.name.as_str()) {
                return Err(err("duplicate or empty type declaration", d.span));
            }
            if d.fields.is_empty() || d.fields.len() > 64 {
                return Err(err("record must have 1..=64 fields", d.span));
            }
            let mut seen = HashSet::new();
            for (f, ty, span) in &d.fields {
                if !seen.insert(f.as_str()) || *ty == Ty::Unit || !ty_ok(*ty) {
                    return Err(err("invalid record field declaration", *span));
                }
            }
        }
        for d in &p.enums {
            if d.name.is_empty() || !names.insert(d.name.as_str()) {
                return Err(err("duplicate or empty type declaration", d.span));
            }
            if d.variants.is_empty() || d.variants.len() > 256 {
                return Err(err("enum must have 1..=256 variants", d.span));
            }
            let mut seen = HashSet::new();
            for (v, payload, span) in &d.variants {
                if !seen.insert(v.as_str())
                    || *payload == Some(Ty::Unit)
                    || payload.map(|t| !ty_ok(t)).unwrap_or(false)
                {
                    return Err(err("invalid enum variant declaration", *span));
                }
            }
        }
        // Cycle check over declaration graph (records + enum payloads).
        let n = p.structs.len() + p.enums.len();
        let edges = |i: usize| -> Vec<usize> {
            let tys: Vec<Ty> = if i < p.structs.len() {
                p.structs[i].fields.iter().map(|f| f.1).collect()
            } else {
                p.enums[i - p.structs.len()]
                    .variants
                    .iter()
                    .filter_map(|v| v.1)
                    .collect()
            };
            tys.iter()
                .filter_map(|t| match t {
                    Ty::Record(id) => Some(*id as usize),
                    Ty::Enum(id) => Some(p.structs.len() + *id as usize),
                    _ => None,
                })
                .collect()
        };
        let mut state = vec![0u8; n]; // 0 unvisited 1 in-stack 2 done
        fn dfs(i: usize, state: &mut [u8], edges: &dyn Fn(usize) -> Vec<usize>) -> bool {
            state[i] = 1;
            for j in edges(i) {
                if state[j] == 1 || (state[j] == 0 && dfs(j, state, edges)) {
                    return true;
                }
            }
            state[i] = 2;
            false
        }
        for i in 0..n {
            if state[i] == 0 && dfs(i, &mut state, &edges) {
                return Err(err("self-referential type declaration", Span::default()));
            }
        }
    }
    // Entry point: exactly fn main() -> Unit (frozen 0.1 semantics).
    let main = p
        .functions
        .iter()
        .find(|f| f.name == "main")
        .ok_or_else(|| err("missing main", Span::default()))?;
    if !main.params.is_empty() || main.result != Ty::Unit {
        return Err(err("main must have signature fn main() -> Unit", main.span));
    }
    for f in &p.functions {
        if f.name.is_empty() || f.name == "print" {
            return Err(err(format!("invalid function name {}", f.name), f.span));
        }
        if f.effects.iter().any(|e| {
            !matches!(
                *e,
                "output" | "input" | "filesystem" | "environment" | "allocation" | "mutation"
            )
        }) {
            return Err(err("unknown effect in summary", f.span));
        }
        if f.locals.len() > 1_000_000 || f.blocks.len() > 1_000_000 {
            return Err(err("IR size exceeds limit", f.span));
        }
        if f.blocks.iter().map(|b| b.instrs.len()).sum::<usize>() > 4_000_000 {
            return Err(err("IR instruction count exceeds limit", f.span));
        }
        // Params: distinct, non-Unit, exactly the locals flagged param.
        let mut seen = HashSet::new();
        for &param in &f.params {
            if !seen.insert(param) {
                return Err(err("duplicate param local", f.span));
            }
            let l = f
                .locals
                .get(param)
                .ok_or_else(|| err("param local out of range", f.span))?;
            if l.ty == Ty::Unit {
                return Err(err("Unit parameter in IR", f.span));
            }
            if l.mutable || l.temp {
                return Err(err("param local marked mutable/temp", f.span));
            }
        }
        for c in &f.contracts {
            if !matches!(c.kind, "requires" | "ensures")
                || c.ty != Ty::Bool
                || c.enforcement != "runtime-checked"
                || c.expr.is_empty()
            {
                return Err(err("invalid contract obligation in IR", c.span));
            }
        }
        for l in &f.locals {
            if matches!(l.ty, Ty::ArrayInt(0) | Ty::ArrayString(0)) {
                return Err(err("fixed array length must be positive", f.span));
            }
        }
        for (i, l) in f.locals.iter().enumerate() {
            if l.param && !seen.contains(&i) {
                return Err(err("local flagged param but not in params", f.span));
            }
            if l.temp && l.param {
                return Err(err("local both param and temp", f.span));
            }
        }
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
    // B4: terminator targets validated in ALL blocks, reachable or not;
    // malformed unreachable CFG must not reach codegen/interp.
    for b in &f.blocks {
        if let Some(t) = &b.term {
            for s in successors(t) {
                if s >= n {
                    return Err(err("block target out of range", b.span));
                }
            }
            if let Terminator::Branch { cond, .. } = t {
                match f.locals.get(*cond) {
                    Some(l) if l.ty == Ty::Bool => {}
                    _ => return Err(err("branch condition not Bool local", b.span)),
                }
            }
            if let Terminator::Return(Some(v)) = t {
                match f.locals.get(*v) {
                    Some(l) if l.ty == f.result => {}
                    _ => return Err(err("return local type mismatch", b.span)),
                }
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
    // Bounded dominator analysis: Cooper et al. iterative idom over
    // reverse postorder. O(n * iterations) with hard iteration cap;
    // dominance queries via idom-tree entry/exit intervals, O(1) each.
    // (Previous HashSet bitsets were O(n^2) memory on adversarial CFG.)
    let mut postorder: Vec<usize> = Vec::new();
    {
        let mut visited = vec![false; n];
        let mut stack: Vec<(usize, bool)> = vec![(0, false)];
        while let Some((b, done)) = stack.pop() {
            if done {
                postorder.push(b);
                continue;
            }
            if visited[b] {
                continue;
            }
            visited[b] = true;
            stack.push((b, true));
            if let Some(t) = &f.blocks[b].term {
                for succ in successors(t) {
                    if succ < n && reachable[succ] && !visited[succ] {
                        stack.push((succ, false));
                    }
                }
            }
        }
    }
    let mut rpo_index = vec![usize::MAX; n];
    for (i, &b) in postorder.iter().rev().enumerate() {
        rpo_index[b] = i;
    }
    let mut idom: Vec<Option<usize>> = vec![None; n];
    idom[0] = Some(0);
    fn intersect(mut a: usize, mut b: usize, idom: &[Option<usize>], rpo: &[usize]) -> usize {
        while a != b {
            while rpo[a] > rpo[b] {
                a = idom[a].unwrap();
            }
            while rpo[b] > rpo[a] {
                b = idom[b].unwrap();
            }
        }
        a
    }
    let mut changed = true;
    let mut iterations = 0usize;
    while changed {
        changed = false;
        iterations += 1;
        if iterations > n + 2 {
            return Err(err(
                "dominator analysis did not converge within bound",
                f.span,
            ));
        }
        for &b in postorder.iter().rev() {
            if b == 0 {
                continue;
            }
            let mut new_idom: Option<usize> = None;
            for &pr in &preds[b] {
                if reachable[pr] && idom[pr].is_some() {
                    new_idom = Some(match new_idom {
                        None => pr,
                        Some(cur) => intersect(pr, cur, &idom, &rpo_index),
                    });
                }
            }
            if new_idom.is_some() && idom[b] != new_idom {
                idom[b] = new_idom;
                changed = true;
            }
        }
    }
    // Idom-tree intervals for O(1) dominance.
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); n];
    for b in 1..n {
        if reachable[b] {
            if let Some(d) = idom[b] {
                children[d].push(b);
            }
        }
    }
    let (mut tin, mut tout) = (vec![0usize; n], vec![0usize; n]);
    {
        let mut timer = 0usize;
        let mut stack: Vec<(usize, bool)> = vec![(0, false)];
        while let Some((b, done)) = stack.pop() {
            if done {
                tout[b] = timer;
                timer += 1;
                continue;
            }
            tin[b] = timer;
            timer += 1;
            stack.push((b, true));
            for &c in children[b].iter().rev() {
                stack.push((c, false));
            }
        }
    }
    let dominates = |a: usize, b: usize| tin[a] <= tin[b] && tout[b] <= tout[a];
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
    for (id, ds) in &defs {
        let l = &f.locals[*id];
        if !l.mutable && !l.param && ds.len() > 1 {
            return Err(err(
                format!("immutable local %{id} assigned more than once"),
                f.span,
            ));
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
            // B4: unreachable blocks get no dominance free pass. A use
            // there must be a param or defined earlier in the same block;
            // otherwise malformed MIR could reach codegen with an
            // undefined local.
            let ok = f.params.contains(&id)
                || defs
                    .get(&id)
                    .map(|ds| ds.iter().any(|(db, di)| *db == bi && *di < ii))
                    .unwrap_or(false);
            if !ok {
                return Err(err(
                    format!("use of undefined local %{id} in unreachable block"),
                    span,
                ));
            }
            return Ok(());
        }
        let ds = defs
            .get(&id)
            .ok_or_else(|| err(format!("use of undefined local %{id}"), span))?;
        let dominated = ds
            .iter()
            .any(|(db, di)| dominates(*db, bi) && (*db != bi || *di < ii || *di == usize::MAX));
        if !dominated {
            return Err(err(
                format!("use of %{id} not dominated by definition"),
                span,
            ));
        }
        Ok(())
    };
    // B2 known-length analysis: a List temp's length is known only if
    // constructed by list_int/list_string (0) then push_* in program
    // order, or copied from a known-length temp. Any other builtin
    // taking the list as an argument invalidates knowledge (mutation
    // or escape), except read-only index/len/contains.
    let mut known_len: HashMap<usize, usize> = HashMap::new();
    // (block, instr) of Array constructions whose length is proven at
    // that program point; later pushes through an alias cannot
    // retroactively change the snapshot.
    let mut array_len_ok: std::collections::HashSet<(usize, usize)> =
        std::collections::HashSet::new();
    for (bi, b) in f.blocks.iter().enumerate() {
        for (ii, ins) in b.instrs.iter().enumerate() {
            match &ins.kind {
                InstrKind::Builtin { name, args } => {
                    if name == "list_int" || name == "list_string" {
                        if let Some(d) = ins.dest {
                            known_len.insert(d, 0);
                        }
                    } else if name.starts_with("push_") {
                        if let Some(a) = args.first() {
                            if let Some(v) = known_len.get_mut(a) {
                                *v += 1;
                            }
                        }
                    } else if !(name.starts_with("index_") && !name.starts_with("index_set")
                        || name.starts_with("len_")
                        || name.starts_with("contains_"))
                    {
                        for a in args {
                            known_len.remove(a);
                        }
                    }
                }
                InstrKind::Copy(src) => {
                    if let (Some(d), Some(v)) = (ins.dest, known_len.get(src).copied()) {
                        known_len.insert(d, v);
                        let dest_n = match f.locals.get(d).map(|l| l.ty) {
                            Some(Ty::ArrayInt(n)) | Some(Ty::ArrayString(n)) => Some(n as usize),
                            _ => None,
                        };
                        if dest_n == Some(v) {
                            array_len_ok.insert((bi, ii));
                        }
                    }
                }
                _ => {}
            }
        }
    }
    let mut has_output = false;
    for (bi, b) in f.blocks.iter().enumerate() {
        for (ii, ins) in b.instrs.iter().enumerate() {
            let dest_ty = match ins.dest {
                Some(d) => Some(ty_of(d, ins.span)?),
                None => None,
            };
            let instr_ty: Option<Ty> = match &ins.kind {
                InstrKind::Const(v) => {
                    // B3: heap constants alias across executions in interp
                    // and are rejected by codegen; verifier is the barrier.
                    if !matches!(
                        v,
                        crate::syntax::Value::Int(_)
                            | crate::syntax::Value::UInt(_)
                            | crate::syntax::Value::Float(_)
                            | crate::syntax::Value::Bool(_)
                            | crate::syntax::Value::String(_)
                            | crate::syntax::Value::Unit
                    ) {
                        return Err(err("heap constant in MIR", ins.span));
                    }
                    Some(v.ty())
                }
                InstrKind::Copy(src) => {
                    check_use(*src, bi, ii, ins.span)?;
                    Some(ty_of(*src, ins.span)?)
                }
                InstrKind::Unary { op, expr } => {
                    check_use(*expr, bi, ii, ins.span)?;
                    let t = ty_of(*expr, ins.span)?;
                    let want = match (*op, t) {
                        ("!", Ty::Bool) => Ty::Bool,
                        ("-", Ty::Int) => Ty::Int,
                        ("-", Ty::Float) => Ty::Float,
                        _ => {
                            return Err(err(
                                format!("unknown unary op {op} for {}", t.name()),
                                ins.span,
                            ))
                        }
                    };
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
                            if !matches!(l, Ty::Int | Ty::UInt | Ty::Float | Ty::Bool | Ty::String)
                            {
                                return Err(err("equality operand type unsupported", ins.span));
                            }
                            Ty::Bool
                        }
                        "+" if l == Ty::String => Ty::String,
                        "<" | ">" | "<=" | ">=" => {
                            if !matches!(l, Ty::Int | Ty::UInt | Ty::Float | Ty::String) {
                                return Err(err("comparison operand type unsupported", ins.span));
                            }
                            Ty::Bool
                        }
                        "+" | "-" | "*" | "/" | "%" => {
                            if !matches!(l, Ty::Int | Ty::UInt | Ty::Float)
                                || (*op == "%" && l == Ty::Float)
                            {
                                return Err(err("arithmetic operand type unsupported", ins.span));
                            }
                            l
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
                    // B5: effects are transitive through calls.
                    for e in eff.iter() {
                        if !f.effects.contains(e) {
                            return Err(err(
                                format!(
                                    "function has {e} effect (via call to {name}) not in summary"
                                ),
                                ins.span,
                            ));
                        }
                    }
                    Some(*result)
                }
                InstrKind::Builtin { name, args } => {
                    for a in args {
                        check_use(*a, bi, ii, ins.span)?;
                    }
                    let (params, result, effect) = if let Some(spec) = crate::builtins::lookup(name)
                    {
                        (spec.params.to_vec(), spec.result, spec.effect)
                    } else if let Some(d) =
                        crate::builtins::dynamic_signature(name, &p.structs, &p.enums)
                    {
                        d
                    } else {
                        return Err(err(format!("unknown builtin {name}"), ins.span));
                    };
                    if args.len() != params.len()
                        || args.iter().zip(&params).any(|(a, t)| {
                            let at = ty_of(*a, ins.span).ok();
                            // B2: Array locals are list-backed only for
                            // read-only index/len/contains builtins. Mutating
                            // builtins (push/index_set/...) on Array<T,N>
                            // are rejected so the fixed-length contract
                            // holds for hand-built/deserialized MIR too.
                            let read_only = name.starts_with("index_")
                                && !name.starts_with("index_set")
                                || name.starts_with("len_")
                                || name.starts_with("contains_");
                            !(at == Some(*t)
                                || (read_only
                                    && at.map(|x| matches!(x, Ty::ArrayInt(_))).unwrap_or(false)
                                    && *t == Ty::ListInt)
                                || (read_only
                                    && at
                                        .map(|x| matches!(x, Ty::ArrayString(_)))
                                        .unwrap_or(false)
                                    && *t == Ty::ListString))
                        })
                    {
                        return Err(err(
                            format!("builtin argument mismatch for {name}"),
                            ins.span,
                        ));
                    }
                    if let Some(e) = effect {
                        if !f.effects.contains(e) {
                            return Err(err(
                                format!("function has {e} effect not in summary"),
                                ins.span,
                            ));
                        }
                    }
                    Some(result)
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
            // B2: Array dest may only be constructed via Copy from a
            // list temp of proven exact length N (literal construction),
            // or Copy from an Array of the same N (exact type match,
            // handled by d == t). Empty-list construction of Array<T,N>
            // (N > 0) and unknown-length lists are rejected; an Array
            // value may never be retyped as a mutable List dest.
            let array_construct =
                matches!(&ins.kind, InstrKind::Copy(_)) && array_len_ok.contains(&(bi, ii));
            match (dest_ty, instr_ty) {
                (Some(d), Some(t))
                    if d != t
                        && !(array_construct
                            && matches!(d, Ty::ArrayInt(_))
                            && t == Ty::ListInt)
                        && !(array_construct
                            && matches!(d, Ty::ArrayString(_))
                            && t == Ty::ListString) =>
                {
                    return Err(err("dest type mismatch", ins.span))
                }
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
