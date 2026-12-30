//! Minimal typed CFG IR for G5 optimization experiments.
//! Explicitly models checked arithmetic, bounds checks, heap vs stack
//! allocation, aggregate construction, copies, drops, and observable output.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ty {
    Int,
    Bool,
    Unit,
    StructPtr,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AllocKind {
    Heap,
    Stack,
    ScalarReplaced,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Op {
    ConstInt(i64),
    ConstBool(bool),
    Copy(usize),
    CheckedAdd(usize, usize),
    CheckedSub(usize, usize),
    CheckedMul(usize, usize),
    CheckedDiv(usize, usize),
    /// Heap or stack-promoted allocation of a 2-field struct `(f0, f1)`.
    AllocPair { kind: AllocKind, f0: usize, f1: usize },
    /// Load field `field` (0 or 1) from pair local `base`.
    LoadField { base: usize, field: u8 },
    /// Direct destination-place store into an existing slot (copy elision target).
    StoreDest { dest_slot: usize, src: usize },
    /// Bounds-checked array read against known array length.
    BoundsCheck { index: usize, len: i64 },
    /// Eliminated bounds check (only emitted when interval proof holds!).
    BoundsCheckElided { index: usize, len: i64 },
    /// Drop a heap/stack allocation deterministically.
    Drop(usize),
    /// Observable output side effect.
    Print(usize),
    /// Direct call to another IR function.
    Call { callee: String, args: Vec<usize> },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Instr {
    pub dest: Option<usize>,
    pub op: Op,
    pub span_id: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Term {
    Goto(usize),
    Branch { cond: usize, yes: usize, no: usize },
    Return(Option<usize>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub instrs: Vec<Instr>,
    pub term: Term,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OptFn {
    pub name: String,
    pub params: Vec<(usize, Ty)>,
    pub blocks: Vec<Block>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OptProgram {
    pub fns: Vec<OptFn>,
}

impl OptProgram {
    pub fn get(&self, name: &str) -> Option<&OptFn> {
        self.fns.iter().find(|f| f.name == name)
    }
}
