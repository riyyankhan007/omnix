#![forbid(unsafe_code)]
//! Isolated experimental G5 compiler optimization passes.
//! Pure Rust, zero unsafe, zero dependencies on production compiler crates.

pub mod interp;
pub mod ir;
pub mod passes;
