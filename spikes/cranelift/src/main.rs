//! Omnix G3 Cranelift spike (standalone; NOT wired into the compiler).
//!
//! Input: a hard-coded program in a mini-MIR that deliberately mirrors the
//! real MIR shape in crates/omnix-compiler/src/mir.rs (typed locals indexed
//! by usize, Instr { dest, kind, span }, Block { instrs, term }, Terminator
//! Goto/Branch/Return) restricted to the Int (i64) / Bool (i8) subset.
//! Output: a native relocatable object via cranelift-object, linked against
//! runtime.c (print + trap) into a runnable executable by run.sh.
//!
//! Checked arithmetic: `+`/`-`/`*` lower to Cranelift `sadd_overflow` /
//! `ssub_overflow` / `smul_overflow`, then an explicit branch on the
//! overflow flag to a trap block that calls the imported runtime fn
//! `omnix_trap_overflow(span_id)` and then executes a CLIF `trap`
//! (INTEGER_OVERFLOW) in case the runtime ever returned. Never wrapping.

use cranelift_codegen::ir::{types, AbiParam, InstBuilder, TrapCode, UserFuncName};
use cranelift_codegen::settings::{self, Configurable};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Variable};
use cranelift_module::{default_libcall_names, FuncId, Linkage, Module};
use cranelift_object::{ObjectBuilder, ObjectModule};
use std::collections::HashMap;
use std::error::Error;

// ---------------------------------------------------------------- mini-MIR
#[derive(Clone, Copy, PartialEq, Debug)]
enum Ty {
    Int,
    Bool,
    Unit,
}
impl Ty {
    fn clif(self) -> Option<types::Type> {
        match self {
            Ty::Int => Some(types::I64),
            Ty::Bool => Some(types::I8),
            Ty::Unit => None,
        }
    }
}

#[derive(Clone, Debug)]
enum InstrKind {
    ConstInt(i64),
    ConstBool(bool),
    Copy(usize),
    Binary {
        op: &'static str,
        left: usize,
        right: usize,
    },
    Call {
        name: &'static str,
        args: Vec<usize>,
    },
    Print(usize), // type-directed at lowering: print_i64 vs print_bool
}
#[derive(Clone, Debug)]
struct Instr {
    dest: Option<usize>,
    kind: InstrKind,
    span_id: i64, // stands in for mir::Instr.span (source Span)
}
#[derive(Clone, Debug)]
enum Terminator {
    Goto(usize),
    Branch { cond: usize, yes: usize, no: usize },
    Return(Option<usize>),
}
#[derive(Clone, Debug)]
struct Block {
    instrs: Vec<Instr>,
    term: Terminator,
}
#[derive(Clone, Debug)]
struct MirFunction {
    name: &'static str,
    params: Vec<usize>, // local indices, as in mir::MirFunction
    result: Ty,
    locals: Vec<Ty>,
    blocks: Vec<Block>,
}

fn ins(dest: Option<usize>, kind: InstrKind, span_id: i64) -> Instr {
    Instr {
        dest,
        kind,
        span_id,
    }
}

/// fib(n) iterative, mirroring examples/fibonacci.omx.
/// locals: 0:n 1:a 2:b 3:i 4:next 5:cond(Bool) 6:one
fn fib_fn() -> MirFunction {
    use InstrKind::*;
    MirFunction {
        name: "fib",
        params: vec![0],
        result: Ty::Int,
        locals: vec![
            Ty::Int,
            Ty::Int,
            Ty::Int,
            Ty::Int,
            Ty::Int,
            Ty::Bool,
            Ty::Int,
        ],
        blocks: vec![
            Block {
                // bb0: a=0; b=1; i=0; goto header
                instrs: vec![
                    ins(Some(1), ConstInt(0), 1000),
                    ins(Some(2), ConstInt(1), 1000),
                    ins(Some(3), ConstInt(0), 1000),
                ],
                term: Terminator::Goto(1),
            },
            Block {
                // bb1 header: cond = i < n; branch body/exit
                instrs: vec![ins(
                    Some(5),
                    Binary {
                        op: "<",
                        left: 3,
                        right: 0,
                    },
                    1000,
                )],
                term: Terminator::Branch {
                    cond: 5,
                    yes: 2,
                    no: 3,
                },
            },
            Block {
                // bb2 body: next = a + b (checked, span 1001); a=b; b=next;
                //           one=1; i = i + one (checked, span 1002); goto header
                instrs: vec![
                    ins(
                        Some(4),
                        Binary {
                            op: "+",
                            left: 1,
                            right: 2,
                        },
                        1001,
                    ),
                    ins(Some(1), Copy(2), 1000),
                    ins(Some(2), Copy(4), 1000),
                    ins(Some(6), ConstInt(1), 1000),
                    ins(
                        Some(3),
                        Binary {
                            op: "+",
                            left: 3,
                            right: 6,
                        },
                        1002,
                    ),
                ],
                term: Terminator::Goto(1),
            },
            Block {
                instrs: vec![],
                term: Terminator::Return(Some(1)),
            },
        ],
    }
}

/// omnix_main(mode) -> Int. mode==0: print fib(0),fib(1),fib(10),fib(20),
/// print (fib(20) > 50) as Bool, return 0. mode==1: print(i64::MAX + 1)
/// which must trap (span 2001) before printing anything. mode==2:
/// print(fib(100)) which must trap inside the fib loop (span 1001).
/// locals: 0:mode 1:r 2:arg 3:zero 4:cond(Bool) 5:flag(Bool) 6:big 7:one
fn main_fn() -> MirFunction {
    use InstrKind::*;
    let call_fib_print = |n: i64| {
        vec![
            ins(Some(2), ConstInt(n), 2000),
            ins(
                Some(1),
                Call {
                    name: "fib",
                    args: vec![2],
                },
                2000,
            ),
            ins(None, Print(1), 2000),
        ]
    };
    let mut fib_path = Vec::new();
    for n in [0, 1, 10, 20] {
        fib_path.extend(call_fib_print(n));
    }
    // flag = r > 50  (r still holds fib(20)=6765); print flag (Bool)
    fib_path.push(ins(Some(2), ConstInt(50), 2000));
    fib_path.push(ins(
        Some(5),
        Binary {
            op: ">",
            left: 1,
            right: 2,
        },
        2000,
    ));
    fib_path.push(ins(None, Print(5), 2000));
    fib_path.push(ins(Some(3), ConstInt(0), 2000));

    MirFunction {
        name: "omnix_main",
        params: vec![0],
        result: Ty::Int,
        locals: vec![
            Ty::Int,
            Ty::Int,
            Ty::Int,
            Ty::Int,
            Ty::Bool,
            Ty::Bool,
            Ty::Int,
            Ty::Int,
        ],
        blocks: vec![
            Block {
                instrs: vec![
                    ins(Some(5), ConstBool(false), 2000),
                    ins(Some(3), ConstInt(0), 2000),
                    ins(
                        Some(4),
                        Binary {
                            op: "==",
                            left: 0,
                            right: 3,
                        },
                        2000,
                    ),
                ],
                term: Terminator::Branch {
                    cond: 4,
                    yes: 1,
                    no: 2,
                },
            },
            Block {
                // bb1: fib path
                instrs: fib_path,
                term: Terminator::Return(Some(3)),
            },
            Block {
                // bb2: cond = mode == 1; branch direct-overflow / fib-overflow
                instrs: vec![
                    ins(Some(7), ConstInt(1), 2000),
                    ins(
                        Some(4),
                        Binary {
                            op: "==",
                            left: 0,
                            right: 7,
                        },
                        2000,
                    ),
                ],
                term: Terminator::Branch {
                    cond: 4,
                    yes: 3,
                    no: 4,
                },
            },
            Block {
                // overflow path: r = i64::MAX + 1  (checked, span 2001)
                instrs: vec![
                    ins(Some(6), ConstInt(i64::MAX), 2001),
                    ins(Some(7), ConstInt(1), 2001),
                    ins(
                        Some(1),
                        Binary {
                            op: "+",
                            left: 6,
                            right: 7,
                        },
                        2001,
                    ),
                    ins(None, Print(1), 2001), // must never execute
                ],
                term: Terminator::Return(Some(1)),
            },
            Block {
                // bb4 fib-overflow path: print(fib(100)) traps at span 1001
                instrs: vec![
                    ins(Some(2), ConstInt(100), 2002),
                    ins(
                        Some(1),
                        Call {
                            name: "fib",
                            args: vec![2],
                        },
                        2002,
                    ),
                    ins(None, Print(1), 2002), // must never execute
                ],
                term: Terminator::Return(Some(1)),
            },
        ],
    }
}

// ----------------------------------------------------------------- lowering
struct Lowerer {
    module: ObjectModule,
    funcs: HashMap<&'static str, FuncId>,
    print_i64: FuncId,
    print_bool: FuncId,
    trap_overflow: FuncId,
    clif_dump: String,
}

impl Lowerer {
    fn signature(&self, params: &[Ty], result: Ty) -> cranelift_codegen::ir::Signature {
        let mut sig = self.module.make_signature();
        for p in params {
            sig.params.push(AbiParam::new(p.clif().unwrap()));
        }
        if let Some(t) = result.clif() {
            sig.returns.push(AbiParam::new(t));
        }
        sig
    }

    fn declare_import(&mut self, name: &str, params: &[Ty]) -> Result<FuncId, Box<dyn Error>> {
        let sig = self.signature(params, Ty::Unit);
        Ok(self.module.declare_function(name, Linkage::Import, &sig)?)
    }

    fn define(&mut self, f: &MirFunction) -> Result<(), Box<dyn Error>> {
        let param_tys: Vec<Ty> = f.params.iter().map(|&i| f.locals[i]).collect();
        let sig = self.signature(&param_tys, f.result);
        let func_id = self.funcs[f.name];

        let mut ctx = self.module.make_context();
        ctx.func.signature = sig;
        ctx.func.name = UserFuncName::user(0, func_id.as_u32());

        // Resolve callees before borrowing ctx.func in the builder.
        let print_i64 = self
            .module
            .declare_func_in_func(self.print_i64, &mut ctx.func);
        let print_bool = self
            .module
            .declare_func_in_func(self.print_bool, &mut ctx.func);
        let trap_overflow = self
            .module
            .declare_func_in_func(self.trap_overflow, &mut ctx.func);
        let mut callees: HashMap<&'static str, cranelift_codegen::ir::FuncRef> = HashMap::new();
        for (name, id) in &self.funcs {
            let r = self.module.declare_func_in_func(*id, &mut ctx.func);
            callees.insert(name, r);
        }

        let mut fb_ctx = FunctionBuilderContext::new();
        {
            let mut b = FunctionBuilder::new(&mut ctx.func, &mut fb_ctx);
            // One Cranelift Variable per MIR local (SSA construction handles
            // mutable locals, loop phis, etc.). Note 0.139 API:
            // declare_var(ty) -> Variable (no caller-chosen index).
            let vars: Vec<Variable> = f
                .locals
                .iter()
                .map(|t| b.declare_var(t.clif().unwrap_or(types::I64)))
                .collect();
            let blocks: Vec<_> = f.blocks.iter().map(|_| b.create_block()).collect();

            // Entry block params = function params, bound to param locals.
            b.append_block_params_for_function_params(blocks[0]);
            b.switch_to_block(blocks[0]);
            let entry_vals: Vec<_> = b.block_params(blocks[0]).to_vec();
            for (i, &local) in f.params.iter().enumerate() {
                b.def_var(vars[local], entry_vals[i]);
            }

            for (bi, block) in f.blocks.iter().enumerate() {
                if bi != 0 {
                    b.switch_to_block(blocks[bi]);
                }
                for instr in &block.instrs {
                    self.emit_instr(
                        &mut b,
                        f,
                        &vars,
                        instr,
                        print_i64,
                        print_bool,
                        trap_overflow,
                        &callees,
                    );
                }
                match &block.term {
                    Terminator::Goto(t) => {
                        b.ins().jump(blocks[*t], &[]);
                    }
                    Terminator::Branch { cond, yes, no } => {
                        let c = b.use_var(vars[*cond]);
                        b.ins().brif(c, blocks[*yes], &[], blocks[*no], &[]);
                    }
                    Terminator::Return(Some(v)) => {
                        let val = b.use_var(vars[*v]);
                        b.ins().return_(&[val]);
                    }
                    Terminator::Return(None) => {
                        b.ins().return_(&[]);
                    }
                }
            }
            b.seal_all_blocks();
            // 0.139 API friction: finalize() requires the target frontend
            // config explicitly (older examples show finalize()).
            b.finalize(self.module.isa().frontend_config());
        }

        self.clif_dump
            .push_str(&format!("; ---- {} ----\n{}\n", f.name, ctx.func.display()));
        // Explicit verifier pass so a bad lowering fails here, not at link.
        ctx.verify(self.module.isa())?;
        self.module.define_function(func_id, &mut ctx)?;
        self.module.clear_context(&mut ctx);
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_instr(
        &self,
        b: &mut FunctionBuilder,
        f: &MirFunction,
        vars: &[Variable],
        instr: &Instr,
        print_i64: cranelift_codegen::ir::FuncRef,
        print_bool: cranelift_codegen::ir::FuncRef,
        trap_overflow: cranelift_codegen::ir::FuncRef,
        callees: &HashMap<&'static str, cranelift_codegen::ir::FuncRef>,
    ) {
        use cranelift_codegen::ir::condcodes::IntCC;
        let dest = instr.dest.map(|d| vars[d]);
        match &instr.kind {
            InstrKind::ConstInt(v) => {
                let val = b.ins().iconst(types::I64, *v);
                b.def_var(dest.unwrap(), val);
            }
            InstrKind::ConstBool(v) => {
                let val = b.ins().iconst(types::I8, i64::from(*v));
                b.def_var(dest.unwrap(), val);
            }
            InstrKind::Copy(src) => {
                let val = b.use_var(vars[*src]);
                b.def_var(dest.unwrap(), val);
            }
            InstrKind::Binary { op, left, right } => {
                let l = b.use_var(vars[*left]);
                let r = b.use_var(vars[*right]);
                match *op {
                    // Checked arithmetic: overflow flag + explicit trap branch.
                    "+" | "-" | "*" => {
                        let (result, overflow) = match *op {
                            "+" => b.ins().sadd_overflow(l, r),
                            "-" => b.ins().ssub_overflow(l, r),
                            _ => b.ins().smul_overflow(l, r),
                        };
                        let trap_block = b.create_block();
                        let cont_block = b.create_block();
                        b.ins().brif(overflow, trap_block, &[], cont_block, &[]);
                        b.switch_to_block(trap_block);
                        b.seal_block(trap_block);
                        let span = b.ins().iconst(types::I64, instr.span_id);
                        b.ins().call(trap_overflow, &[span]);
                        // Runtime is noreturn by contract; trap if it returns.
                        b.ins().trap(TrapCode::INTEGER_OVERFLOW);
                        b.switch_to_block(cont_block);
                        b.seal_block(cont_block);
                        b.def_var(dest.unwrap(), result);
                    }
                    "<" | ">" | "==" | "!=" | "<=" | ">=" => {
                        let cc = match *op {
                            "<" => IntCC::SignedLessThan,
                            ">" => IntCC::SignedGreaterThan,
                            "==" => IntCC::Equal,
                            "!=" => IntCC::NotEqual,
                            "<=" => IntCC::SignedLessThanOrEqual,
                            _ => IntCC::SignedGreaterThanOrEqual,
                        };
                        let val = b.ins().icmp(cc, l, r);
                        b.def_var(dest.unwrap(), val);
                    }
                    other => panic!("spike: unsupported binary op {other:?}"),
                }
            }
            InstrKind::Call { name, args } => {
                let arg_vals: Vec<_> = args.iter().map(|a| b.use_var(vars[*a])).collect();
                let call = b.ins().call(callees[name], &arg_vals);
                if let Some(d) = dest {
                    let results = b.inst_results(call).to_vec();
                    if !results.is_empty() {
                        b.def_var(d, results[0]);
                    }
                }
            }
            InstrKind::Print(src) => {
                let val = b.use_var(vars[*src]);
                match f.locals[*src] {
                    Ty::Int => {
                        b.ins().call(print_i64, &[val]);
                    }
                    Ty::Bool => {
                        b.ins().call(print_bool, &[val]);
                    }
                    Ty::Unit => panic!("spike: print(Unit) unsupported"),
                }
            }
        }
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let out_obj = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "out/omnix_spike.o".to_string());
    let out_clif = std::env::args()
        .nth(2)
        .unwrap_or_else(|| "out/clif.txt".to_string());

    let isa_builder = cranelift_native::builder().map_err(|e| e.to_string())?;
    // opt_level/is_pic are *shared* settings, not ISA flags: setting them on
    // the ISA builder fails at runtime with BadName("opt_level").
    let mut flag_builder = settings::builder();
    flag_builder.set("opt_level", "speed")?;
    flag_builder.set("is_pic", "true")?;
    let isa = isa_builder.finish(settings::Flags::new(flag_builder))?;
    println!("target triple: {}", isa.triple());

    let builder = ObjectBuilder::new(isa, "omnix_spike", default_libcall_names())?;
    let module = ObjectModule::new(builder);
    let mut lowerer = Lowerer {
        module,
        funcs: HashMap::new(),
        print_i64: FuncId::from_u32(0), // replaced below
        print_bool: FuncId::from_u32(0),
        trap_overflow: FuncId::from_u32(0),
        clif_dump: String::new(),
    };
    lowerer.print_i64 = lowerer.declare_import("omnix_print_i64", &[Ty::Int])?;
    lowerer.print_bool = lowerer.declare_import("omnix_print_bool", &[Ty::Bool])?;
    lowerer.trap_overflow = lowerer.declare_import("omnix_trap_overflow", &[Ty::Int])?;

    let program = vec![fib_fn(), main_fn()];
    // Declare all defined functions first (recursion / forward calls).
    for f in &program {
        let param_tys: Vec<Ty> = f.params.iter().map(|&i| f.locals[i]).collect();
        let sig = lowerer.signature(&param_tys, f.result);
        let linkage = if f.name == "omnix_main" {
            Linkage::Export
        } else {
            Linkage::Local
        };
        let id = lowerer.module.declare_function(f.name, linkage, &sig)?;
        lowerer.funcs.insert(f.name, id);
    }
    for f in &program {
        lowerer.define(f)?;
    }

    if let Some(parent) = std::path::Path::new(&out_obj).parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&out_clif, &lowerer.clif_dump)?;
    let product = lowerer.module.finish();
    let bytes = product.emit()?;
    std::fs::write(&out_obj, &bytes)?;
    println!("wrote {out_obj} ({} bytes) and {out_clif}", bytes.len());
    Ok(())
}
