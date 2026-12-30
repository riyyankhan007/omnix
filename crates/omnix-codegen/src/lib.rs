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
    condcodes::IntCC, types, AbiParam, InstBuilder, TrapCode, UserFuncName,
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
    print_i64: FuncId,
    print_bool: FuncId,
    print_string: FuncId,
    concat: FuncId,
    string_eq: FuncId,
    depth: DataId,
    literals: HashMap<String, DataId>,
    limits: Limits,
}

impl Backend {
    fn clif_ty(&self, ty: Ty) -> types::Type {
        match ty {
            Ty::Int => types::I64,
            Ty::Bool => types::I8,
            Ty::String => self.ptr,
            Ty::Unit => types::I8, // dummy; Unit never observable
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
        let mut bytes = (text.len() as u64).to_le_bytes().to_vec();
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
            print_i64: self
                .module
                .declare_func_in_func(self.print_i64, &mut ctx.func),
            print_bool: self
                .module
                .declare_func_in_func(self.print_bool, &mut ctx.func),
            print_string: self
                .module
                .declare_func_in_func(self.print_string, &mut ctx.func),
            concat: self.module.declare_func_in_func(self.concat, &mut ctx.func),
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
                        b.ins().trap(TrapCode::user(0).unwrap());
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
                    Value::Bool(x) => b.ins().iconst(types::I8, i64::from(*x)),
                    Value::Unit => b.ins().iconst(types::I8, 0),
                    Value::String(s) => {
                        let gv = r
                            .literals
                            .get(s)
                            .ok_or_else(|| err("unregistered string literal"))?;
                        b.ins().symbol_value(self.ptr, *gv)
                    }
                };
                def(b, val);
            }
            InstrKind::Copy(src) => {
                let v = b.use_var(vars[*src]);
                def(b, v);
            }
            InstrKind::Print(src) => {
                let v = b.use_var(vars[*src]);
                let callee = match f.locals[*src].ty {
                    Ty::Int => r.print_i64,
                    Ty::Bool => r.print_bool,
                    Ty::String => r.print_string,
                    Ty::Unit => return Err(err("print(Unit) in MIR")),
                };
                b.ins().call(callee, &[v]);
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

    fn define_main_wrapper(&mut self) -> Result<()> {
        let user_main = *self
            .funcs
            .get("main")
            .ok_or_else(|| err("no main function"))?;
        let mut sig = self.module.make_signature();
        sig.returns.push(AbiParam::new(types::I32));
        let id = self
            .module
            .declare_function("main", Linkage::Export, &sig)
            .map_err(|e| err(e.to_string()))?;
        let mut ctx = self.module.make_context();
        ctx.func.signature = sig;
        ctx.func.name = UserFuncName::user(0, id.as_u32());
        let callee = self.module.declare_func_in_func(user_main, &mut ctx.func);
        let mut fb_ctx = FunctionBuilderContext::new();
        {
            let mut b = FunctionBuilder::new(&mut ctx.func, &mut fb_ctx);
            let block = b.create_block();
            b.switch_to_block(block);
            b.seal_block(block);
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
    trap: cranelift_codegen::ir::FuncRef,
    print_i64: cranelift_codegen::ir::FuncRef,
    print_bool: cranelift_codegen::ir::FuncRef,
    print_string: cranelift_codegen::ir::FuncRef,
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
        print_i64: FuncId::from_u32(0),
        print_bool: FuncId::from_u32(0),
        print_string: FuncId::from_u32(0),
        concat: FuncId::from_u32(0),
        string_eq: FuncId::from_u32(0),
        depth: DataId::from_u32(0),
        literals: HashMap::new(),
        limits: opts.limits,
    };
    be.trap = be.import("omnix_trap", &[types::I64, types::I64, types::I64], None)?;
    be.print_i64 = be.import("omnix_print_i64", &[types::I64], None)?;
    be.print_bool = be.import("omnix_print_bool", &[types::I8], None)?;
    be.print_string = be.import("omnix_print_string", &[ptr], None)?;
    be.concat = be.import(
        "omnix_string_concat",
        &[ptr, ptr, types::I64, types::I64, types::I64],
        Some(ptr),
    )?;
    be.string_eq = be.import("omnix_string_eq", &[ptr, ptr], Some(types::I8))?;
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

/// Full pipeline: MIR -> object -> link with embedded runtime -> executable.
/// Host target only for linking; cross targets use compile_object + the
/// target platform's linker (Windows CI links natively there).
pub fn build_executable(mir: &MirProgram, out: &Path, opts: &BuildOptions) -> Result<PathBuf> {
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
    let dir = std::env::temp_dir().join(format!("omnix-build-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| err(e.to_string()))?;
    let obj_path = dir.join(if cfg!(windows) {
        "program.obj"
    } else {
        "program.o"
    });
    let rt_path = dir.join("runtime.c");
    std::fs::write(&obj_path, &object).map_err(|e| err(e.to_string()))?;
    std::fs::write(&rt_path, RUNTIME_C).map_err(|e| err(e.to_string()))?;
    if let Some(parent) = out.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| err(e.to_string()))?;
        }
    }
    let is_cl = Path::new(&cc)
        .file_stem()
        .map(|s| s == "cl")
        .unwrap_or(false);
    let mut cmd = std::process::Command::new(&cc);
    if is_cl {
        cmd.arg("/nologo")
            .arg("/O2")
            .arg(&obj_path)
            .arg(&rt_path)
            .arg(format!("/Fe:{}", out.display()));
    } else {
        cmd.arg("-O2")
            .arg(&obj_path)
            .arg(&rt_path)
            .arg("-o")
            .arg(out);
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
