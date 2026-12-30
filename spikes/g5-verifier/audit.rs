#![forbid(unsafe_code)]
//! Independent contract checks. Run as a test binary; failures are findings.
use optimization::{interp, ir::*, passes};
use runtime::{
    collections::{FixedArray, FlatMap, TypedVec},
    ffi_contract::*,
    rc::{LocalRc, SharedArc},
    region::Region,
    string::{Sso16, Sso24, Sso32, StrBuilder, StrView},
    AllocLedger,
};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
struct Signal(&'static AtomicUsize);
impl Drop for Signal {
    fn drop(&mut self) {
        self.0.fetch_add(1, SeqCst);
    }
}

#[test]
fn local_last_owner() {
    static N: AtomicUsize = AtomicUsize::new(0);
    let a = LocalRc::new(Signal(&N));
    let weak = a.downgrade().unwrap();
    let b = weak.upgrade().unwrap();
    drop(a);
    assert_eq!(N.load(SeqCst), 0);
    drop(b);
    assert!(weak.upgrade().is_none());
    assert_eq!(N.load(SeqCst), 1);
}
#[test]
fn shared_last_owner() {
    static N: AtomicUsize = AtomicUsize::new(0);
    let a = SharedArc::new(Signal(&N));
    let weak = a.downgrade().unwrap();
    let b = a.try_clone().unwrap();
    drop(a);
    assert_eq!(N.load(SeqCst), 0);
    std::thread::spawn(move || drop(b)).join().unwrap();
    assert!(weak.upgrade().is_none());
    assert_eq!(N.load(SeqCst), 1);
}
#[test]
fn strings() {
    println!(
        "SSO bytes {} {} {}",
        size_of::<Sso16>(),
        size_of::<Sso24>(),
        size_of::<Sso32>()
    );
    for n in 0..=40 {
        let text = "x".repeat(n);
        let a = Sso16::try_new(&text, n).unwrap();
        let b = Sso24::try_new(&text, n).unwrap();
        let c = Sso32::try_new(&text, n, 5).unwrap();
        assert_eq!((a.is_inline(), b.is_inline()), (n <= 15, n <= 23));
        for s in [a.as_str(), b.as_str(), c.as_str()] {
            assert_eq!(s, text)
        }
        let mut builder = StrBuilder::with_capacity(0, n * 2).unwrap();
        builder.push_str(&text).unwrap();
        builder.push_self_slice(0, n).unwrap();
        assert_eq!(builder.finish_sso24().unwrap().as_str(), text.repeat(2));
    }
    assert!(StrView::from_str("é").slice(0, 1).is_err());
    assert!(Sso24::try_new("é", 1).is_err());
}
#[test]
fn region_reset_reuses_chunks() {
    let mut r = Region::with_chunk_size(64, 4096);
    for _ in 0..4 {
        for _ in 0..3 {
            r.alloc_plain([0u8; 64]).unwrap();
        }
        r.reset();
    }
    assert_eq!(r.chunk_bytes_total(), 192);
}
#[test]
fn zero_layout_alignment() {
    let mut r = Region::new(64);
    // Inspect only the address. Never form a reference from this pointer.
    let p = r.alloc_bytes(0, 64).unwrap();
    assert_eq!((p.as_ptr() as usize) % 64, 0);
}
#[test]
fn region_failures() {
    static N: AtomicUsize = AtomicUsize::new(0);
    let mut r = Region::new(1);
    assert!(r.alloc_with_drop(Signal(&N)).is_err());
    assert_eq!(N.load(SeqCst), 1);
    assert_eq!(r.drop_entries_len(), 0);
    assert!(r.alloc_bytes(8, 3).is_err());
    assert_eq!(r.allocated_bytes(), 0);
    let ledger = AllocLedger::new();
    ledger.try_charge(4, 4).unwrap();
    assert!(ledger.try_charge(1, 4).is_err());
    ledger.release(4);
    assert_eq!(ledger.snapshot().live_bytes, 0);
}
#[test]
fn bounded_collection() {
    let mut v = TypedVec::new(2);
    v.push(7).unwrap();
    v.push(8).unwrap();
    assert!(v.push(9).is_err());
    assert!(v.reserve_exact(1).is_err());
    assert_eq!(v.iter().copied().collect::<Vec<_>>(), [7, 8]);
    assert!(v.get(2).is_err());
    let mut a = FixedArray::new([1, 2]);
    assert!(a.set(2, 0).is_err());
    assert_eq!(a.as_slice(), [1, 2]);
    let mut m = FlatMap::with_capacity(8, 42);
    let mut expected = std::collections::BTreeMap::new();
    for i in 0..500 {
        let k = (i * 7) % 53;
        if i % 3 == 0 {
            assert_eq!(m.remove(&k), expected.remove(&k))
        } else {
            assert_eq!(m.insert(k, i), expected.insert(k, i))
        }
        assert_eq!(m.len(), expected.len());
        for j in 0..53 {
            assert_eq!(m.get(&j), expected.get(&j));
        }
    }
}
#[test]
fn fallible_capacity() {
    // Impossible byte layout. No request for physical memory should be made.
    let result =
        std::panic::catch_unwind(|| TypedVec::<u64>::with_capacity(usize::MAX, usize::MAX));
    assert!(
        matches!(result, Ok(Err(_))),
        "expected a controlled capacity error"
    )
}
#[test]
fn strategy_requires_proof() {
    let ob = RuntimeObligation {
        version: CONTRACT_VERSION,
        place_id: 0,
        storage: StorageClass::Stack,
        size_bytes: 8,
        align_bytes: 8,
        proved_non_escaping: false,
        requires_drop_order: true,
    };
    assert_ne!(select_strategy(&ob), StorageClass::Stack);
}
fn inst(dest: Option<usize>, op: Op) -> Instr {
    Instr {
        dest,
        op,
        span_id: 1,
    }
}
fn block(instrs: Vec<Instr>, term: Term) -> Block {
    Block { instrs, term }
}
fn program(blocks: Vec<Block>) -> OptProgram {
    OptProgram {
        fns: vec![OptFn {
            name: "main".into(),
            params: vec![],
            blocks,
        }],
    }
}
#[test]
fn join_equivalence() {
    // Exactly one branch executes. Local 1 has a different value on each arm.
    let mut p = program(vec![
        block(
            vec![inst(Some(0), Op::ConstBool(true))],
            Term::Branch {
                cond: 0,
                yes: 1,
                no: 2,
            },
        ),
        block(vec![inst(Some(1), Op::ConstInt(7))], Term::Goto(3)),
        block(vec![inst(Some(1), Op::ConstInt(8))], Term::Goto(3)),
        block(
            vec![inst(Some(2), Op::Copy(1)), inst(None, Op::Print(2))],
            Term::Return(None),
        ),
    ]);
    let before = interp::run(&p);
    assert_eq!(before.stdout, ["7"]);
    passes::const_prop_fold(&mut p.fns[0]);
    assert_eq!(interp::run(&p).stdout, before.stdout)
}
#[test]
fn bounds_after_store() {
    let mut p = program(vec![block(
        vec![
            inst(Some(0), Op::ConstInt(0)),
            inst(Some(1), Op::ConstInt(2)),
            inst(
                None,
                Op::StoreDest {
                    dest_slot: 0,
                    src: 1,
                },
            ),
            inst(None, Op::BoundsCheck { index: 0, len: 1 }),
        ],
        Term::Return(None),
    )]);
    let before = interp::run(&p);
    assert_eq!(before.trap, Some(interp::Trap::Bounds));
    passes::bounds_check_elim(&mut p.fns[0]);
    assert_eq!(interp::run(&p).trap, before.trap);
}
#[test]
fn straight_line_equivalence() {
    for n in [-1, 0, 1, 2, 3, i64::MAX] {
        let mut p = program(vec![block(
            vec![
                inst(Some(0), Op::ConstInt(n)),
                inst(Some(1), Op::ConstInt(1)),
                inst(Some(2), Op::CheckedAdd(0, 1)),
                inst(None, Op::Print(2)),
                inst(None, Op::BoundsCheck { index: 0, len: 2 }),
            ],
            Term::Return(None),
        )]);
        let a = interp::run(&p);
        passes::run_all(&mut p);
        let b = interp::run(&p);
        assert_eq!((a.stdout, a.trap, a.drops), (b.stdout, b.trap, b.drops));
    }
}
