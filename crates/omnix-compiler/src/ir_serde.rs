//! COMP-05/SEC-02: MIR binary serialization v1 + bounded deserializer.
//! Format: magic "OMXIR" + u32be version, then length-prefixed typed
//! fields. Deserializer enforces size/count/string caps, rejects trailing
//! bytes, unknown tags/ops, and re-runs the verifier before returning.
use crate::diagnostics::{Diagnostic, Result, Span};
use crate::mir::{
    Block, Instr, InstrKind, MirFunction, MirLocal, MirProgram, Terminator, IR_VERSION,
};
use crate::syntax::{Ty, Value};
use std::collections::BTreeSet;

const MAGIC: &[u8; 5] = b"OMXIR";
pub const MAX_IR_BYTES: usize = 16_000_000;
const MAX_FUNCS: usize = 10_000;
const MAX_LOCALS: usize = 1_000_000;
const MAX_BLOCKS: usize = 1_000_000;
const MAX_INSTRS: usize = 4_000_000;
const MAX_STR: usize = 1_000_000;
const MAX_ARGS: usize = 10_000;

fn err(msg: impl Into<String>) -> Diagnostic {
    Diagnostic::new("OMX-IR-002", msg, Span::default())
}
struct W(Vec<u8>);
impl W {
    fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_be_bytes());
    }
    fn u64(&mut self, v: u64) {
        self.0.extend_from_slice(&v.to_be_bytes());
    }
    fn usize(&mut self, v: usize) {
        self.u64(v as u64);
    }
    fn str(&mut self, s: &str) {
        self.usize(s.len());
        self.0.extend_from_slice(s.as_bytes());
    }
    fn span(&mut self, s: Span) {
        self.u32(s.line);
        self.u32(s.column);
        self.usize(s.byte_offset);
    }
    fn ty(&mut self, t: Ty) {
        self.u8(match t {
            Ty::Int => 0,
            Ty::Bool => 1,
            Ty::String => 2,
            Ty::Unit => 3,
        });
    }
    fn value(&mut self, v: &Value) {
        match v {
            Value::Int(i) => {
                self.u8(0);
                self.0.extend_from_slice(&i.to_be_bytes());
            }
            Value::Bool(b) => {
                self.u8(1);
                self.u8(u8::from(*b));
            }
            Value::String(s) => {
                self.u8(2);
                self.str(s);
            }
            Value::Unit => self.u8(3),
        }
    }
    fn opt_usize(&mut self, v: Option<usize>) {
        match v {
            None => self.u8(0),
            Some(x) => {
                self.u8(1);
                self.usize(x);
            }
        }
    }
}

pub fn serialize(p: &MirProgram) -> Result<Vec<u8>> {
    crate::verify::verify(p)?;
    let mut w = W(Vec::new());
    w.0.extend_from_slice(MAGIC);
    w.u32(p.version);
    w.usize(p.functions.len());
    for f in &p.functions {
        w.str(&f.name);
        w.span(f.span);
        w.ty(f.result);
        w.usize(f.params.len());
        for x in &f.params {
            w.usize(*x);
        }
        w.usize(f.effects.len());
        for e in &f.effects {
            w.str(e);
        }
        w.usize(f.locals.len());
        for l in &f.locals {
            w.str(&l.name);
            w.ty(l.ty);
            w.u8(u8::from(l.mutable));
            w.u8(u8::from(l.param));
            w.u8(u8::from(l.temp));
        }
        w.usize(f.blocks.len());
        for b in &f.blocks {
            w.span(b.span);
            w.usize(b.instrs.len());
            for ins in &b.instrs {
                w.span(ins.span);
                w.opt_usize(ins.dest);
                match &ins.kind {
                    InstrKind::Const(v) => {
                        w.u8(0);
                        w.value(v);
                    }
                    InstrKind::Copy(x) => {
                        w.u8(1);
                        w.usize(*x);
                    }
                    InstrKind::Binary { op, left, right } => {
                        w.u8(2);
                        w.str(op);
                        w.usize(*left);
                        w.usize(*right);
                    }
                    InstrKind::Unary { op, expr } => {
                        w.u8(3);
                        w.str(op);
                        w.usize(*expr);
                    }
                    InstrKind::Call { name, args } => {
                        w.u8(4);
                        w.str(name);
                        w.usize(args.len());
                        for a in args {
                            w.usize(*a);
                        }
                    }
                    InstrKind::Print(x) => {
                        w.u8(5);
                        w.usize(*x);
                    }
                }
            }
            match &b.term {
                None => w.u8(0),
                Some(Terminator::Goto(t)) => {
                    w.u8(1);
                    w.usize(*t);
                }
                Some(Terminator::Branch { cond, yes, no }) => {
                    w.u8(2);
                    w.usize(*cond);
                    w.usize(*yes);
                    w.usize(*no);
                }
                Some(Terminator::Return(v)) => {
                    w.u8(3);
                    w.opt_usize(*v);
                }
                Some(Terminator::Unreachable) => w.u8(4),
            }
        }
    }
    if w.0.len() > MAX_IR_BYTES {
        return Err(err("serialized IR exceeds size limit"));
    }
    Ok(w.0)
}

struct R<'a> {
    b: &'a [u8],
    i: usize,
}
impl<'a> R<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        if n > self.b.len().saturating_sub(self.i) {
            return Err(err("truncated IR"));
        }
        let s = &self.b[self.i..self.i + n];
        self.i += n;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn bool(&mut self) -> Result<bool> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(err("invalid bool tag in IR")),
        }
    }
    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_be_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn usize_cap(&mut self, cap: usize, what: &str) -> Result<usize> {
        let v = u64::from_be_bytes(self.take(8)?.try_into().unwrap());
        if v > cap as u64 {
            return Err(err(format!("IR {what} count exceeds limit")));
        }
        Ok(v as usize)
    }
    fn usize(&mut self) -> Result<usize> {
        self.usize_cap(usize::MAX / 2, "index")
    }
    fn str(&mut self) -> Result<String> {
        let n = self.usize_cap(MAX_STR, "string")?;
        let bytes = self.take(n)?;
        std::str::from_utf8(bytes)
            .map(|s| s.to_string())
            .map_err(|_| err("invalid UTF-8 string in IR"))
    }
    fn span(&mut self) -> Result<Span> {
        Ok(Span::new(self.u32()?, self.u32()?, self.usize()?))
    }
    fn ty(&mut self) -> Result<Ty> {
        Ok(match self.u8()? {
            0 => Ty::Int,
            1 => Ty::Bool,
            2 => Ty::String,
            3 => Ty::Unit,
            _ => return Err(err("invalid type tag in IR")),
        })
    }
    fn value(&mut self) -> Result<Value> {
        Ok(match self.u8()? {
            0 => Value::Int(i64::from_be_bytes(self.take(8)?.try_into().unwrap())),
            1 => Value::Bool(self.bool()?),
            2 => Value::String(self.str()?),
            3 => Value::Unit,
            _ => return Err(err("invalid value tag in IR")),
        })
    }
    fn opt_usize(&mut self) -> Result<Option<usize>> {
        match self.u8()? {
            0 => Ok(None),
            1 => Ok(Some(self.usize()?)),
            _ => Err(err("invalid option tag in IR")),
        }
    }
}

fn static_op(s: &str) -> Result<&'static str> {
    Ok(match s {
        "!" => "!",
        "-" => "-",
        "+" => "+",
        "*" => "*",
        "/" => "/",
        "%" => "%",
        "==" => "==",
        "!=" => "!=",
        "<" => "<",
        ">" => ">",
        "<=" => "<=",
        ">=" => ">=",
        "&&" => "&&",
        "||" => "||",
        _ => return Err(err(format!("unknown operator in IR: {s}"))),
    })
}

pub fn deserialize(bytes: &[u8]) -> Result<MirProgram> {
    if bytes.len() > MAX_IR_BYTES {
        return Err(err("IR exceeds size limit"));
    }
    let mut r = R { b: bytes, i: 0 };
    if r.take(5)? != MAGIC {
        return Err(err("bad IR magic"));
    }
    let version = r.u32()?;
    if version != IR_VERSION {
        return Err(err(format!("unsupported IR version {version}")));
    }
    let nfuncs = r.usize_cap(MAX_FUNCS, "function")?;
    let mut functions = Vec::with_capacity(nfuncs.min(1024));
    let mut total_instrs = 0usize;
    for _ in 0..nfuncs {
        let name = r.str()?;
        let span = r.span()?;
        let result = r.ty()?;
        let nparams = r.usize_cap(MAX_ARGS, "param")?;
        let mut params = Vec::new();
        for _ in 0..nparams {
            params.push(r.usize()?);
        }
        let neff = r.usize_cap(16, "effect")?;
        let mut effects = BTreeSet::new();
        for _ in 0..neff {
            match r.str()?.as_str() {
                "output" => {
                    effects.insert("output");
                }
                other => return Err(err(format!("unknown effect in IR: {other}"))),
            }
        }
        let nlocals = r.usize_cap(MAX_LOCALS, "local")?;
        let mut locals = Vec::with_capacity(nlocals.min(1024));
        for _ in 0..nlocals {
            locals.push(MirLocal {
                name: r.str()?,
                ty: r.ty()?,
                mutable: r.bool()?,
                param: r.bool()?,
                temp: r.bool()?,
            });
        }
        let nblocks = r.usize_cap(MAX_BLOCKS, "block")?;
        let mut blocks = Vec::with_capacity(nblocks.min(1024));
        for _ in 0..nblocks {
            let bspan = r.span()?;
            let ninstrs = r.usize_cap(MAX_INSTRS, "instruction")?;
            total_instrs += ninstrs;
            if total_instrs > MAX_INSTRS {
                return Err(err("IR instruction count exceeds limit"));
            }
            let mut instrs = Vec::with_capacity(ninstrs.min(1024));
            for _ in 0..ninstrs {
                let ispan = r.span()?;
                let dest = r.opt_usize()?;
                let kind = match r.u8()? {
                    0 => InstrKind::Const(r.value()?),
                    1 => InstrKind::Copy(r.usize()?),
                    2 => {
                        let op = static_op(&r.str()?)?;
                        let left = r.usize()?;
                        let right = r.usize()?;
                        InstrKind::Binary { op, left, right }
                    }
                    3 => {
                        let op = static_op(&r.str()?)?;
                        let expr = r.usize()?;
                        InstrKind::Unary { op, expr }
                    }
                    4 => {
                        let name = r.str()?;
                        let nargs = r.usize_cap(MAX_ARGS, "call arg")?;
                        let mut args = Vec::new();
                        for _ in 0..nargs {
                            args.push(r.usize()?);
                        }
                        InstrKind::Call { name, args }
                    }
                    5 => InstrKind::Print(r.usize()?),
                    _ => return Err(err("invalid instruction tag in IR")),
                };
                instrs.push(Instr {
                    dest,
                    kind,
                    span: ispan,
                });
            }
            let term = match r.u8()? {
                0 => None,
                1 => Some(Terminator::Goto(r.usize()?)),
                2 => Some(Terminator::Branch {
                    cond: r.usize()?,
                    yes: r.usize()?,
                    no: r.usize()?,
                }),
                3 => Some(Terminator::Return(r.opt_usize()?)),
                4 => Some(Terminator::Unreachable),
                _ => return Err(err("invalid terminator tag in IR")),
            };
            blocks.push(Block {
                instrs,
                term,
                span: bspan,
            });
        }
        functions.push(MirFunction {
            name,
            span,
            params,
            result,
            locals,
            blocks,
            effects,
        });
    }
    if r.i != bytes.len() {
        return Err(err("trailing bytes after IR"));
    }
    let prog = MirProgram { version, functions };
    // Deserialized IR is untrusted: full verification before use.
    crate::verify::verify(&prog)?;
    Ok(prog)
}
