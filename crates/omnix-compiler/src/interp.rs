//! MIR interpreter for differential execution vs Python oracle (not native).
//!
//! Execution-step semantics (QA-D10, docs/G4-D10.md): one step is
//! charged, before the charged action, for (a) entry into a user
//! function call including main (call-depth check first, limit 64),
//! and (b) entry into a loop-header block, i.e. each while-condition
//! evaluation including the final false one and each for-iteration
//! test including the final exhaustion test. Instructions,
//! terminators, builtins and print charge nothing. The Python oracle
//! charges the identical source-level events, so stdout before an
//! OMX-LIMIT-007 trap is identical in both engines for every budget;
//! exceeding the budget traps with output-so-far preserved. A loop
//! header is a block that is the target of an edge from a block it
//! dominates (back edge); break edges target the loop exit, which
//! does not dominate the loop body, so they charge nothing. This is
//! a development safeguard, not a sandbox.
use crate::diagnostics::{Diagnostic, Limits, Result, Span};
use crate::mir::{InstrKind, MirProgram, Terminator};
use crate::syntax::{format_float, Value};
use std::cell::RefCell;
use std::rc::Rc;

fn err(code: &'static str, msg: &str, span: Span) -> Diagnostic {
    Diagnostic::new(code, msg, span)
}

pub struct Interpreter<'a> {
    prog: &'a MirProgram,
    pub output: Vec<String>,
    steps: u64,
    alloc_bytes: u64,
    depth: usize,
    limits: Limits,
    pub args: Vec<Option<String>>,
    /// Per function (parallel to `prog.functions`), per block: is this
    /// block a loop header whose entry charges one step?
    headers: Vec<Vec<bool>>,
}
impl<'a> Interpreter<'a> {
    pub fn new(prog: &'a MirProgram, steps: u64, limits: Limits) -> Result<Self> {
        if steps == 0 {
            return Err(err(
                "OMX-LIMIT-000",
                "steps must be a positive integer",
                Span::default(),
            ));
        }
        Ok(Self {
            prog,
            output: Vec::new(),
            steps,
            alloc_bytes: 0,
            depth: 0,
            limits,
            args: Vec::new(),
            headers: prog.functions.iter().map(loop_headers).collect(),
        })
    }
    fn tick(&mut self, span: Span) -> Result<()> {
        if self.steps == 0 {
            return Err(err("OMX-LIMIT-007", "execution step limit exceeded", span));
        }
        self.steps -= 1;
        Ok(())
    }
    pub fn run_main(&mut self) -> Result<()> {
        self.call("main", Vec::new(), Span::default())?;
        Ok(())
    }
    fn call(&mut self, name: &str, args: Vec<Value>, span: Span) -> Result<Value> {
        let idx = self
            .prog
            .functions
            .iter()
            .position(|f| f.name == name)
            .ok_or_else(|| err("OMX-RUNTIME-003", "unknown function", span))?;
        // Malformed MIR (bypassing the verifier) traps instead of
        // silently truncating arguments or accepting a wrong-length
        // list where an Array<T,N> parameter is declared.
        let mut params: Vec<crate::syntax::Ty> = Vec::new();
        for i in &self.prog.functions[idx].params {
            params.push(
                self.prog.functions[idx]
                    .locals
                    .get(*i)
                    .map(|l| l.ty)
                    .ok_or_else(|| err("OMX-RUNTIME-003", "param local out of range", span))?,
            );
        }
        if args.len() != params.len() || args.iter().zip(&params).any(|(v, t)| !array_len_ok(v, *t))
        {
            return Err(err("OMX-RUNTIME-003", "call argument mismatch", span));
        }
        if self.depth >= 64 {
            return Err(err("OMX-LIMIT-007", "call depth limit exceeded", span));
        }
        self.tick(span)?;
        self.depth += 1;
        let r = self.exec(idx, args);
        self.depth -= 1;
        r
    }
    fn exec(&mut self, idx: usize, args: Vec<Value>) -> Result<Value> {
        let f: &'a crate::mir::MirFunction = &self.prog.functions[idx];
        let mut locals: Vec<Option<Value>> = vec![None; f.locals.len()];
        for (id, v) in f.params.iter().zip(args) {
            locals[*id] = Some(v);
        }
        let mut bi = 0usize;
        loop {
            let Some(block) = f.blocks.get(bi) else {
                return Err(err("OMX-RUNTIME-003", "block out of range", f.span));
            };
            if self.headers[idx][bi] {
                self.tick(block.span)?;
            }
            for ins in &block.instrs {
                let get = |locals: &Vec<Option<Value>>, id: usize| -> Result<Value> {
                    locals.get(id).cloned().flatten().ok_or_else(|| {
                        err("OMX-RUNTIME-003", "use of uninitialized local", ins.span)
                    })
                };
                let value: Option<Value> = match &ins.kind {
                    InstrKind::Const(v) => Some(v.clone()),
                    InstrKind::Copy(src) => Some(get(&locals, *src)?),
                    InstrKind::Print(a) => {
                        let v = get(&locals, *a)?;
                        self.output.push(display(&v));
                        None
                    }
                    InstrKind::Builtin { name, args } => {
                        let mut vals = Vec::new();
                        let mut arg_tys = Vec::new();
                        for a in args {
                            vals.push(get(&locals, *a)?);
                            arg_tys.push(f.locals.get(*a).map(|l| l.ty).ok_or_else(|| {
                                err("OMX-RUNTIME-003", "local out of range", ins.span)
                            })?);
                        }
                        Some(self.builtin(name, vals, &arg_tys, ins.span)?)
                    }
                    InstrKind::Call { name, args } => {
                        let mut vals = Vec::new();
                        for a in args {
                            vals.push(get(&locals, *a)?);
                        }
                        Some(self.call(name, vals, ins.span)?)
                    }
                    InstrKind::Unary { op, expr } => {
                        let v = get(&locals, *expr)?;
                        Some(match (op, v) {
                            (&"!", Value::Bool(b)) => Value::Bool(!b),
                            (&"-", Value::Int(i)) => {
                                Value::Int(i.checked_neg().ok_or_else(|| {
                                    err("OMX-RUNTIME-001", "integer overflow", ins.span)
                                })?)
                            }
                            (&"-", Value::Float(v)) => Value::Float(-v),
                            _ => return Err(err("OMX-RUNTIME-003", "unary type error", ins.span)),
                        })
                    }
                    InstrKind::Binary { op, left, right } => {
                        let l = get(&locals, *left)?;
                        let r = get(&locals, *right)?;
                        Some(binary(op, l, r, ins.span, &self.limits)?)
                    }
                };
                if let (Some(d), Some(v)) = (ins.dest, value) {
                    locals[d] = Some(v);
                }
            }
            let Some(term) = block.term.as_ref() else {
                return Err(err("OMX-RUNTIME-003", "missing terminator", block.span));
            };
            match term {
                Terminator::Goto(t) => bi = *t,
                Terminator::Branch { cond, yes, no } => {
                    match locals.get(*cond).cloned().flatten() {
                        Some(Value::Bool(true)) => bi = *yes,
                        Some(Value::Bool(false)) => bi = *no,
                        _ => {
                            return Err(err("OMX-RUNTIME-003", "branch cond not Bool", block.span))
                        }
                    }
                }
                Terminator::Return(v) => {
                    let value = match v {
                        Some(id) => locals.get(*id).cloned().flatten().unwrap_or(Value::Unit),
                        None => Value::Unit,
                    };
                    if !array_len_ok(&value, f.result) {
                        return Err(err(
                            "OMX-RUNTIME-003",
                            "return value length mismatch for Array result",
                            block.span,
                        ));
                    }
                    return Ok(value);
                }
                Terminator::Unreachable => {
                    return Err(err(
                        "OMX-RUNTIME-003",
                        "unreachable block executed",
                        block.span,
                    ))
                }
            }
        }
    }
}

/// Loop headers of one function: blocks targeted by an edge from a
/// block they dominate (a back edge). Source lowering creates exactly
/// one such header per while/for loop; if/match/short-circuit merges
/// and loop exits do not dominate their predecessors, so they are not
/// headers. Dominators use the Cooper et al. iterative algorithm over
/// reverse postorder (O(blocks) memory); unreachable blocks are never
/// headers and their edges are ignored.
fn loop_headers(f: &crate::mir::MirFunction) -> Vec<bool> {
    let n = f.blocks.len();
    let mut headers = vec![false; n];
    if n == 0 {
        return headers;
    }
    let succs: Vec<Vec<usize>> = f
        .blocks
        .iter()
        .map(|b| {
            let mut v = Vec::new();
            match &b.term {
                Some(Terminator::Goto(t)) if *t < n => v.push(*t),
                Some(Terminator::Branch { yes, no, .. }) => {
                    if *yes < n {
                        v.push(*yes);
                    }
                    if *no < n && no != yes {
                        v.push(*no);
                    }
                }
                _ => {}
            }
            v
        })
        .collect();
    let mut preds: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (u, ss) in succs.iter().enumerate() {
        for &s in ss {
            preds[s].push(u);
        }
    }
    // Iterative DFS from entry: postorder numbering (root highest).
    let mut po = vec![usize::MAX; n];
    let mut postorder: Vec<usize> = Vec::new();
    let mut stack: Vec<(usize, usize)> = vec![(0, 0)];
    let mut seen = vec![false; n];
    seen[0] = true;
    while let Some(&(u, i)) = stack.last() {
        if i < succs[u].len() {
            let s = succs[u][i];
            stack.last_mut().unwrap().1 += 1;
            if !seen[s] {
                seen[s] = true;
                stack.push((s, 0));
            }
        } else {
            po[u] = postorder.len();
            postorder.push(u);
            stack.pop();
        }
    }
    // Immediate dominators over reachable blocks.
    let mut idom = vec![usize::MAX; n];
    idom[0] = 0;
    let intersect = |mut a: usize, mut b: usize, idom: &[usize]| -> usize {
        while a != b {
            while po[a] < po[b] {
                a = idom[a];
            }
            while po[b] < po[a] {
                b = idom[b];
            }
        }
        a
    };
    let mut changed = true;
    while changed {
        changed = false;
        for &u in postorder.iter().rev() {
            if u == 0 {
                continue;
            }
            let mut new_idom = usize::MAX;
            for &p in &preds[u] {
                if idom[p] != usize::MAX {
                    new_idom = if new_idom == usize::MAX {
                        p
                    } else {
                        intersect(p, new_idom, &idom)
                    };
                }
            }
            if new_idom != usize::MAX && idom[u] != new_idom {
                idom[u] = new_idom;
                changed = true;
            }
        }
    }
    // Dominator-tree entry/exit times for O(1) dominance queries.
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); n];
    for u in 1..n {
        if seen[u] && idom[u] != usize::MAX {
            children[idom[u]].push(u);
        }
    }
    let mut tin = vec![usize::MAX; n];
    let mut tout = vec![usize::MAX; n];
    let mut timer = 0usize;
    let mut stack: Vec<(usize, usize)> = vec![(0, 0)];
    while let Some(&(u, i)) = stack.last() {
        if i == 0 {
            tin[u] = timer;
            timer += 1;
        }
        if i < children[u].len() {
            let c = children[u][i];
            stack.last_mut().unwrap().1 += 1;
            stack.push((c, 0));
        } else {
            tout[u] = timer;
            timer += 1;
            stack.pop();
        }
    }
    for (u, ss) in succs.iter().enumerate() {
        if !seen[u] {
            continue;
        }
        for &h in ss {
            if seen[h] && tin[h] <= tin[u] && tout[u] <= tout[h] {
                headers[h] = true;
            }
        }
    }
    headers
}

pub fn display(v: &Value) -> String {
    match v {
        Value::Int(i) => i.to_string(),
        Value::UInt(i) => i.to_string(),
        Value::Float(f) => format_float(*f),
        Value::Bool(b) => b.to_string(),
        Value::String(s) => s.clone(),
        Value::Unit => String::new(),
        Value::ListInt(l) => format!(
            "[{}]",
            l.borrow()
                .iter()
                .map(|x| x.to_string())
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Value::ListString(l) => format!("[{}]", l.borrow().join(", ")),
        Value::ListFloat(l) => format!(
            "[{}]",
            l.borrow()
                .iter()
                .map(|x| format_float(*x))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Value::ListBool(l) => format!(
            "[{}]",
            l.borrow()
                .iter()
                .map(|x| x.to_string())
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Value::MapStringInt(m) => format!(
            "{{{}}}",
            m.borrow()
                .iter()
                .map(|(k, v)| format!("{k}: {v}"))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Value::MapStringString(m) => format!(
            "{{{}}}",
            m.borrow()
                .iter()
                .map(|(k, v)| format!("{k}: {v}"))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Value::OptionVal(None) => "None".into(),
        Value::OptionVal(Some(x)) => format!("Some({})", display(x)),
        Value::ResultVal(Ok(x)) => format!("Ok({})", display(x)),
        Value::ResultVal(Err(e)) => format!("Err({e})"),
        Value::Record(_, f) => format!(
            "({})",
            f.borrow()
                .iter()
                .map(display)
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Value::EnumVal(_, tag, p) => match p {
            None => format!("Variant{tag}"),
            Some(x) => format!("Variant{tag}({})", display(x)),
        },
    }
}
/// B2-2: when the expected/declared type is Array<T,N>, the backing
/// list value must have exactly N elements.
fn array_len_ok(v: &Value, expected: crate::syntax::Ty) -> bool {
    match (v, expected) {
        (Value::ListInt(l), crate::syntax::Ty::ArrayInt(n)) => l.borrow().len() == n as usize,
        (Value::ListString(l), crate::syntax::Ty::ArrayString(n)) => l.borrow().len() == n as usize,
        (_, crate::syntax::Ty::ArrayInt(_)) | (_, crate::syntax::Ty::ArrayString(_)) => false,
        _ => true,
    }
}
fn as_int(v: &Value, span: Span) -> Result<i64> {
    match v {
        Value::Int(i) => Ok(*i),
        _ => Err(err("OMX-RUNTIME-003", "expected Int", span)),
    }
}
fn as_str(v: &Value, span: Span) -> Result<String> {
    match v {
        Value::String(s) => Ok(s.clone()),
        _ => Err(err("OMX-RUNTIME-003", "expected String", span)),
    }
}
fn opt(v: Option<Value>) -> Value {
    Value::OptionVal(v.map(Box::new))
}
fn res_ok(v: Value) -> Value {
    Value::ResultVal(Ok(Box::new(v)))
}
fn res_err(e: String) -> Value {
    Value::ResultVal(Err(e))
}
impl<'a> Interpreter<'a> {
    fn builtin(
        &mut self,
        name: &str,
        args: Vec<Value>,
        arg_tys: &[crate::syntax::Ty],
        span: Span,
    ) -> Result<Value> {
        // B6/B2-2: malformed MIR traps here instead of silent
        // no-op/default in individual arms: arity, declared argument
        // types (shared arg_compatible predicate, same as verifier)
        // and value types/lengths are checked against the builtin
        // signature before dispatch. An Array<T,N> value is a list of
        // exactly N elements; record/enum array fields therefore work
        // when the declared type is Array and trap on wrong length.
        let params: Option<Vec<crate::syntax::Ty>> =
            if let Some(spec) = crate::builtins::lookup(name) {
                Some(spec.params.to_vec())
            } else {
                crate::builtins::dynamic_signature(name, &self.prog.structs, &self.prog.enums)
                    .map(|d| d.0)
            };
        if let Some(params) = params {
            if args.len() != params.len() || arg_tys.len() != params.len() {
                return Err(err(
                    "OMX-RUNTIME-003",
                    &format!("builtin argument mismatch for {name}"),
                    span,
                ));
            }
            for ((v, declared), expected) in args.iter().zip(arg_tys).zip(&params) {
                let vt = v.ty();
                let value_ok = vt == *expected
                    // Array value (list-backed) for Array parameter, or
                    // Array declared local passed to read-only List param.
                    || (matches!(expected, crate::syntax::Ty::ArrayInt(_))
                        && vt == crate::syntax::Ty::ListInt)
                    || (matches!(expected, crate::syntax::Ty::ArrayString(_))
                        && vt == crate::syntax::Ty::ListString)
                    // None/Err values carry placeholder element type.
                    || (vt.option_elem().is_some() && expected.option_elem().is_some())
                    || (vt.result_elem().is_some() && expected.result_elem().is_some());
                if !crate::builtins::arg_compatible(name, *declared, *expected)
                    || !value_ok
                    || !array_len_ok(v, *expected)
                    || !array_len_ok(v, *declared)
                {
                    return Err(err(
                        "OMX-RUNTIME-003",
                        &format!("builtin argument mismatch for {name}"),
                        span,
                    ));
                }
            }
        } else if !name.starts_with("option_") && !name.starts_with("result_") {
            return Err(err(
                "OMX-RUNTIME-003",
                &format!("unknown builtin {name}"),
                span,
            ));
        }
        // A6: cumulative allocation budget for the interpreter
        // (256 MiB charged on heap-producing builtin results and
        // pushes), so ordinary source cannot exhaust host memory
        // silently; exceeding it is a diagnostic, not an abort.
        let charge: u64 = args.iter().map(value_bytes).sum();
        self.alloc_bytes = self.alloc_bytes.saturating_add(charge / 16 + 64);
        if self.alloc_bytes > 256 * 1024 * 1024 {
            return Err(err("OMX-LIMIT-003", "allocation budget exceeded", span));
        }
        let a = &args;
        let result = match name {
            "assert" => {
                if a[0] != Value::Bool(true) {
                    return Err(err("OMX-CONTRACT-001", "contract assertion failed", span));
                }
                Value::Unit
            }
            "list_int" => Value::ListInt(Rc::new(RefCell::new(vec![]))),
            "list_string" => Value::ListString(Rc::new(RefCell::new(vec![]))),
            "list_float" => Value::ListFloat(Rc::new(RefCell::new(vec![]))),
            "list_bool" => Value::ListBool(Rc::new(RefCell::new(vec![]))),
            "map_string_int" => Value::MapStringInt(Rc::new(RefCell::new(Default::default()))),
            "map_string_string" => {
                Value::MapStringString(Rc::new(RefCell::new(Default::default())))
            }
            "range" => {
                let (x, y) = (as_int(&a[0], span)?, as_int(&a[1], span)?);
                if y > x && (y as i128 - x as i128) > 10_000_000 {
                    return Err(err("OMX-LIMIT-003", "range too large", span));
                }
                Value::ListInt(Rc::new(RefCell::new((x..y).collect())))
            }
            "snapshot_int" => {
                if let Value::ListInt(l) = &a[0] {
                    Value::ListInt(Rc::new(RefCell::new(l.borrow().clone())))
                } else {
                    Value::Unit
                }
            }
            "snapshot_string" => {
                if let Value::ListString(l) = &a[0] {
                    Value::ListString(Rc::new(RefCell::new(l.borrow().clone())))
                } else {
                    Value::Unit
                }
            }
            "snapshot_float" => {
                if let Value::ListFloat(l) = &a[0] {
                    Value::ListFloat(Rc::new(RefCell::new(l.borrow().clone())))
                } else {
                    Value::Unit
                }
            }
            "snapshot_bool" => {
                if let Value::ListBool(l) = &a[0] {
                    Value::ListBool(Rc::new(RefCell::new(l.borrow().clone())))
                } else {
                    Value::Unit
                }
            }
            "push_int" => {
                if let Value::ListInt(l) = &a[0] {
                    l.borrow_mut().push(as_int(&a[1], span)?);
                }
                Value::Unit
            }
            "push_string" => {
                if let Value::ListString(l) = &a[0] {
                    l.borrow_mut().push(as_str(&a[1], span)?);
                }
                Value::Unit
            }
            "push_float" => {
                if let (Value::ListFloat(l), Value::Float(v)) = (&a[0], &a[1]) {
                    l.borrow_mut().push(*v);
                }
                Value::Unit
            }
            "push_bool" => {
                if let (Value::ListBool(l), Value::Bool(v)) = (&a[0], &a[1]) {
                    l.borrow_mut().push(*v);
                }
                Value::Unit
            }
            "pop_int" => {
                if let Value::ListInt(l) = &a[0] {
                    opt(l.borrow_mut().pop().map(Value::Int))
                } else {
                    opt(None)
                }
            }
            "pop_string" => {
                if let Value::ListString(l) = &a[0] {
                    opt(l.borrow_mut().pop().map(Value::String))
                } else {
                    opt(None)
                }
            }
            "get_int" | "index_int" => {
                let i = as_int(&a[1], span)?;
                let v = if let Value::ListInt(l) = &a[0] {
                    usize::try_from(i)
                        .ok()
                        .and_then(|i| l.borrow().get(i).copied())
                } else {
                    None
                };
                if name.starts_with("index") {
                    Value::Int(
                        v.ok_or_else(|| err("OMX-RUNTIME-004", "index out of bounds", span))?,
                    )
                } else {
                    opt(v.map(Value::Int))
                }
            }
            "get_string" | "index_string" => {
                let i = as_int(&a[1], span)?;
                let v = if let Value::ListString(l) = &a[0] {
                    usize::try_from(i)
                        .ok()
                        .and_then(|i| l.borrow().get(i).cloned())
                } else {
                    None
                };
                if name.starts_with("index") {
                    Value::String(
                        v.ok_or_else(|| err("OMX-RUNTIME-004", "index out of bounds", span))?,
                    )
                } else {
                    opt(v.map(Value::String))
                }
            }
            "get_float" | "index_float" => {
                let i = as_int(&a[1], span)?;
                let v = if let Value::ListFloat(l) = &a[0] {
                    usize::try_from(i)
                        .ok()
                        .and_then(|i| l.borrow().get(i).copied())
                } else {
                    None
                };
                if name.starts_with("index") {
                    Value::Float(
                        v.ok_or_else(|| err("OMX-RUNTIME-004", "index out of bounds", span))?,
                    )
                } else {
                    opt(v.map(Value::Float))
                }
            }
            "get_bool" | "index_bool" => {
                let i = as_int(&a[1], span)?;
                let v = if let Value::ListBool(l) = &a[0] {
                    usize::try_from(i)
                        .ok()
                        .and_then(|i| l.borrow().get(i).copied())
                } else {
                    None
                };
                if name.starts_with("index") {
                    Value::Bool(
                        v.ok_or_else(|| err("OMX-RUNTIME-004", "index out of bounds", span))?,
                    )
                } else {
                    opt(v.map(Value::Bool))
                }
            }
            "set_int" | "index_set_int" => {
                let i = as_int(&a[1], span)?;
                let mut ok = false;
                if let Value::ListInt(l) = &a[0] {
                    if let Ok(i) = usize::try_from(i) {
                        let mut l = l.borrow_mut();
                        if i < l.len() {
                            l[i] = as_int(&a[2], span)?;
                            ok = true;
                        }
                    }
                }
                if name.starts_with("index") && !ok {
                    return Err(err("OMX-RUNTIME-004", "index out of bounds", span));
                }
                if name.starts_with("index") {
                    Value::Unit
                } else {
                    Value::Bool(ok)
                }
            }
            "set_string" | "index_set_string" => {
                let i = as_int(&a[1], span)?;
                let mut ok = false;
                if let Value::ListString(l) = &a[0] {
                    if let Ok(i) = usize::try_from(i) {
                        let mut l = l.borrow_mut();
                        if i < l.len() {
                            l[i] = as_str(&a[2], span)?;
                            ok = true;
                        }
                    }
                }
                if name.starts_with("index") && !ok {
                    return Err(err("OMX-RUNTIME-004", "index out of bounds", span));
                }
                if name.starts_with("index") {
                    Value::Unit
                } else {
                    Value::Bool(ok)
                }
            }
            "remove_int" => {
                let i = as_int(&a[1], span)?;
                if let Value::ListInt(l) = &a[0] {
                    let mut l = l.borrow_mut();
                    opt(usize::try_from(i)
                        .ok()
                        .filter(|i| *i < l.len())
                        .map(|i| Value::Int(l.remove(i))))
                } else {
                    opt(None)
                }
            }
            "remove_string" => {
                let i = as_int(&a[1], span)?;
                if let Value::ListString(l) = &a[0] {
                    let mut l = l.borrow_mut();
                    opt(usize::try_from(i)
                        .ok()
                        .filter(|i| *i < l.len())
                        .map(|i| Value::String(l.remove(i))))
                } else {
                    opt(None)
                }
            }
            "len_int" => Value::Int(if let Value::ListInt(l) = &a[0] {
                l.borrow().len() as i64
            } else {
                0
            }),
            "len_string" => Value::Int(if let Value::ListString(l) = &a[0] {
                l.borrow().len() as i64
            } else {
                0
            }),
            "len_float" => Value::Int(if let Value::ListFloat(l) = &a[0] {
                l.borrow().len() as i64
            } else {
                0
            }),
            "len_bool" => Value::Int(if let Value::ListBool(l) = &a[0] {
                l.borrow().len() as i64
            } else {
                0
            }),
            "sort_int" => {
                if let Value::ListInt(l) = &a[0] {
                    l.borrow_mut().sort_unstable();
                }
                Value::Unit
            }
            "sort_string" => {
                if let Value::ListString(l) = &a[0] {
                    l.borrow_mut().sort();
                }
                Value::Unit
            }
            "contains_int" => Value::Bool(if let Value::ListInt(l) = &a[0] {
                l.borrow().contains(&as_int(&a[1], span)?)
            } else {
                false
            }),
            "contains_string" => Value::Bool(if let Value::ListString(l) = &a[0] {
                l.borrow().contains(&as_str(&a[1], span)?)
            } else {
                false
            }),
            "map_put_int" => {
                let k = as_str(&a[1], span)?;
                let v = as_int(&a[2], span)?;
                if let Value::MapStringInt(m) = &a[0] {
                    opt(m.borrow_mut().put(k, v).map(Value::Int))
                } else {
                    opt(None)
                }
            }
            "map_get_int" => {
                let k = as_str(&a[1], span)?;
                opt(if let Value::MapStringInt(m) = &a[0] {
                    m.borrow().get(&k).copied().map(Value::Int)
                } else {
                    None
                })
            }
            "map_contains_int" => {
                let k = as_str(&a[1], span)?;
                Value::Bool(if let Value::MapStringInt(m) = &a[0] {
                    m.borrow().contains(&k)
                } else {
                    false
                })
            }
            "map_remove_int" => {
                let k = as_str(&a[1], span)?;
                if let Value::MapStringInt(m) = &a[0] {
                    opt(m.borrow_mut().remove(&k).map(Value::Int))
                } else {
                    opt(None)
                }
            }
            "map_len_int" => Value::Int(if let Value::MapStringInt(m) = &a[0] {
                m.borrow().len() as i64
            } else {
                0
            }),
            "map_keys_int" => Value::ListString(Rc::new(RefCell::new(
                if let Value::MapStringInt(m) = &a[0] {
                    m.borrow().keys()
                } else {
                    vec![]
                },
            ))),
            "map_put_string" => {
                let k = as_str(&a[1], span)?;
                let v = as_str(&a[2], span)?;
                if let Value::MapStringString(m) = &a[0] {
                    opt(m.borrow_mut().put(k, v).map(Value::String))
                } else {
                    opt(None)
                }
            }
            "map_get_string" => {
                let k = as_str(&a[1], span)?;
                opt(if let Value::MapStringString(m) = &a[0] {
                    m.borrow().get(&k).cloned().map(Value::String)
                } else {
                    None
                })
            }
            "map_contains_string" => {
                let k = as_str(&a[1], span)?;
                Value::Bool(if let Value::MapStringString(m) = &a[0] {
                    m.borrow().contains(&k)
                } else {
                    false
                })
            }
            "map_remove_string" => {
                let k = as_str(&a[1], span)?;
                if let Value::MapStringString(m) = &a[0] {
                    opt(m.borrow_mut().remove(&k).map(Value::String))
                } else {
                    opt(None)
                }
            }
            "map_len_string" => Value::Int(if let Value::MapStringString(m) = &a[0] {
                m.borrow().len() as i64
            } else {
                0
            }),
            "map_keys_string" => Value::ListString(Rc::new(RefCell::new(
                if let Value::MapStringString(m) = &a[0] {
                    m.borrow().keys()
                } else {
                    vec![]
                },
            ))),
            "str_len" => Value::Int(as_str(&a[0], span)?.chars().count() as i64),
            "str_bytes" => Value::Int(as_str(&a[0], span)?.len() as i64),
            "str_slice" => {
                let s = as_str(&a[0], span)?;
                let (x, y) = (as_int(&a[1], span)?, as_int(&a[2], span)?);
                let chars: Vec<char> = s.chars().collect();
                if x < 0 || y < x || y as usize > chars.len() {
                    res_err("slice out of bounds".into())
                } else {
                    res_ok(Value::String(
                        chars[x as usize..y as usize].iter().collect(),
                    ))
                }
            }
            "str_contains" => Value::Bool(as_str(&a[0], span)?.contains(&as_str(&a[1], span)?)),
            "str_split" => {
                let s = as_str(&a[0], span)?;
                let sep = as_str(&a[1], span)?;
                let parts: Vec<String> = if sep.is_empty() {
                    s.chars().map(|c| c.to_string()).collect()
                } else {
                    s.split(&sep).map(|x| x.to_string()).collect()
                };
                Value::ListString(Rc::new(RefCell::new(parts)))
            }
            "str_join" => {
                let sep = as_str(&a[1], span)?;
                Value::String(if let Value::ListString(l) = &a[0] {
                    l.borrow().join(&sep)
                } else {
                    String::new()
                })
            }
            "str_upper" => Value::String(as_str(&a[0], span)?.to_ascii_uppercase()),
            "str_lower" => Value::String(as_str(&a[0], span)?.to_ascii_lowercase()),
            "str_trim" => Value::String(as_str(&a[0], span)?.trim().to_string()),
            "str_get" => {
                let s = as_str(&a[0], span)?;
                let i = as_int(&a[1], span)?;
                opt(usize::try_from(i)
                    .ok()
                    .and_then(|i| s.chars().nth(i))
                    .map(|c| Value::String(c.to_string())))
            }
            "str_cmp" => {
                let (x, y) = (as_str(&a[0], span)?, as_str(&a[1], span)?);
                Value::Int(match x.cmp(&y) {
                    std::cmp::Ordering::Less => -1,
                    std::cmp::Ordering::Equal => 0,
                    std::cmp::Ordering::Greater => 1,
                })
            }
            "int_to_string" => Value::String(as_int(&a[0], span)?.to_string()),
            "uint_to_string" => Value::String(if let Value::UInt(v) = a[0] {
                v.to_string()
            } else {
                String::new()
            }),
            "float_to_string" => Value::String(if let Value::Float(v) = a[0] {
                format_float(v)
            } else {
                String::new()
            }),
            "bool_to_string" => Value::String(if let Value::Bool(v) = a[0] {
                v.to_string()
            } else {
                String::new()
            }),
            "string_to_int" => {
                let s = as_str(&a[0], span)?;
                match s.trim_matches([' ', '\t', '\n', '\r']).parse::<i64>() {
                    Ok(v) => res_ok(Value::Int(v)),
                    Err(_) => res_err(format!("invalid integer: {s}")),
                }
            }
            "string_to_float" => {
                let s = as_str(&a[0], span)?;
                match s.trim_matches([' ', '\t', '\n', '\r']).parse::<f64>() {
                    Ok(v) if v.is_finite() => res_ok(Value::Float(v)),
                    _ => res_err(format!("invalid float: {s}")),
                }
            }
            "to_float" => Value::Float(as_int(&a[0], span)? as f64),
            "to_int" => {
                let v = if let Value::Float(v) = a[0] { v } else { 0.0 };
                if !v.is_finite() || v >= (i64::MAX as f64) || v < (i64::MIN as f64) {
                    return Err(err(
                        "OMX-RUNTIME-001",
                        "float to int conversion out of range",
                        span,
                    ));
                }
                Value::Int(v as i64)
            }
            "int_to_uint" => {
                let v = as_int(&a[0], span)?;
                Value::UInt(
                    u64::try_from(v)
                        .map_err(|_| err("OMX-RUNTIME-001", "negative to UInt conversion", span))?,
                )
            }
            "uint_to_int" => {
                let v = if let Value::UInt(v) = a[0] { v } else { 0 };
                Value::Int(i64::try_from(v).map_err(|_| {
                    err(
                        "OMX-RUNTIME-001",
                        "UInt to Int conversion out of range",
                        span,
                    )
                })?)
            }
            "uint_to_float" => Value::Float(if let Value::UInt(v) = a[0] {
                v as f64
            } else {
                0.0
            }),
            "arg_count" => Value::Int(self.args.len() as i64),
            "arg" => {
                let i = as_int(&a[0], span)?;
                opt(usize::try_from(i)
                    .ok()
                    .and_then(|i| self.args.get(i).cloned().flatten())
                    .map(Value::String))
            }
            "env" => opt(std::env::var(as_str(&a[0], span)?).ok().map(Value::String)),
            "read_line" => {
                use std::io::BufRead;
                let mut buf = Vec::new();
                match std::io::stdin().lock().read_until(b'\n', &mut buf) {
                    Ok(0) => opt(None),
                    Ok(_) => match String::from_utf8(buf) {
                        Ok(line) => opt(Some(Value::String(
                            line.strip_suffix('\n')
                                .unwrap_or(&line)
                                .strip_suffix('\r')
                                .unwrap_or(line.strip_suffix('\n').unwrap_or(&line))
                                .to_string(),
                        ))),
                        Err(_) => opt(None),
                    },
                    Err(e) => return Err(err("OMX-IO-001", &e.to_string(), span)),
                }
            }
            "read_file" => {
                let path = as_str(&a[0], span)?;
                if path.contains('\0') {
                    res_err("path contains NUL".into())
                } else {
                    match std::fs::read(&path) {
                        Ok(bytes) => match String::from_utf8(bytes) {
                            Ok(s) => res_ok(Value::String(s)),
                            Err(_) => res_err(format!("file is not valid UTF-8: {path}")),
                        },
                        Err(e) => res_err(format!("cannot read {path}: {}", io_reason(&e))),
                    }
                }
            }
            "write_file" | "append_file" => {
                let path = as_str(&a[0], span)?;
                let content = as_str(&a[1], span)?;
                if path.contains('\0') {
                    return Ok(res_err("path contains NUL".into()));
                }
                use std::io::Write;
                let r = if name == "write_file" {
                    std::fs::write(&path, &content)
                } else {
                    std::fs::OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(&path)
                        .and_then(|mut f| f.write_all(content.as_bytes()))
                };
                match r {
                    Ok(()) => res_ok(Value::Int(content.len() as i64)),
                    Err(e) => res_err(format!("cannot write {path}: {}", io_reason(&e))),
                }
            }
            "file_exists" => {
                let p = as_str(&a[0], span)?;
                Value::Bool(!p.contains('\0') && std::path::Path::new(&p).exists())
            }
            n if n.starts_with("option_some_") || n.starts_with("result_ok_") => {
                if n.starts_with("option") {
                    opt(Some(a[0].clone()))
                } else {
                    res_ok(a[0].clone())
                }
            }
            n if n.starts_with("option_none_") => opt(None),
            n if n.starts_with("result_err_") && !n.starts_with("result_err_msg") => {
                res_err(as_str(&a[0], span)?)
            }
            n if n.starts_with("option_is_some_") => {
                Value::Bool(matches!(&a[0], Value::OptionVal(Some(_))))
            }
            n if n.starts_with("option_unwrap_") => match &a[0] {
                Value::OptionVal(Some(v)) => (**v).clone(),
                _ => return Err(err("OMX-RUNTIME-004", "unwrap of None", span)),
            },
            n if n.starts_with("result_is_ok_") => {
                Value::Bool(matches!(&a[0], Value::ResultVal(Ok(_))))
            }
            n if n.starts_with("result_unwrap_") => match &a[0] {
                Value::ResultVal(Ok(v)) => (**v).clone(),
                _ => return Err(err("OMX-RUNTIME-004", "unwrap of Err", span)),
            },
            n if n.starts_with("result_err_msg_") => match &a[0] {
                Value::ResultVal(Err(e)) => Value::String(e.clone()),
                _ => return Err(err("OMX-RUNTIME-004", "error message of Ok", span)),
            },
            n if n.starts_with("array_from_list_int_")
                || n.starts_with("array_from_list_string_") =>
            {
                // B2-1: clone the list (no alias to the source) and
                // trap unless its length is exactly N.
                let want = n_parse(n, 4, span)?;
                match &a[0] {
                    Value::ListInt(l) if n.contains("_int_") => {
                        let v = l.borrow().clone();
                        if v.len() != want {
                            return Err(err(
                                "OMX-RUNTIME-003",
                                "array conversion length mismatch",
                                span,
                            ));
                        }
                        Value::ListInt(Rc::new(RefCell::new(v)))
                    }
                    Value::ListString(l) if n.contains("_string_") => {
                        let v = l.borrow().clone();
                        if v.len() != want {
                            return Err(err(
                                "OMX-RUNTIME-003",
                                "array conversion length mismatch",
                                span,
                            ));
                        }
                        Value::ListString(Rc::new(RefCell::new(v)))
                    }
                    _ => return Err(err("OMX-RUNTIME-003", "array conversion on non-list", span)),
                }
            }
            n if n.starts_with("record_make_") => {
                let id = n_parse(n, 2, span)?;
                Value::Record(id as u16, Rc::new(RefCell::new(args.clone())))
            }
            n if n.starts_with("field_get_") => {
                let idx = n_parse(n, 3, span)?;
                match &a[0] {
                    Value::Record(_, f) => f
                        .borrow()
                        .get(idx)
                        .cloned()
                        .ok_or_else(|| err("OMX-RUNTIME-003", "field out of range", span))?,
                    _ => return Err(err("OMX-RUNTIME-003", "field access on non-record", span)),
                }
            }
            n if n.starts_with("field_set_") => {
                let idx = n_parse(n, 3, span)?;
                match &a[0] {
                    Value::Record(_, f) => {
                        let mut f = f.borrow_mut();
                        if idx >= f.len() {
                            return Err(err("OMX-RUNTIME-003", "field out of range", span));
                        }
                        f[idx] = a[1].clone();
                        Value::Unit
                    }
                    _ => return Err(err("OMX-RUNTIME-003", "field access on non-record", span)),
                }
            }
            n if n.starts_with("enum_make_") => {
                let id = n_parse(n, 2, span)?;
                let tag = n_parse(n, 3, span)?;
                let payload = self
                    .prog
                    .enums
                    .get(id)
                    .and_then(|d| d.variants.get(tag))
                    .map(|v| v.1.is_some())
                    .unwrap_or(false);
                Value::EnumVal(
                    id as u16,
                    tag as u16,
                    if payload {
                        Some(Box::new(a[0].clone()))
                    } else {
                        None
                    },
                )
            }
            n if n.starts_with("enum_tag_") => match &a[0] {
                Value::EnumVal(_, tag, _) => Value::Int(*tag as i64),
                _ => return Err(err("OMX-RUNTIME-003", "tag of non-enum", span)),
            },
            n if n.starts_with("enum_payload_") => match &a[0] {
                Value::EnumVal(_, _, Some(v)) => (**v).clone(),
                _ => return Err(err("OMX-RUNTIME-004", "payload of unit variant", span)),
            },
            _ => {
                return Err(err(
                    "OMX-RUNTIME-003",
                    &format!("unknown builtin {name}"),
                    span,
                ))
            }
        };
        // A6: max_string_bytes applies to every string-producing
        // builtin (join/split/read_file/read_line/...), not only concat.
        fn over(v: &Value, limit: usize) -> bool {
            match v {
                Value::String(s) => s.len() > limit,
                Value::ListString(l) => l.borrow().iter().any(|s| s.len() > limit),
                Value::OptionVal(Some(x)) => over(x, limit),
                Value::ResultVal(Ok(x)) => over(x, limit),
                _ => false,
            }
        }
        if over(&result, self.limits.max_string_bytes) {
            // read_file reports limit as Err value, matching native.
            if name == "read_file" {
                return Ok(res_err("string size limit exceeded".into()));
            }
            return Err(err("OMX-LIMIT-003", "string size limit exceeded", span));
        }
        self.alloc_bytes = self.alloc_bytes.saturating_add(value_bytes(&result));
        Ok(result)
    }
}
fn value_bytes(v: &Value) -> u64 {
    match v {
        Value::String(s) => s.len() as u64 + 32,
        Value::ListInt(l) => (l.borrow().len() as u64) * 8 + 32,
        Value::ListFloat(l) => (l.borrow().len() as u64) * 8 + 32,
        Value::ListBool(l) => l.borrow().len() as u64 + 32,
        Value::ListString(l) => l.borrow().iter().map(|s| s.len() as u64 + 32).sum::<u64>() + 32,
        Value::MapStringInt(m) => (m.borrow().len() as u64) * 64 + 32,
        Value::MapStringString(m) => (m.borrow().len() as u64) * 96 + 32,
        Value::OptionVal(Some(x)) | Value::ResultVal(Ok(x)) => value_bytes(x) + 16,
        Value::Record(_, f) => f.borrow().iter().map(value_bytes).sum::<u64>() + 32,
        _ => 16,
    }
}
fn io_reason(e: &std::io::Error) -> &'static str {
    // A7: canonical errno text shared with native strerror / oracle.
    use std::io::ErrorKind::*;
    match e.kind() {
        NotFound => "No such file or directory",
        PermissionDenied => "Permission denied",
        AlreadyExists => "File exists",
        InvalidInput => "Invalid argument",
        _ => "I/O error",
    }
}
fn n_parse(name: &str, idx: usize, span: Span) -> Result<usize> {
    name.split('_')
        .nth(idx)
        .and_then(|x| x.parse().ok())
        .ok_or_else(|| err("OMX-RUNTIME-003", "malformed builtin name", span))
}

fn binary(op: &str, l: Value, r: Value, span: Span, limits: &Limits) -> Result<Value> {
    Ok(match (op, l, r) {
        ("&&", Value::Bool(a), Value::Bool(b)) => Value::Bool(a && b),
        ("||", Value::Bool(a), Value::Bool(b)) => Value::Bool(a || b),
        ("==", a, b) => Value::Bool(a == b),
        ("!=", a, b) => Value::Bool(a != b),
        ("+", Value::String(a), Value::String(b)) => {
            if a.len() + b.len() > limits.max_string_bytes {
                return Err(err("OMX-LIMIT-003", "string size limit exceeded", span));
            }
            Value::String(a + &b)
        }
        ("<", Value::Int(a), Value::Int(b)) => Value::Bool(a < b),
        (">", Value::Int(a), Value::Int(b)) => Value::Bool(a > b),
        ("<=", Value::Int(a), Value::Int(b)) => Value::Bool(a <= b),
        (">=", Value::Int(a), Value::Int(b)) => Value::Bool(a >= b),
        ("/", Value::Int(_), Value::Int(0)) | ("%", Value::Int(_), Value::Int(0)) => {
            return Err(err("OMX-RUNTIME-002", "division by zero", span))
        }
        (op, Value::Int(a), Value::Int(b)) => {
            let v = match op {
                "+" => a.checked_add(b),
                "-" => a.checked_sub(b),
                "*" => a.checked_mul(b),
                "/" => a.checked_div(b),
                "%" => a.checked_rem(b),
                _ => None,
            };
            Value::Int(v.ok_or_else(|| err("OMX-RUNTIME-001", "integer overflow", span))?)
        }
        ("<", Value::String(a), Value::String(b)) => Value::Bool(a < b),
        (">", Value::String(a), Value::String(b)) => Value::Bool(a > b),
        ("<=", Value::String(a), Value::String(b)) => Value::Bool(a <= b),
        (">=", Value::String(a), Value::String(b)) => Value::Bool(a >= b),
        (op, Value::UInt(a), Value::UInt(b)) => match op {
            "<" => Value::Bool(a < b),
            ">" => Value::Bool(a > b),
            "<=" => Value::Bool(a <= b),
            ">=" => Value::Bool(a >= b),
            "/" | "%" if b == 0 => return Err(err("OMX-RUNTIME-002", "division by zero", span)),
            "+" => Value::UInt(
                a.checked_add(b)
                    .ok_or_else(|| err("OMX-RUNTIME-001", "integer overflow", span))?,
            ),
            "-" => Value::UInt(
                a.checked_sub(b)
                    .ok_or_else(|| err("OMX-RUNTIME-001", "integer overflow", span))?,
            ),
            "*" => Value::UInt(
                a.checked_mul(b)
                    .ok_or_else(|| err("OMX-RUNTIME-001", "integer overflow", span))?,
            ),
            "/" => Value::UInt(a / b),
            "%" => Value::UInt(a % b),
            _ => return Err(err("OMX-RUNTIME-003", "binary type error", span)),
        },
        (op, Value::Float(a), Value::Float(b)) => match op {
            "<" => Value::Bool(a < b),
            ">" => Value::Bool(a > b),
            "<=" => Value::Bool(a <= b),
            ">=" => Value::Bool(a >= b),
            "+" => Value::Float(a + b),
            "-" => Value::Float(a - b),
            "*" => Value::Float(a * b),
            "/" => Value::Float(a / b),
            _ => return Err(err("OMX-RUNTIME-003", "binary type error", span)),
        },
        _ => return Err(err("OMX-RUNTIME-003", "binary type error", span)),
    })
}
