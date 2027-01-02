#![forbid(unsafe_code)]
//! Omnix G2 Rust frontend/IR. Python reference is conformance oracle only.
//! Pipeline: syntax (COMP-02, recovery) -> typed HIR (COMP-03/04, EFF-01)
//! -> MIR (COMP-05, binary ser/de) -> verifier (COMP-06) -> MIR
//! interpreter (differential). Assurance port: AI-01/04/08, §8.5.
pub mod assurance;
pub mod builtins;
pub mod diagnostics;
pub mod hir;
pub mod interp;
pub mod ir_serde;
pub mod mir;
pub mod ownck;
pub mod syntax;
pub mod verify;

pub use diagnostics::{Diagnostic, Limits, Result, Span};

pub fn compile(source: &str, limits: &Limits) -> Result<(hir::HirProgram, mir::MirProgram)> {
    let prog = syntax::parse(source, limits)?;
    let hir = hir::check(&prog)?;
    let mir = mir::lower(&hir);
    verify::verify(&mir)?;
    ownck::verify_own(&mir)?;
    Ok((hir, mir))
}
pub fn compile_bytes(bytes: &[u8], limits: &Limits) -> Result<(hir::HirProgram, mir::MirProgram)> {
    let prog = syntax::parse_bytes(bytes, limits)?;
    let hir = hir::check(&prog)?;
    let mir = mir::lower(&hir);
    verify::verify(&mir)?;
    ownck::verify_own(&mir)?;
    Ok((hir, mir))
}
pub fn run(source: &str, limits: &Limits, steps: u64) -> Result<Vec<String>> {
    let (_, mir) = compile(source, limits)?;
    let mut i = interp::Interpreter::new(&mir, steps, *limits)?;
    i.run_main()?;
    Ok(i.output)
}

/// COMP-02: compile with parser recovery; returns all bounded
/// diagnostics (empty = success with program).
pub fn compile_recovering(
    source: &str,
    limits: &Limits,
) -> (Option<(hir::HirProgram, mir::MirProgram)>, Vec<Diagnostic>) {
    let (prog, diags) = syntax::parse_recovering(source, limits);
    if !diags.is_empty() {
        return (None, diags);
    }
    match hir::check(&prog).and_then(|h| {
        let m = mir::lower(&h);
        verify::verify(&m)?;
        ownck::verify_own(&m)?;
        Ok((h, m))
    }) {
        Ok(v) => (Some(v), Vec::new()),
        Err(e) => (None, vec![e]),
    }
}
