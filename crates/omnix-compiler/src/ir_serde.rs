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
        let (tag, param) = match t {
            Ty::Int => (0, 0),
            Ty::Bool => (1, 0),
            Ty::String => (2, 0),
            Ty::Unit => (3, 0),
            Ty::UInt => (4, 0),
            Ty::Float => (5, 0),
            Ty::ListInt => (6, 0),
            Ty::ListString => (7, 0),
            Ty::ListFloat => (8, 0),
            Ty::ListBool => (9, 0),
            Ty::ArrayInt(n) => (10, n),
            Ty::ArrayString(n) => (11, n),
            Ty::MapStringInt => (12, 0),
            Ty::MapStringString => (13, 0),
            Ty::OptionInt => (14, 0),
            Ty::OptionString => (15, 0),
            Ty::OptionFloat => (16, 0),
            Ty::OptionBool => (17, 0),
            Ty::ResultInt => (18, 0),
            Ty::ResultString => (19, 0),
            Ty::ResultFloat => (20, 0),
            Ty::Record(id) => (21, id),
            Ty::Enum(id) => (22, id),
        };
        self.u8(tag);
        self.u32(param as u32);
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
            Value::UInt(v) => {
                self.u8(4);
                self.u64(*v);
            }
            Value::Float(v) => {
                self.u8(5);
                self.u64(v.to_bits());
            }
            _ => self.u8(255), // heap consts never occur in MIR; deserialize rejects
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
                    InstrKind::Builtin { name, args } => {
                        w.u8(6);
                        w.str(name);
                        w.usize(args.len());
                        for a in args {
                            w.usize(*a);
                        }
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
    w.usize(p.structs.len());
    for d in &p.structs {
        w.str(&d.name);
        w.span(d.span);
        w.usize(d.fields.len());
        for (n, t, sp) in &d.fields {
            w.str(n);
            w.ty(*t);
            w.span(*sp);
        }
    }
    w.usize(p.enums.len());
    for d in &p.enums {
        w.str(&d.name);
        w.span(d.span);
        w.usize(d.variants.len());
        for (n, t, sp) in &d.variants {
            w.str(n);
            match t {
                None => w.u8(0),
                Some(t) => {
                    w.u8(1);
                    w.ty(*t);
                }
            }
            w.span(*sp);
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
        let tag = self.u8()?;
        let param = self.u32()?;
        // B1: reject truncation aliasing (Record(65537) -> Record(1)) and
        // non-zero params on scalar tags.
        let param_tag = matches!(tag, 10 | 11 | 21 | 22);
        if param_tag && param > u16::MAX as u32 {
            return Err(err("type parameter out of range in IR"));
        }
        if !param_tag && param != 0 {
            return Err(err("non-zero type parameter on scalar type in IR"));
        }
        Ok(match tag {
            0 => Ty::Int,
            1 => Ty::Bool,
            2 => Ty::String,
            3 => Ty::Unit,
            4 => Ty::UInt,
            5 => Ty::Float,
            6 => Ty::ListInt,
            7 => Ty::ListString,
            8 => Ty::ListFloat,
            9 => Ty::ListBool,
            10 => Ty::ArrayInt(param as u16),
            11 => Ty::ArrayString(param as u16),
            12 => Ty::MapStringInt,
            13 => Ty::MapStringString,
            14 => Ty::OptionInt,
            15 => Ty::OptionString,
            16 => Ty::OptionFloat,
            17 => Ty::OptionBool,
            18 => Ty::ResultInt,
            19 => Ty::ResultString,
            20 => Ty::ResultFloat,
            21 => Ty::Record(param as u16),
            22 => Ty::Enum(param as u16),
            _ => return Err(err("invalid type tag in IR")),
        })
    }
    fn value(&mut self) -> Result<Value> {
        Ok(match self.u8()? {
            0 => Value::Int(i64::from_be_bytes(self.take(8)?.try_into().unwrap())),
            1 => Value::Bool(self.bool()?),
            2 => Value::String(self.str()?),
            3 => Value::Unit,
            4 => Value::UInt(u64::from_be_bytes(self.take(8)?.try_into().unwrap())),
            5 => Value::Float(f64::from_bits(u64::from_be_bytes(
                self.take(8)?.try_into().unwrap(),
            ))),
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
                "input" => {
                    effects.insert("input");
                }
                "filesystem" => {
                    effects.insert("filesystem");
                }
                "environment" => {
                    effects.insert("environment");
                }
                "allocation" => {
                    effects.insert("allocation");
                }
                "mutation" => {
                    effects.insert("mutation");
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
                    6 => {
                        let name = r.str()?;
                        let nargs = r.usize_cap(MAX_ARGS, "builtin arg")?;
                        let mut args = Vec::new();
                        for _ in 0..nargs {
                            args.push(r.usize()?);
                        }
                        InstrKind::Builtin { name, args }
                    }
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
        let param_modes = vec![crate::syntax::Mode::Borrow; params.len()];
        functions.push(MirFunction {
            name,
            span,
            params,
            param_modes,
            result,
            locals,
            blocks,
            effects,
            contracts: Vec::new(), // serialized IR v2 carries no contracts; verifier treats absence as unverified
        });
    }
    let nstructs = r.usize_cap(10_000, "struct")?;
    let mut structs = Vec::new();
    for _ in 0..nstructs {
        let name = r.str()?;
        let span = r.span()?;
        let nf = r.usize_cap(64, "field")?;
        let mut fields = Vec::new();
        for _ in 0..nf {
            fields.push((r.str()?, r.ty()?, r.span()?));
        }
        structs.push(crate::syntax::StructDecl { name, span, fields });
    }
    let nenums = r.usize_cap(10_000, "enum")?;
    let mut enums = Vec::new();
    for _ in 0..nenums {
        let name = r.str()?;
        let span = r.span()?;
        let nv = r.usize_cap(256, "variant")?;
        let mut variants = Vec::new();
        for _ in 0..nv {
            let n = r.str()?;
            let t = match r.u8()? {
                0 => None,
                1 => Some(r.ty()?),
                _ => return Err(err("invalid variant payload tag")),
            };
            variants.push((n, t, r.span()?));
        }
        enums.push(crate::syntax::EnumDecl {
            name,
            span,
            variants,
        });
    }
    if r.i != bytes.len() {
        return Err(err("trailing bytes after IR"));
    }
    let prog = MirProgram {
        version,
        functions,
        structs,
        enums,
    };
    // Deserialized IR is untrusted: full verification before use.
    crate::verify::verify(&prog)?;
    Ok(prog)
}
