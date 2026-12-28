//! MIR interpreter for differential execution vs Python oracle (not native).
//!
//! Execution-step semantics (documented, G2): one step is charged per
//! MIR instruction executed plus one per block terminator executed,
//! checked before execution; exceeding the budget traps OMX-LIMIT-007
//! with output-so-far preserved. Call depth limit 64 (OMX-LIMIT-007).
//! This is a development safeguard, not a sandbox, and step counts are
//! implementation-defined: the Python oracle charges per statement/
//! expression node, so exact step-boundary behaviour may differ while
//! trap codes and observable output agree (differential-tested).
use crate::diagnostics::{Diagnostic, Limits, Result, Span};
use crate::mir::{InstrKind, MirProgram, Terminator};
use crate::syntax::Value;

fn err(code: &'static str, msg: &str, span: Span) -> Diagnostic {
    Diagnostic::new(code, msg, span)
}

pub struct Interpreter<'a> {
    prog: &'a MirProgram,
    pub output: Vec<String>,
    steps: u64,
    depth: usize,
    limits: Limits,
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
            depth: 0,
            limits,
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
        let f = self
            .prog
            .get(name)
            .ok_or_else(|| err("OMX-RUNTIME-003", "unknown function", span))?;
        if self.depth >= 64 {
            return Err(err("OMX-LIMIT-007", "call depth limit exceeded", span));
        }
        self.depth += 1;
        let r = self.exec(f, args);
        self.depth -= 1;
        r
    }
    fn exec(&mut self, f: &crate::mir::MirFunction, args: Vec<Value>) -> Result<Value> {
        let mut locals: Vec<Option<Value>> = vec![None; f.locals.len()];
        for (id, v) in f.params.iter().zip(args) {
            locals[*id] = Some(v);
        }
        let mut bi = 0usize;
        loop {
            let block = &f.blocks[bi];
            for ins in &block.instrs {
                self.tick(ins.span)?;
                let get = |locals: &Vec<Option<Value>>, id: usize| -> Result<Value> {
                    locals[id].clone().ok_or_else(|| {
                        err("OMX-RUNTIME-003", "use of uninitialized local", ins.span)
                    })
                };
                let value: Option<Value> = match &ins.kind {
                    InstrKind::Const(v) => Some(v.clone()),
                    InstrKind::Copy(src) => Some(get(&locals, *src)?),
                    InstrKind::Print(a) => {
                        let v = get(&locals, *a)?;
                        self.output.push(match v {
                            Value::Bool(b) => b.to_string(),
                            Value::Int(i) => i.to_string(),
                            Value::String(s) => s,
                            Value::Unit => String::new(),
                        });
                        None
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
            self.tick(block.span)?;
            match block.term.as_ref().unwrap() {
                Terminator::Goto(t) => bi = *t,
                Terminator::Branch { cond, yes, no } => match locals[*cond] {
                    Some(Value::Bool(true)) => bi = *yes,
                    Some(Value::Bool(false)) => bi = *no,
                    _ => return Err(err("OMX-RUNTIME-003", "branch cond not Bool", block.span)),
                },
                Terminator::Return(v) => {
                    return Ok(match v {
                        Some(id) => locals[*id].clone().unwrap_or(Value::Unit),
                        None => Value::Unit,
                    })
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
        _ => return Err(err("OMX-RUNTIME-003", "binary type error", span)),
    })
}
