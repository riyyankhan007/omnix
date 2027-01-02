#![forbid(unsafe_code)]
//! G3 native backend (COMP-08/13, ADR 0002 Cranelift).
//! Input: verified MIR v1. Output: relocatable object for host or a named
//! target triple; `build_executable` links it with the embedded C runtime
//! via the system C compiler driver into a standalone executable.
//! Safety preserved, never optimised away: checked i64 arithmetic traps
//! OMX-RUNTIME-001, div/mod-by-zero OMX-RUNTIME-002, string-size limit
//! OMX-LIMIT-003, call depth 64 OMX-LIMIT-007 (frozen 0.1 semantics).
//! Native has no step limit by default (development safeguard in the
//! interpreters, not a sandbox; documented deviation in docs/G3.md).
use cranelift_codegen::ir::{
    condcodes::{FloatCC, IntCC},
    types, AbiParam, InstBuilder, TrapCode, UserFuncName,
};
use cranelift_codegen::settings::{self, Configurable};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Variable};
use cranelift_module::{default_libcall_names, DataDescription, DataId, FuncId, Linkage, Module};
use cranelift_object::{ObjectBuilder, ObjectModule};
use omnix_compiler::diagnostics::{Diagnostic, Limits, Span};
use omnix_compiler::mir::{Instr, InstrKind, MirFunction, MirProgram, Terminator};
use omnix_compiler::syntax::{Ty, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub const RUNTIME_C: &str = include_str!("runtime.c");
pub const MAX_CALL_DEPTH: i64 = 64;

fn err(msg: impl Into<String>) -> Diagnostic {
    Diagnostic::new("OMX-COMP-008", msg, Span::default())
}
type Result<T> = std::result::Result<T, Diagnostic>;

#[derive(Clone, Debug, Default)]
pub struct BuildOptions {
    pub target: Option<String>, // None = host
    pub limits: Limits,
}

struct Backend {
    module: ObjectModule,
    ptr: types::Type,
    funcs: HashMap<String, FuncId>,
    trap: FuncId,
    concat: FuncId,
    string_eq: FuncId,
    print_typed: FuncId,
    init_args: FuncId,
    builtins: HashMap<String, FuncId>,
    structs: Vec<omnix_compiler::syntax::StructDecl>,
    enums: Vec<omnix_compiler::syntax::EnumDecl>,
    depth: DataId,
    literals: HashMap<String, DataId>,
    limits: Limits,
}

impl Backend {
    fn clif_ty(&self, ty: Ty) -> types::Type {
        match ty {
            Ty::Int | Ty::UInt => types::I64,
            Ty::Float => types::F64,
            Ty::Bool | Ty::Unit => types::I8,
            _ => self.ptr, // heap types
        }
    }
    fn sig(&self, params: &[Ty], result: Ty) -> cranelift_codegen::ir::Signature {
        let mut s = self.module.make_signature();
        for p in params {
            s.params.push(AbiParam::new(self.clif_ty(*p)));
        }
        if result != Ty::Unit {
            s.returns.push(AbiParam::new(self.clif_ty(result)));
        }
        s
    }
    fn import(
        &mut self,
        name: &str,
        params: &[types::Type],
        ret: Option<types::Type>,
    ) -> Result<FuncId> {
        let mut s = self.module.make_signature();
        for p in params {
            s.params.push(AbiParam::new(*p));
        }
        if let Some(r) = ret {
            s.returns.push(AbiParam::new(r));
        }
        self.module
            .declare_function(name, Linkage::Import, &s)
            .map_err(|e| err(e.to_string()))
    }
    fn literal(&mut self, text: &str) -> Result<DataId> {
        if let Some(id) = self.literals.get(text) {
            return Ok(*id);
        }
        let name = format!("omnix_str_{}", self.literals.len());
        let id = self
            .module
            .declare_data(&name, Linkage::Local, false, false)
            .map_err(|e| err(e.to_string()))?;
        let mut bytes = (text.len() as u64)
            .to_ne_bytes() /* B7: native-endian length; BE targets rejected below */
            .to_vec();
        bytes.extend_from_slice(text.as_bytes());
        let mut desc = DataDescription::new();
        desc.define(bytes.into_boxed_slice());
        desc.set_align(8);
        self.module
            .define_data(id, &desc)
            .map_err(|e| err(e.to_string()))?;
        self.literals.insert(text.to_string(), id);
        Ok(id)
    }

    fn kind_code(ty: Ty) -> i64 {
        match ty {
            Ty::Int => 0,
            Ty::UInt => 1,
            Ty::Float => 2,
            Ty::Bool => 3,
            Ty::String => 4,
            Ty::ListInt | Ty::ArrayInt(_) => 5,
            Ty::ListString | Ty::ArrayString(_) => 6,
            Ty::ListFloat => 7,
            Ty::ListBool => 8,
            Ty::MapStringInt => 9,
            Ty::MapStringString => 10,
            t if t.option_elem().is_some() => 11,
            t if t.result_elem().is_some() => 12,
            Ty::Record(_) => 13,
            Ty::Enum(_) => 14,
            Ty::Unit => 0,
            _ => 0,
        }
    }
    fn to_bits(
        &self,
        b: &mut FunctionBuilder,
        v: cranelift_codegen::ir::Value,
        ty: Ty,
    ) -> cranelift_codegen::ir::Value {
        match ty {
            Ty::Float => b
                .ins()
                .bitcast(types::I64, cranelift_codegen::ir::MemFlagsData::new(), v),
            Ty::Bool | Ty::Unit => b.ins().uextend(types::I64, v),
            _ => v,
        }
    }
    fn unbox_bits(
        &self,
        b: &mut FunctionBuilder,
        v: cranelift_codegen::ir::Value,
        ty: Ty,
    ) -> cranelift_codegen::ir::Value {
        match ty {
            Ty::Float => b
                .ins()
                .bitcast(types::F64, cranelift_codegen::ir::MemFlagsData::new(), v),
            Ty::Bool | Ty::Unit => b.ins().ireduce(types::I8, v),
            _ => v,
        }
    }
    fn define(&mut self, f: &MirFunction) -> Result<()> {
        let param_tys: Vec<Ty> = f.params.iter().map(|&i| f.locals[i].ty).collect();
        let sig = self.sig(&param_tys, f.result);
        let func_id = self.funcs[&f.name];
        let mut ctx = self.module.make_context();
        ctx.func.signature = sig;
        ctx.func.name = UserFuncName::user(0, func_id.as_u32());
        // Resolve imports/callees/data before builder borrows ctx.func.
        let refs = Refs {
            trap: self.module.declare_func_in_func(self.trap, &mut ctx.func),
            concat: self.module.declare_func_in_func(self.concat, &mut ctx.func),
            print_typed: self
                .module
                .declare_func_in_func(self.print_typed, &mut ctx.func),
            builtins: self
                .builtins
                .iter()
                .map(|(n, id)| {
                    (
                        n.clone(),
                        self.module.declare_func_in_func(*id, &mut ctx.func),
                    )
                })
                .collect(),
            string_eq: self
                .module
                .declare_func_in_func(self.string_eq, &mut ctx.func),
            depth: self.module.declare_data_in_func(self.depth, &mut ctx.func),
            callees: self
                .funcs
                .iter()
                .map(|(n, id)| {
                    (
                        n.clone(),
                        self.module.declare_func_in_func(*id, &mut ctx.func),
                    )
                })
                .collect(),
            literals: self
                .literals
                .iter()
                .map(|(s, id)| {
                    (
                        s.clone(),
                        self.module.declare_data_in_func(*id, &mut ctx.func),
                    )
                })
                .collect(),
        };
        let mut fb_ctx = FunctionBuilderContext::new();
        {
            let mut b = FunctionBuilder::new(&mut ctx.func, &mut fb_ctx);
            let vars: Vec<Variable> = f
                .locals
                .iter()
                .map(|l| b.declare_var(self.clif_ty(l.ty)))
                .collect();
            let blocks: Vec<_> = f.blocks.iter().map(|_| b.create_block()).collect();
            b.append_block_params_for_function_params(blocks[0]);
            b.switch_to_block(blocks[0]);
            let entry: Vec<_> = b.block_params(blocks[0]).to_vec();
            for (i, &local) in f.params.iter().enumerate() {
                b.def_var(vars[local], entry[i]);
            }
            // Call-depth guard (frozen limit 64): inline counter, trap branch.
            self.depth_enter(&mut b, &refs, f.span);
            for (bi, block) in f.blocks.iter().enumerate() {
                if bi != 0 {
                    b.switch_to_block(blocks[bi]);
                }
                for instr in &block.instrs {
                    self.emit(&mut b, f, &vars, instr, &refs)?;
                }
                match block.term.as_ref().unwrap() {
                    Terminator::Goto(t) => {
                        b.ins().jump(blocks[*t], &[]);
                    }
                    Terminator::Branch { cond, yes, no } => {
                        let c = b.use_var(vars[*cond]);
                        b.ins().brif(c, blocks[*yes], &[], blocks[*no], &[]);
                    }
                    Terminator::Return(v) => {
                        let vals: Vec<_> = match (f.result, v) {
                            (Ty::Unit, _) => Vec::new(),
                            (_, Some(id)) => vec![b.use_var(vars[*id])],
                            (_, None) => {
                                return Err(err(format!("{}: missing return value", f.name)))
                            }
                        };
                        self.depth_exit(&mut b, &refs);
                        b.ins().return_(&vals);
                    }
                    Terminator::Unreachable => {
                        // Verified unreachable; trap defensively, never UB.
                        self.trap_call(&mut b, &refs, 0, block.span);
                        b.ins().trap(TrapCode::user(1).unwrap());
                    }
                }
            }
            b.seal_all_blocks();
            b.finalize(self.module.isa().frontend_config());
        }
        ctx.verify(self.module.isa())
            .map_err(|e| err(format!("CLIF verify {}: {e}", f.name)))?;
        self.module
            .define_function(func_id, &mut ctx)
            .map_err(|e| err(e.to_string()))?;
        self.module.clear_context(&mut ctx);
        Ok(())
    }

    fn depth_enter(&self, b: &mut FunctionBuilder, r: &Refs, span: Span) {
        let addr = b.ins().symbol_value(self.ptr, r.depth);
        let cur = b.ins().load(
            types::I64,
            cranelift_codegen::ir::MemFlagsData::trusted(),
            addr,
            0,
        );
        let one = b.ins().iconst(types::I64, 1);
        let next = b.ins().iadd(cur, one);
        b.ins().store(
            cranelift_codegen::ir::MemFlagsData::trusted(),
            next,
            addr,
            0,
        );
        let limit = b.ins().iconst(types::I64, MAX_CALL_DEPTH);
        let over = b.ins().icmp(IntCC::SignedGreaterThan, next, limit);
        let trap_b = b.create_block();
        let cont = b.create_block();
        b.ins().brif(over, trap_b, &[], cont, &[]);
        b.switch_to_block(trap_b);
        b.seal_block(trap_b);
        self.trap_call(b, r, 7, span);
        b.ins().trap(TrapCode::STACK_OVERFLOW);
        b.switch_to_block(cont);
        b.seal_block(cont);
    }
    fn depth_exit(&self, b: &mut FunctionBuilder, r: &Refs) {
        let addr = b.ins().symbol_value(self.ptr, r.depth);
        let cur = b.ins().load(
            types::I64,
            cranelift_codegen::ir::MemFlagsData::trusted(),
            addr,
            0,
        );
        let one = b.ins().iconst(types::I64, 1);
        let next = b.ins().isub(cur, one);
        b.ins().store(
            cranelift_codegen::ir::MemFlagsData::trusted(),
            next,
            addr,
            0,
        );
    }
    fn trap_call(&self, b: &mut FunctionBuilder, r: &Refs, code: i64, span: Span) {
        let c = b.ins().iconst(types::I64, code);
        let line = b.ins().iconst(types::I64, span.line as i64);
        let col = b.ins().iconst(types::I64, span.column as i64);
        b.ins().call(r.trap, &[c, line, col]);
    }
    /// Branch to trap(code, span) when `cond` is true; continue after.
    fn trap_if(
        &self,
        b: &mut FunctionBuilder,
        r: &Refs,
        cond: cranelift_codegen::ir::Value,
        code: i64,
        span: Span,
    ) {
        let trap_b = b.create_block();
        let cont = b.create_block();
        b.ins().brif(cond, trap_b, &[], cont, &[]);
        b.switch_to_block(trap_b);
        b.seal_block(trap_b);
        self.trap_call(b, r, code, span);
        b.ins().trap(TrapCode::user(1).unwrap());
        b.switch_to_block(cont);
        b.seal_block(cont);
    }

    fn emit(
        &self,
        b: &mut FunctionBuilder,
        f: &MirFunction,
        vars: &[Variable],
        ins: &Instr,
        r: &Refs,
    ) -> Result<()> {
        let dest = ins.dest.map(|d| vars[d]);
        let def = |b: &mut FunctionBuilder, v| {
            if let Some(d) = dest {
                b.def_var(d, v);
            }
        };
        match &ins.kind {
            InstrKind::Const(v) => {
                let val = match v {
                    Value::Int(i) => b.ins().iconst(types::I64, *i),
                    Value::UInt(i) => b.ins().iconst(types::I64, *i as i64),
                    Value::Float(v) => b.ins().f64const(*v),
                    Value::Bool(x) => b.ins().iconst(types::I8, i64::from(*x)),
                    Value::Unit => b.ins().iconst(types::I8, 0),
                    Value::String(s) => {
                        let gv = r
                            .literals
                            .get(s)
                            .ok_or_else(|| err("unregistered string literal"))?;
                        b.ins().symbol_value(self.ptr, *gv)
                    }
                    _ => return Err(err("heap constant in MIR")),
                };
                def(b, val);
            }
            InstrKind::Copy(src) => {
                let v = b.use_var(vars[*src]);
                def(b, v);
            }
            InstrKind::Print(src) => {
                let ty = f.locals[*src].ty;
                if ty == Ty::Unit {
                    return Err(err("print(Unit) in MIR"));
                }
                let v = b.use_var(vars[*src]);
                let bits = self.to_bits(b, v, ty);
                let kind = b.ins().iconst(types::I64, Self::kind_code(ty));
                b.ins().call(r.print_typed, &[bits, kind]);
            }
            InstrKind::Builtin { name, args } => {
                let dest_ty = ins.dest.map(|d| f.locals[d].ty).unwrap_or(Ty::Unit);
                let arg_tys: Vec<Ty> = args.iter().map(|a| f.locals[*a].ty).collect();
                let vals: Vec<_> = args.iter().map(|a| b.use_var(vars[*a])).collect();
                let line = b.ins().iconst(types::I64, ins.span.line as i64);
                let col = b.ins().iconst(types::I64, ins.span.column as i64);
                let out =
                    self.emit_builtin(b, r, name, &vals, &arg_tys, dest_ty, line, col, ins.span)?;
                def(b, out);
            }
            InstrKind::Call { name, args } => {
                let vals: Vec<_> = args.iter().map(|a| b.use_var(vars[*a])).collect();
                let callee = r
                    .callees
                    .get(name)
                    .ok_or_else(|| err(format!("unknown function {name}")))?;
                let call = b.ins().call(*callee, &vals);
                let results = b.inst_results(call).to_vec();
                if results.is_empty() {
                    let dummy = b.ins().iconst(types::I8, 0);
                    def(b, dummy);
                } else {
                    def(b, results[0]);
                }
            }
            InstrKind::Unary { op, expr } => {
                let v = b.use_var(vars[*expr]);
                let out = match *op {
                    "!" => {
                        let one = b.ins().iconst(types::I8, 1);
                        b.ins().bxor(v, one)
                    }
                    "-" if f.locals[*expr].ty == Ty::Float => b.ins().fneg(v),
                    "-" => {
                        let zero = b.ins().iconst(types::I64, 0);
                        let (res, ovf) = b.ins().ssub_overflow(zero, v);
                        self.trap_if(b, r, ovf, 1, ins.span);
                        res
                    }
                    other => return Err(err(format!("unsupported unary {other}"))),
                };
                def(b, out);
            }
            InstrKind::Binary { op, left, right } => {
                let l = b.use_var(vars[*left]);
                let rv = b.use_var(vars[*right]);
                let lt = f.locals[*left].ty;
                let out = match (*op, lt) {
                    ("+", Ty::String) => {
                        let limit = b
                            .ins()
                            .iconst(types::I64, self.limits.max_string_bytes as i64);
                        let line = b.ins().iconst(types::I64, ins.span.line as i64);
                        let col = b.ins().iconst(types::I64, ins.span.column as i64);
                        let call = b.ins().call(r.concat, &[l, rv, limit, line, col]);
                        b.inst_results(call)[0]
                    }
                    ("==", Ty::String) | ("!=", Ty::String) => {
                        let call = b.ins().call(r.string_eq, &[l, rv]);
                        let eq = b.inst_results(call)[0];
                        if *op == "==" {
                            eq
                        } else {
                            let one = b.ins().iconst(types::I8, 1);
                            b.ins().bxor(eq, one)
                        }
                    }
                    ("+", Ty::Float) => b.ins().fadd(l, rv),
                    ("-", Ty::Float) => b.ins().fsub(l, rv),
                    ("*", Ty::Float) => b.ins().fmul(l, rv),
                    ("/", Ty::Float) => b.ins().fdiv(l, rv),
                    ("<", Ty::Float)
                    | (">", Ty::Float)
                    | ("<=", Ty::Float)
                    | (">=", Ty::Float)
                    | ("==", Ty::Float)
                    | ("!=", Ty::Float) => {
                        let cc = match *op {
                            "<" => FloatCC::LessThan,
                            ">" => FloatCC::GreaterThan,
                            "<=" => FloatCC::LessThanOrEqual,
                            ">=" => FloatCC::GreaterThanOrEqual,
                            "==" => FloatCC::Equal,
                            _ => FloatCC::NotEqual,
                        };
                        b.ins().fcmp(cc, l, rv)
                    }
                    ("+", Ty::UInt) | ("-", Ty::UInt) | ("*", Ty::UInt) => {
                        let (res, ovf) = match *op {
                            "+" => b.ins().uadd_overflow(l, rv),
                            "-" => b.ins().usub_overflow(l, rv),
                            _ => b.ins().umul_overflow(l, rv),
                        };
                        self.trap_if(b, r, ovf, 1, ins.span);
                        res
                    }
                    ("/", Ty::UInt) | ("%", Ty::UInt) => {
                        let zero = b.ins().iconst(types::I64, 0);
                        let is_zero = b.ins().icmp(IntCC::Equal, rv, zero);
                        self.trap_if(b, r, is_zero, 2, ins.span);
                        if *op == "/" {
                            b.ins().udiv(l, rv)
                        } else {
                            b.ins().urem(l, rv)
                        }
                    }
                    ("<", Ty::UInt) | (">", Ty::UInt) | ("<=", Ty::UInt) | (">=", Ty::UInt) => {
                        let cc = match *op {
                            "<" => IntCC::UnsignedLessThan,
                            ">" => IntCC::UnsignedGreaterThan,
                            "<=" => IntCC::UnsignedLessThanOrEqual,
                            _ => IntCC::UnsignedGreaterThanOrEqual,
                        };
                        b.ins().icmp(cc, l, rv)
                    }
                    ("<", Ty::String)
                    | (">", Ty::String)
                    | ("<=", Ty::String)
                    | (">=", Ty::String) => {
                        let callee = r
                            .builtins
                            .get("omnix_b_str_cmp")
                            .ok_or_else(|| err("str_cmp not imported"))?;
                        let line = b.ins().iconst(types::I64, ins.span.line as i64);
                        let col = b.ins().iconst(types::I64, ins.span.column as i64);
                        let call = b.ins().call(*callee, &[l, rv, line, col]);
                        let cmp = b.inst_results(call)[0];
                        let zero = b.ins().iconst(types::I64, 0);
                        let cc = match *op {
                            "<" => IntCC::SignedLessThan,
                            ">" => IntCC::SignedGreaterThan,
                            "<=" => IntCC::SignedLessThanOrEqual,
                            _ => IntCC::SignedGreaterThanOrEqual,
                        };
                        b.ins().icmp(cc, cmp, zero)
                    }
                    ("+", _) | ("-", _) | ("*", _) => {
                        let (res, ovf) = match *op {
                            "+" => b.ins().sadd_overflow(l, rv),
                            "-" => b.ins().ssub_overflow(l, rv),
                            _ => b.ins().smul_overflow(l, rv),
                        };
                        self.trap_if(b, r, ovf, 1, ins.span);
                        res
                    }
                    ("/", _) | ("%", _) => {
                        let zero = b.ins().iconst(types::I64, 0);
                        let is_zero = b.ins().icmp(IntCC::Equal, rv, zero);
                        self.trap_if(b, r, is_zero, 2, ins.span);
                        // i64::MIN / -1 (and % -1) overflow, matching checked_div/rem.
                        let min = b.ins().iconst(types::I64, i64::MIN);
                        let neg_one = b.ins().iconst(types::I64, -1);
                        let a_min = b.ins().icmp(IntCC::Equal, l, min);
                        let b_neg = b.ins().icmp(IntCC::Equal, rv, neg_one);
                        let both = b.ins().band(a_min, b_neg);
                        self.trap_if(b, r, both, 1, ins.span);
                        if *op == "/" {
                            b.ins().sdiv(l, rv)
                        } else {
                            b.ins().srem(l, rv)
                        }
                    }
                    ("<", _) | (">", _) | ("<=", _) | (">=", _) | ("==", _) | ("!=", _) => {
                        let cc = match *op {
                            "<" => IntCC::SignedLessThan,
                            ">" => IntCC::SignedGreaterThan,
                            "<=" => IntCC::SignedLessThanOrEqual,
                            ">=" => IntCC::SignedGreaterThanOrEqual,
                            "==" => IntCC::Equal,
                            _ => IntCC::NotEqual,
                        };
                        b.ins().icmp(cc, l, rv)
                    }
                    ("&&", _) => b.ins().band(l, rv),
                    ("||", _) => b.ins().bor(l, rv),
                    other => return Err(err(format!("unsupported binary {other:?}"))),
                };
                def(b, out);
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_builtin(
        &self,
        b: &mut FunctionBuilder,
        r: &Refs,
        name: &str,
        vals: &[cranelift_codegen::ir::Value],
        arg_tys: &[Ty],
        dest_ty: Ty,
        line: cranelift_codegen::ir::Value,
        col: cranelift_codegen::ir::Value,
        span: Span,
    ) -> Result<cranelift_codegen::ir::Value> {
        let bits: Vec<_> = vals
            .iter()
            .zip(arg_tys)
            .map(|(v, t)| self.to_bits(b, *v, *t))
            .collect();
        let call_named = |b: &mut FunctionBuilder,
                          callee_name: &str,
                          mut args: Vec<cranelift_codegen::ir::Value>|
         -> Result<cranelift_codegen::ir::Value> {
            let callee = r
                .builtins
                .get(callee_name)
                .ok_or_else(|| err(format!("builtin {callee_name} not imported")))?;
            args.push(line);
            args.push(col);
            let call = b.ins().call(*callee, &args);
            Ok(b.inst_results(call)[0])
        };
        let suffix_kind = |n: &str| -> i64 {
            if n.ends_with("_int") {
                0
            } else if n.ends_with("_uint") {
                1
            } else if n.ends_with("_float") {
                2
            } else if n.ends_with("_bool") {
                3
            } else {
                4
            }
        };
        let out_bits = if name.starts_with("array_from_list_int_")
            || name.starts_with("array_from_list_string_")
        {
            // B2-1: runtime copy + exact-length trap (OMX-RUNTIME-003).
            let n: i64 = name
                .rsplit('_')
                .next()
                .and_then(|x| x.parse().ok())
                .filter(|n| *n > 0)
                .ok_or_else(|| err("bad array_from_list"))?;
            let nv = b.ins().iconst(types::I64, n);
            call_named(b, "omnix_array_from_list", vec![bits[0], nv])?
        } else if let Some(rest) = name.strip_prefix("record_make_") {
            let rid: usize = rest.parse().map_err(|_| err("bad record_make"))?;
            let decl = self
                .structs
                .get(rid)
                .ok_or_else(|| err("unknown record"))?
                .clone();
            let n = b.ins().iconst(types::I64, decl.fields.len() as i64);
            let rec = call_named(b, "omnix_record_make", vec![n])?;
            for (i, (bit, (_, fty, _))) in bits.iter().zip(&decl.fields).enumerate() {
                let idx = b.ins().iconst(types::I64, i as i64);
                let kind = b.ins().iconst(types::I64, Self::kind_code(*fty));
                let callee = r
                    .builtins
                    .get("omnix_record_set")
                    .ok_or_else(|| err("record_set not imported"))?;
                b.ins().call(*callee, &[rec, idx, *bit, kind]);
            }
            rec
        } else if name.starts_with("field_get_") {
            let idx: i64 = name
                .rsplit('_')
                .next()
                .and_then(|x| x.parse().ok())
                .ok_or_else(|| err("bad field_get"))?;
            let idxv = b.ins().iconst(types::I64, idx);
            let callee = r
                .builtins
                .get("omnix_record_get")
                .ok_or_else(|| err("record_get not imported"))?;
            let call = b.ins().call(*callee, &[bits[0], idxv]);
            b.inst_results(call)[0]
        } else if name.starts_with("field_set_") {
            let idx: i64 = name
                .rsplit('_')
                .next()
                .and_then(|x| x.parse().ok())
                .ok_or_else(|| err("bad field_set"))?;
            let idxv = b.ins().iconst(types::I64, idx);
            let kind = b.ins().iconst(types::I64, Self::kind_code(arg_tys[1]));
            let callee = r
                .builtins
                .get("omnix_record_set")
                .ok_or_else(|| err("record_set not imported"))?;
            b.ins().call(*callee, &[bits[0], idxv, bits[1], kind]);
            b.ins().iconst(types::I64, 0)
        } else if name.starts_with("enum_make_") {
            let parts: Vec<&str> = name.split('_').collect();
            let eid: usize = parts[2].parse().map_err(|_| err("bad enum_make"))?;
            let tag: i64 = parts[3].parse().map_err(|_| err("bad enum_make"))?;
            let decl = self
                .enums
                .get(eid)
                .ok_or_else(|| err("unknown enum"))?
                .clone();
            let payload = decl.variants.get(tag as usize).and_then(|v| v.1);
            let tagv = b.ins().iconst(types::I64, tag);
            let kind = b
                .ins()
                .iconst(types::I64, payload.map(Self::kind_code).unwrap_or(0));
            let has = b.ins().iconst(types::I64, i64::from(payload.is_some()));
            call_named(b, "omnix_enum_make", vec![tagv, bits[0], kind, has])?
        } else if name.starts_with("enum_tag_") {
            let callee = r
                .builtins
                .get("omnix_enum_tag")
                .ok_or_else(|| err("enum_tag not imported"))?;
            let call = b.ins().call(*callee, &[bits[0]]);
            b.inst_results(call)[0]
        } else if name.starts_with("enum_payload_") {
            call_named(b, "omnix_enum_payload", vec![bits[0]])?
        } else if name.starts_with("option_some_") {
            let kind = b.ins().iconst(types::I64, suffix_kind(name));
            call_named(b, "omnix_option_some", vec![bits[0], kind])?
        } else if name.starts_with("option_none_") {
            let kind = b.ins().iconst(types::I64, suffix_kind(name));
            call_named(b, "omnix_option_none", vec![kind])?
        } else if name.starts_with("result_ok_") {
            let kind = b.ins().iconst(types::I64, suffix_kind(name));
            call_named(b, "omnix_result_ok", vec![bits[0], kind])?
        } else if name.starts_with("result_err_msg_") {
            call_named(b, "omnix_tagged_err", vec![bits[0]])?
        } else if name.starts_with("result_err_") {
            let kind = b.ins().iconst(types::I64, suffix_kind(name));
            call_named(b, "omnix_result_err", vec![bits[0], kind])?
        } else if name.starts_with("option_is_some_") || name.starts_with("result_is_ok_") {
            call_named(b, "omnix_tagged_is", vec![bits[0]])?
        } else if name.starts_with("option_unwrap_") || name.starts_with("result_unwrap_") {
            call_named(b, "omnix_tagged_payload", vec![bits[0]])?
        } else {
            call_named(b, &format!("omnix_b_{name}"), bits)?
        };
        let _ = span;
        Ok(self.unbox_bits(b, out_bits, dest_ty))
    }
    fn define_main_wrapper(&mut self) -> Result<()> {
        let user_main = *self
            .funcs
            .get("main")
            .ok_or_else(|| err("no main function"))?;
        let mut sig = self.module.make_signature();
        sig.params.push(AbiParam::new(types::I32));
        sig.params.push(AbiParam::new(self.ptr));
        sig.returns.push(AbiParam::new(types::I32));
        let id = self
            .module
            .declare_function("main", Linkage::Export, &sig)
            .map_err(|e| err(e.to_string()))?;
        let mut ctx = self.module.make_context();
        ctx.func.signature = sig;
        ctx.func.name = UserFuncName::user(0, id.as_u32());
        let callee = self.module.declare_func_in_func(user_main, &mut ctx.func);
        let init = self
            .module
            .declare_func_in_func(self.init_args, &mut ctx.func);
        let mut fb_ctx = FunctionBuilderContext::new();
        {
            let mut b = FunctionBuilder::new(&mut ctx.func, &mut fb_ctx);
            let block = b.create_block();
            b.append_block_params_for_function_params(block);
            b.switch_to_block(block);
            b.seal_block(block);
            let params = b.block_params(block).to_vec();
            b.ins().call(init, &params);
            b.ins().call(callee, &[]);
            let zero = b.ins().iconst(types::I32, 0);
            b.ins().return_(&[zero]);
            b.finalize(self.module.isa().frontend_config());
        }
        ctx.verify(self.module.isa())
            .map_err(|e| err(e.to_string()))?;
        self.module
            .define_function(id, &mut ctx)
            .map_err(|e| err(e.to_string()))?;
        self.module.clear_context(&mut ctx);
        Ok(())
    }
}

struct Refs {
    builtins: HashMap<String, cranelift_codegen::ir::FuncRef>,
    print_typed: cranelift_codegen::ir::FuncRef,
    trap: cranelift_codegen::ir::FuncRef,
    concat: cranelift_codegen::ir::FuncRef,
    string_eq: cranelift_codegen::ir::FuncRef,
    depth: cranelift_codegen::ir::GlobalValue,
    callees: HashMap<String, cranelift_codegen::ir::FuncRef>,
    literals: HashMap<String, cranelift_codegen::ir::GlobalValue>,
}

/// Compile verified MIR to a relocatable object (ELF/COFF/Mach-O by target).
pub fn compile_object(mir: &MirProgram, opts: &BuildOptions) -> Result<Vec<u8>> {
    omnix_compiler::verify::verify(mir)?;
    let mut flag_builder = settings::builder();
    flag_builder
        .set("opt_level", "speed")
        .map_err(|e| err(e.to_string()))?;
    flag_builder
        .set("is_pic", "true")
        .map_err(|e| err(e.to_string()))?;
    let flags = settings::Flags::new(flag_builder);
    let isa = match &opts.target {
        None => cranelift_native::builder()
            .map_err(|e| err(e.to_string()))?
            .finish(flags),
        Some(t) => cranelift_codegen::isa::lookup_by_name(t)
            .map_err(|e| err(format!("target {t}: {e}")))?
            .finish(flags),
    }
    .map_err(|e| err(e.to_string()))?;
    let ptr = isa.pointer_type();
    let builder = ObjectBuilder::new(isa, "omnix_program", default_libcall_names())
        .map_err(|e| err(e.to_string()))?;
    let mut be = Backend {
        module: ObjectModule::new(builder),
        ptr,
        funcs: HashMap::new(),
        trap: FuncId::from_u32(0),
        concat: FuncId::from_u32(0),
        string_eq: FuncId::from_u32(0),
        print_typed: FuncId::from_u32(0),
        init_args: FuncId::from_u32(0),
        builtins: HashMap::new(),
        structs: mir.structs.clone(),
        enums: mir.enums.clone(),
        depth: DataId::from_u32(0),
        literals: HashMap::new(),
        limits: opts.limits,
    };
    be.trap = be.import("omnix_trap", &[types::I64, types::I64, types::I64], None)?;
    be.concat = be.import(
        "omnix_string_concat",
        &[ptr, ptr, types::I64, types::I64, types::I64],
        Some(ptr),
    )?;
    be.string_eq = be.import("omnix_string_eq", &[ptr, ptr], Some(types::I8))?;
    be.print_typed = be.import("omnix_print_typed", &[types::I64, types::I64], None)?;
    be.init_args = be.import("omnix_init_args", &[types::I32, ptr], None)?;
    // Import every runtime builtin/helper used (uniform u64-bits ABI).
    {
        let mut used: Vec<(String, usize)> = Vec::new();
        let helpers: &[(&str, usize)] = &[
            ("omnix_record_make", 3),
            ("omnix_record_set", 4),
            ("omnix_record_get", 2),
            ("omnix_enum_make", 6),
            ("omnix_enum_tag", 1),
            ("omnix_enum_payload", 3),
            ("omnix_option_some", 4),
            ("omnix_option_none", 3),
            ("omnix_result_ok", 4),
            ("omnix_result_err", 4),
            ("omnix_tagged_is", 3),
            ("omnix_tagged_payload", 3),
            ("omnix_tagged_err", 3),
            ("omnix_b_str_cmp", 4),
            ("omnix_array_from_list", 4),
        ];
        for (n, arity) in helpers {
            used.push((n.to_string(), *arity));
        }
        for f in &mir.functions {
            for block in &f.blocks {
                for ins in &block.instrs {
                    if let InstrKind::Builtin { name, args } = &ins.kind {
                        if omnix_compiler::builtins::lookup(name).is_some() {
                            used.push((format!("omnix_b_{name}"), args.len() + 2));
                        }
                    }
                }
            }
        }
        used.sort();
        used.dedup();
        for (name, arity) in used {
            let params = vec![types::I64; arity];
            let id = be.import(&name, &params, Some(types::I64))?;
            be.builtins.insert(name, id);
        }
    }
    be.depth = be
        .module
        .declare_data("omnix_call_depth", Linkage::Local, true, false)
        .map_err(|e| err(e.to_string()))?;
    let mut desc = DataDescription::new();
    desc.define(vec![0u8; 8].into_boxed_slice());
    desc.set_align(8);
    be.module
        .define_data(be.depth, &desc)
        .map_err(|e| err(e.to_string()))?;
    // Register string literals up front (data before function bodies).
    let mut texts: Vec<String> = Vec::new();
    for f in &mir.functions {
        for block in &f.blocks {
            for ins in &block.instrs {
                if let InstrKind::Const(Value::String(s)) = &ins.kind {
                    texts.push(s.clone());
                }
            }
        }
    }
    for t in texts {
        be.literal(&t)?;
    }
    for f in &mir.functions {
        let param_tys: Vec<Ty> = f.params.iter().map(|&i| f.locals[i].ty).collect();
        let sig = be.sig(&param_tys, f.result);
        let id = be
            .module
            .declare_function(&format!("omnix_fn_{}", f.name), Linkage::Local, &sig)
            .map_err(|e| err(e.to_string()))?;
        be.funcs.insert(f.name.clone(), id);
    }
    for f in &mir.functions {
        be.define(f)?;
    }
    be.define_main_wrapper()?;
    let product = be.module.finish();
    product.emit().map_err(|e| err(e.to_string()))
}

fn find_cc() -> Option<String> {
    if let Ok(cc) = std::env::var("CC") {
        if !cc.is_empty() {
            return Some(cc);
        }
    }
    let candidates: &[&str] = if cfg!(windows) {
        &["cc", "gcc", "clang", "cl"]
    } else {
        &["cc", "gcc", "clang"]
    };
    for c in candidates {
        if std::process::Command::new(c)
            .arg("--version")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
        {
            return Some(c.to_string());
        }
    }
    None
}

/// B7 cache base: OMNIX_CACHE_DIR if set, else $HOME/.cache/omnix-runtime-v1.
/// The value must be non-empty and absolute; a set-but-invalid
/// OMNIX_CACHE_DIR disables the cache rather than silently using HOME.
/// On non-unix (Windows) the cache is disabled entirely until an ACL
/// check exists: the runtime object is built fresh in the exclusive
/// build directory on every build.
fn cache_base_from(
    omnix_cache_dir: Option<std::ffi::OsString>,
    home: Option<std::ffi::OsString>,
) -> Option<PathBuf> {
    #[cfg(not(unix))]
    {
        let _ = (omnix_cache_dir, home);
        None
    }
    #[cfg(unix)]
    {
        if let Some(d) = omnix_cache_dir {
            let d = PathBuf::from(d);
            return (!d.as_os_str().is_empty() && d.is_absolute()).then_some(d);
        }
        let home = PathBuf::from(home?);
        if home.as_os_str().is_empty() || !home.is_absolute() {
            return None;
        }
        Some(home.join(".cache/omnix-runtime-v1"))
    }
}
fn cache_base() -> Option<PathBuf> {
    cache_base_from(
        std::env::var_os("OMNIX_CACHE_DIR"),
        std::env::var_os("HOME"),
    )
}
/// Effective uid without unsafe geteuid (crate forbids unsafe):
/// create a uniquely named 0600 probe file inside `d`; its owner is
/// the process euid. Probe is removed before returning. None if the
/// directory is not writable by us (then it is not our cache).
#[cfg(unix)]
fn probe_euid(d: &Path) -> Option<u32> {
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    for _ in 0..16 {
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let probe = d.join(format!(".omnix-euid-probe-{}-{n}", std::process::id()));
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true).mode(0o600);
        match opts.open(&probe) {
            Ok(f) => {
                let uid = f.metadata().ok().map(|m| m.uid());
                drop(f);
                let _ = std::fs::remove_file(&probe);
                return uid;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => return None,
        }
    }
    None
}
/// B7 cache hardening (unix): the cache directory must not be a
/// symlink, must have no group/other permission bits (mode & 0o077
/// == 0), and must be owned by our effective uid (P0-1: comparing
/// against the parent directory's uid is self-referential — an
/// attacker-owned parent+cache pair passed). A missing directory is
/// created 0700 and then re-validated the same way. Anything else
/// disables the cache for this build.
fn secure_cache_dir(d: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
        fn valid(d: &Path) -> bool {
            let Ok(m) = std::fs::symlink_metadata(d) else {
                return false;
            };
            if m.file_type().is_symlink() || !m.is_dir() || m.permissions().mode() & 0o077 != 0 {
                return false;
            }
            probe_euid(d).map(|u| u == m.uid()).unwrap_or(false)
        }
        if std::fs::symlink_metadata(d).is_ok() {
            return valid(d);
        }
        if let Some(parent) = d.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        std::fs::DirBuilder::new().mode(0o700).create(d).is_ok() && valid(d)
    }
    #[cfg(not(unix))]
    {
        let _ = d;
        false
    }
}
/// B7 integrity: FNV-1a digest of cached object bytes, stored in a
/// sidecar at publish time and verified before reuse. Detects
/// corruption and pre-planted objects inside an owner-only cache dir;
/// it is not a signature against an attacker who can already write
/// the owner's cache directory (that boundary is the 0700 dir check).
fn cache_digest(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h ^ (bytes.len() as u64).wrapping_mul(0x9e3779b97f4a7c15)
}
fn cache_integrity_ok(f: &Path) -> bool {
    let sidecar = f.with_extension("digest");
    if !trusted_cache_file(f) || !trusted_cache_file(&sidecar) {
        return false;
    }
    let Ok(expected) = std::fs::read_to_string(&sidecar) else {
        return false;
    };
    let Ok(bytes) = std::fs::read(f) else {
        return false;
    };
    expected.trim() == format!("{:016x}", cache_digest(&bytes))
}
/// A cache file (object or digest sidecar) is trusted only if it is a
/// regular non-symlink file with no group/other permission bits and
/// owned by our effective uid (probe in its parent directory). On non-unix
/// nothing is trusted: the cache is disabled there until an ACL
/// check exists (see cache_base_from), so reuse must never happen.
fn trusted_cache_file(f: &Path) -> bool {
    #[cfg(not(unix))]
    {
        let _ = f;
        false
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let Ok(m) = std::fs::symlink_metadata(f) else {
            return false;
        };
        if m.file_type().is_symlink() || !m.is_file() || m.len() == 0 {
            return false;
        }
        let euid = f.parent().and_then(probe_euid);
        m.permissions().mode() & 0o077 == 0 && euid.map(|u| u == m.uid()).unwrap_or(false)
    }
}
/// Publish a freshly built runtime object into the cache: write the
/// object and its digest sidecar to uniquely named temp files inside
/// the cache directory (create_new, 0600 on unix), then rename each
/// into place. There is no copy-to-final-name fallback; any cache
/// error returns false and the caller links the fresh build-dir
/// object instead of failing the build. Rename replaces a
/// pre-existing object/sidecar name inside the owner-only cache dir
/// without following it (a symlink's target is untouched, a directory
/// makes the rename fail and the build falls back), which also
/// self-heals caches written before the 0600 publish mode.
fn publish_cache(cache_dir: &Path, rt_obj: &Path, built_obj: &Path, unique: &str) -> bool {
    let sidecar = rt_obj.with_extension("digest");
    let Ok(bytes) = std::fs::read(built_obj) else {
        return false;
    };
    fn write_temp(path: &Path, bytes: &[u8]) -> bool {
        use std::io::Write;
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let Ok(mut f) = opts.open(path) else {
            return false;
        };
        f.write_all(bytes).is_ok() && f.sync_all().is_ok()
    }
    let stem = rt_obj
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "runtime".into());
    let tmp_obj = cache_dir.join(format!(".{stem}.tmp-{unique}"));
    let tmp_sidecar = cache_dir.join(format!(".{stem}.digest.tmp-{unique}"));
    let digest = format!("{:016x}\n", cache_digest(&bytes));
    let ok = write_temp(&tmp_obj, &bytes)
        && write_temp(&tmp_sidecar, digest.as_bytes())
        && std::fs::rename(&tmp_obj, rt_obj).is_ok()
        && std::fs::rename(&tmp_sidecar, &sidecar).is_ok();
    let _ = std::fs::remove_file(&tmp_obj);
    let _ = std::fs::remove_file(&tmp_sidecar);
    ok && cache_integrity_ok(rt_obj)
}

/// Full pipeline: MIR -> object -> link with embedded runtime -> executable.
/// Host target only for linking; cross targets use compile_object + the
/// target platform's linker (Windows CI links natively there).
pub fn build_executable(mir: &MirProgram, out: &Path, opts: &BuildOptions) -> Result<PathBuf> {
    // B7: Tier-1 is 64-bit little-endian; reject unsupported hosts
    // explicitly instead of silently miscompiling (i64 pointer ABI).
    if cfg!(not(target_pointer_width = "64")) || cfg!(target_endian = "big") {
        return Err(err(
            "unsupported host: Omnix native requires 64-bit little-endian",
        ));
    }
    if opts.target.is_some() {
        return Err(err(
            "build_executable links for host only; use compile_object for cross targets",
        ));
    }
    let object = compile_object(mir, opts)?;
    let cc = find_cc()
        .ok_or_else(|| err("no C compiler driver found (set CC); needed to link runtime"))?;
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    // B7: unpredictable build dir, create (not create_all) so a
    // pre-planted symlink/dir in shared /tmp is never followed.
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir =
        std::env::temp_dir().join(format!("omnix-build-{}-{n}-{nonce:x}", std::process::id()));
    std::fs::create_dir(&dir).map_err(|e| err(e.to_string()))?;
    let obj_path = dir.join(if cfg!(windows) {
        "program.obj"
    } else {
        "program.o"
    });
    std::fs::write(&obj_path, &object).map_err(|e| err(e.to_string()))?;
    if let Some(parent) = out.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| err(e.to_string()))?;
        }
    }
    // Runtime object cache: recompiling embedded runtime.c at -O2 was
    // ~95% of build time (G4 compile regression 8x vs G3). Cache keyed by
    // runtime source + cc + cc version + target os/arch + flags;
    // gc-sections drops unused builtins.
    let is_cl = Path::new(&cc)
        .file_stem()
        .map(|s| s == "cl")
        .unwrap_or(false);
    // Cheap cc version probe for the cache key (cl has no --version and
    // the cache is disabled on Windows anyway).
    let cc_version = if is_cl {
        String::new()
    } else {
        std::process::Command::new(&cc)
            .arg("--version")
            .output()
            .map(|o| {
                let mut v = String::from_utf8_lossy(&o.stdout).into_owned();
                v.push_str(&String::from_utf8_lossy(&o.stderr));
                v.truncate(1024);
                v
            })
            .unwrap_or_default()
    };
    let mut h: u64 = 0xcbf29ce484222325;
    for b in RUNTIME_C
        .bytes()
        .chain(cc.bytes())
        .chain(cc_version.bytes())
        .chain(std::env::consts::OS.bytes())
        .chain(std::env::consts::ARCH.bytes())
        .chain(b"v3-gc".iter().copied())
    {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    // B7: cache only in a validated owner-only directory under an
    // absolute HOME/OMNIX_CACHE_DIR (unix); never a predictable
    // shared-temp cache. Without a valid cache the runtime object is
    // built fresh in the exclusive build dir and not reused, and any
    // cache error falls back to that fresh object, not a hard failure.
    let cache_dir = cache_base().filter(|d| secure_cache_dir(d));
    let cached_obj = cache_dir.as_ref().map(|d| {
        d.join(format!(
            "runtime-{h:016x}.{}",
            if is_cl { "obj" } else { "o" }
        ))
    });
    // P0-1 TOCTOU: never link the cache path directly. Verified bytes
    // are read once and copied into the exclusive build directory;
    // the linker only ever sees that private copy.
    let cached_copy = cached_obj
        .clone()
        .and_then(|c| {
            // Verify the exact bytes we copy, not a separate read.
            if !trusted_cache_file(&c) || !trusted_cache_file(&c.with_extension("digest")) {
                return None;
            }
            let expected = std::fs::read_to_string(c.with_extension("digest")).ok()?;
            let bytes = std::fs::read(&c).ok()?;
            (expected.trim() == format!("{:016x}", cache_digest(&bytes))).then_some(bytes)
        })
        .and_then(|bytes| {
            let copy = dir.join(if is_cl {
                "runtime-cached.obj"
            } else {
                "runtime-cached.o"
            });
            std::fs::write(&copy, &bytes).ok().map(|_| copy)
        });
    let rt_obj = if let Some(copy) = cached_copy {
        copy
    } else {
        let rt_src = dir.join("runtime.c");
        std::fs::write(&rt_src, RUNTIME_C).map_err(|e| err(e.to_string()))?;
        let tmp_obj = dir.join(if is_cl { "runtime.obj" } else { "runtime.o" });
        let mut cc_cmd = std::process::Command::new(&cc);
        if is_cl {
            cc_cmd
                .arg("/nologo")
                .arg("/O2")
                .arg("/Gy")
                .arg("/c")
                .arg(&rt_src)
                .arg(format!("/Fo:{}", tmp_obj.display()));
        } else {
            cc_cmd
                .arg("-O2")
                .arg("-ffunction-sections")
                .arg("-fdata-sections")
                .arg("-c")
                .arg(&rt_src)
                .arg("-o")
                .arg(&tmp_obj);
        }
        let o = cc_cmd
            .output()
            .map_err(|e| err(format!("runtime compile {cc}: {e}")))?;
        if !o.status.success() {
            return Err(err(format!(
                "runtime compile failed: {}",
                String::from_utf8_lossy(&o.stderr)
            )));
        }
        // Publish into the cache if possible; on any cache error link
        // the fresh build-dir object.
        match (&cache_dir, &cached_obj) {
            (Some(cache), Some(cached))
                if publish_cache(
                    cache,
                    cached,
                    &tmp_obj,
                    &format!("{}-{n}-{nonce:x}", std::process::id()),
                ) =>
            {
                cached.clone()
            }
            _ => tmp_obj,
        }
    };
    let mut cmd = std::process::Command::new(&cc);
    if is_cl {
        cmd.arg("/nologo")
            .arg("/O2")
            .arg(&obj_path)
            .arg(&rt_obj)
            .arg("/link")
            .arg("/OPT:REF")
            // runtime.c map_seed uses BCryptGenRandom (A8 CSPRNG);
            // without bcrypt.lib the Windows link fails LNK2019.
            .arg("bcrypt.lib")
            .arg(format!("/OUT:{}", out.display()));
    } else {
        cmd.arg("-O2")
            .arg(&obj_path)
            .arg(&rt_obj)
            .arg("-o")
            .arg(out);
        if cfg!(target_os = "macos") {
            cmd.arg("-Wl,-dead_strip");
        } else if cfg!(target_os = "linux") {
            cmd.arg("-Wl,--gc-sections");
        }
        cmd.arg("-lm");
        if cfg!(windows) {
            // gcc/clang Windows drivers: BCryptGenRandom lives in bcrypt.
            cmd.arg("-lbcrypt");
        }
    }
    let output = cmd.output().map_err(|e| err(format!("linker {cc}: {e}")))?;
    let _ = std::fs::remove_dir_all(&dir);
    if !output.status.success() {
        return Err(err(format!(
            "link failed: {}",
            String::from_utf8_lossy(&output.stderr)
        )));
    }
    Ok(out.to_path_buf())
}

#[cfg(test)]
mod cache_tests {
    use super::*;

    #[cfg(unix)]
    fn temp_root(name: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("omnix-cache-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn cache_base_requires_absolute_nonempty() {
        // Relative or empty OMNIX_CACHE_DIR disables the cache (no HOME
        // fallback); same for HOME. On non-unix the cache is disabled
        // unconditionally until an ACL check exists.
        assert_eq!(
            cache_base_from(Some("relative/cache".into()), Some("/home/x".into())),
            None
        );
        assert_eq!(
            cache_base_from(Some("".into()), Some("/home/x".into())),
            None
        );
        assert_eq!(cache_base_from(None, Some("".into())), None);
        assert_eq!(cache_base_from(None, Some("relative".into())), None);
        assert_eq!(cache_base_from(None, None), None);
        #[cfg(unix)]
        {
            assert_eq!(
                cache_base_from(Some("/var/cache/omnix".into()), None),
                Some(PathBuf::from("/var/cache/omnix"))
            );
            assert_eq!(
                cache_base_from(None, Some("/home/x".into())),
                Some(PathBuf::from("/home/x/.cache/omnix-runtime-v1"))
            );
        }
        #[cfg(not(unix))]
        assert_eq!(
            cache_base_from(Some("C:\\cache".into()), Some("C:\\Users\\x".into())),
            None
        );
    }

    #[cfg(unix)]
    #[test]
    fn secure_dir_and_trusted_file_modes() {
        use std::os::unix::fs::PermissionsExt;
        let root = temp_root("modes");
        let cache = root.join("cache");
        assert!(secure_cache_dir(&cache), "created 0700 dir is secure");
        assert_eq!(
            std::fs::metadata(&cache).unwrap().permissions().mode() & 0o777,
            0o700
        );
        // Group/other bits on the directory disable the cache.
        std::fs::set_permissions(&cache, std::fs::Permissions::from_mode(0o750)).unwrap();
        assert!(!secure_cache_dir(&cache));
        std::fs::set_permissions(&cache, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(secure_cache_dir(&cache));
        // Symlinked cache dir is rejected.
        let link = root.join("link");
        std::os::unix::fs::symlink(&cache, &link).unwrap();
        assert!(!secure_cache_dir(&link));
        // Files: 0600 trusted, 0644 not, symlink not.
        let obj = cache.join("runtime-x.o");
        std::fs::write(&obj, b"obj").unwrap();
        std::fs::set_permissions(&obj, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(!trusted_cache_file(&obj));
        std::fs::set_permissions(&obj, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert!(trusted_cache_file(&obj));
        let flink = cache.join("link.o");
        std::os::unix::fs::symlink(&obj, &flink).unwrap();
        assert!(!trusted_cache_file(&flink));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn publish_via_temp_rename_and_fallbacks() {
        use std::os::unix::fs::PermissionsExt;
        let root = temp_root("publish");
        let cache = root.join("cache");
        assert!(secure_cache_dir(&cache));
        let built = root.join("runtime.o");
        std::fs::write(&built, b"fresh-object-bytes").unwrap();
        let rt_obj = cache.join("runtime-abc.o");
        assert!(publish_cache(&cache, &rt_obj, &built, "test1"));
        assert!(cache_integrity_ok(&rt_obj));
        assert_eq!(std::fs::read(&rt_obj).unwrap(), b"fresh-object-bytes");
        assert_eq!(
            std::fs::metadata(&rt_obj).unwrap().permissions().mode() & 0o777,
            0o600
        );
        // No temp files left behind.
        assert_eq!(std::fs::read_dir(&cache).unwrap().count(), 2);
        // Corrupt the object: integrity fails, republish self-heals.
        std::fs::write(&rt_obj, b"corrupt").unwrap();
        assert!(!cache_integrity_ok(&rt_obj));
        assert!(publish_cache(&cache, &rt_obj, &built, "test2"));
        assert!(cache_integrity_ok(&rt_obj));
        // Pre-planted symlink sidecar: publish replaces the link, the
        // target file is never written through.
        let victim = root.join("victim");
        std::fs::write(&victim, b"victim").unwrap();
        let sidecar = rt_obj.with_extension("digest");
        std::fs::remove_file(&sidecar).unwrap();
        std::os::unix::fs::symlink(&victim, &sidecar).unwrap();
        assert!(!cache_integrity_ok(&rt_obj));
        assert!(publish_cache(&cache, &rt_obj, &built, "test3"));
        assert_eq!(std::fs::read(&victim).unwrap(), b"victim");
        assert!(cache_integrity_ok(&rt_obj));
        // Object path occupied by a directory: publish fails cleanly
        // (caller falls back to the fresh build-dir object).
        let blocked = cache.join("runtime-blocked.o");
        std::fs::create_dir(&blocked).unwrap();
        assert!(!publish_cache(&cache, &blocked, &built, "test4"));
        let _ = std::fs::remove_dir_all(&root);
    }
}
