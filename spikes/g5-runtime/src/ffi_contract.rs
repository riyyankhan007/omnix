//! Typed interface proposal connecting Gemini's G5 memory runtime prototypes
//! with Astra's experimental ownership verifier (`spikes/g5-verifier/verify.rs`).
//!
//! Versioned experimental contract only; no production ABI commitment.

pub const CONTRACT_VERSION: u32 = 1;

/// Allocation storage class requested by lowering after ownership verification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StorageClass {
    /// Non-escaping, bounded size: stack slot or register (Astra `v`/`w` or promoted `init`).
    Stack,
    /// Single-owner heap allocation with deterministic `drop` (Astra `init`/`move`/`drop`).
    OwnedHeap,
    /// Bulk-freed lexical arena slot (Astra `open`/`alloc`/`close`).
    Region { region_id: u32, needs_drop_log: bool },
    /// Explicit non-atomic shared ownership (future extension beyond Astra v1).
    LocalRc,
    /// Explicit atomic cross-thread shared ownership (future extension).
    SharedArc,
}

/// Verifier-emitted obligation attached to a single IR allocation/transfer event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuntimeObligation {
    pub version: u32,
    pub place_id: u32,
    pub storage: StorageClass,
    pub size_bytes: u64,
    pub align_bytes: u32,
    /// True if Astra's verifier proved the value cannot escape its lexical scope.
    pub proved_non_escaping: bool,
    /// True if the value is `@linear` or holds an observable destructor.
    pub requires_drop_order: bool,
}

/// Maps a verified `RuntimeObligation` to the runtime execution strategy.
/// Never promotes to `Stack` or plain `Region` unless the verifier explicitly
/// proved both non-escape and (for plain regions) no observable drop.
pub fn select_strategy(ob: &RuntimeObligation) -> StorageClass {
    if ob.proved_non_escaping && ob.size_bytes <= 256 && !ob.requires_drop_order {
        return StorageClass::Stack;
    }
    match ob.storage {
        StorageClass::Region {
            region_id,
            needs_drop_log,
        } => StorageClass::Region {
            region_id,
            needs_drop_log: needs_drop_log || ob.requires_drop_order,
        },
        other => other,
    }
}
