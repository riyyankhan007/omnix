#![forbid(unsafe_code)]
//! Omnix G2 Rust frontend/IR. Python reference is conformance oracle only.
//! Pipeline: syntax (COMP-02) -> typed HIR (COMP-03/04, EFF-01)
//! -> MIR (COMP-05) -> verifier (COMP-06) -> MIR interpreter (differential).
pub mod diagnostics;
pub mod hir;
pub mod interp;
pub mod mir;
pub mod syntax;
pub mod verify;

pub use diagnostics::{Diagnostic, Limits, Result, Span};

pub fn compile(source: &str, limits: &Limits) -> Result<(hir::HirProgram, mir::MirProgram)> {
    let funcs = syntax::parse(source, limits)?;
    let hir = hir::check(&funcs)?;
    let mir = mir::lower(&hir);
    verify::verify(&mir)?;
    Ok((hir, mir))
}
pub fn compile_bytes(bytes: &[u8], limits: &Limits) -> Result<(hir::HirProgram, mir::MirProgram)> {
    let funcs = syntax::parse_bytes(bytes, limits)?;
    let hir = hir::check(&funcs)?;
    let mir = mir::lower(&hir);
    verify::verify(&mir)?;
    Ok((hir, mir))
}
pub fn run(source: &str, limits: &Limits, steps: u64) -> Result<Vec<String>> {
    let (_, mir) = compile(source, limits)?;
    let mut i = interp::Interpreter::new(&mir, steps, *limits)?;
    i.run_main()?;
    Ok(i.output)
}
