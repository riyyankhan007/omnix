use omnix_g5_runtime_spike::collections::{
    FixedArray, FlatMap, SpecializedIntVec, StrMap, TypedVec,
};
use omnix_g5_runtime_spike::ffi_contract::{select_strategy, RuntimeObligation, StorageClass, CONTRACT_VERSION};
use omnix_g5_runtime_spike::owned::Owned;
use omnix_g5_runtime_spike::rc::{LocalRc, SharedArc};
use omnix_g5_runtime_spike::region::Region;
use omnix_g5_runtime_spike::string::{G4HeapString, Sso16, Sso24, Sso32, StrBuilder, StrView};
use omnix_g5_runtime_spike::{align_up, checked_array_bytes, AllocLedger, RuntimeError};
use std::cell::RefCell;
use std::rc::Rc;

#[test]
fn alignment_and_overflow_checks() {
    assert_eq!(align_up(0, 8), Ok(0));
    assert_eq!(align_up(1, 8), Ok(8));
    assert_eq!(align_up(17, 16), Ok(32));
    assert!(matches!(align_up(8, 3), Err(RuntimeError::InvalidAlignment(3))));
    assert!(matches!(align_up(usize::MAX, 8), Err(RuntimeError::SizeOverflow)));
    assert!(matches!(checked_array_bytes(usize::MAX, 2), Err(RuntimeError::SizeOverflow)));
}

#[test]
fn string_representations_and_utf8_safety() {
    let g4 = G4HeapString::try_new("hello", 100).unwrap();
    assert_eq!(g4.footprint_bytes(), 45);
    let g4_cat = g4.concat(&G4HeapString::try_new(" world", 100).unwrap(), 100).unwrap();
    assert_eq!(g4_cat.as_str(), "hello world");

    let s16 = Sso16::try_new("123456789012345", 100).unwrap();
    assert!(s16.is_inline());
    let s16_heap = Sso16::try_new("1234567890123456", 100).unwrap();
    assert!(!s16_heap.is_inline());

    let s24 = Sso24::try_new("12345678901234567890123", 100).unwrap();
    assert!(s24.is_inline());
    let s24_heap = Sso24::try_new("123456789012345678901234", 100).unwrap();
    assert!(!s24_heap.is_inline());

    let s32 = Sso32::try_new("omnix", 100, 42).unwrap();
    assert_eq!(s32.as_str(), "omnix");
    assert_ne!(s32.cached_hash(), 0);

    // Invalid UTF-8 rejected.
    assert!(matches!(StrView::from_utf8(&[0xFF, 0xFE]), Err(RuntimeError::InvalidUtf8)));
    // Char-boundary slice check.
    let v = StrView::from_str("élan");
    assert!(matches!(v.slice(0, 1), Err(RuntimeError::InvalidUtf8)));
    assert_eq!(v.slice(0, 2).unwrap().as_str(), "é");

    // Overlap-safe builder self-slice.
    let mut b = StrBuilder::with_capacity(8, 100).unwrap();
    b.push_str("abc").unwrap();
    b.push_self_slice(0, 3).unwrap();
    let built = b.finish_sso24().unwrap();
    assert_eq!(built.as_str(), "abcabc");
    assert!(built.is_inline());
}

#[test]
fn region_plain_vs_lifo_drop_and_budget() {
    let order = Rc::new(RefCell::new(Vec::new()));
    struct Tracker {
        id: usize,
        log: Rc<RefCell<Vec<usize>>>,
    }
    impl Drop for Tracker {
        fn drop(&mut self) {
            self.log.borrow_mut().push(self.id);
        }
    }

    {
        let mut r = Region::with_chunk_size(256, 1024);
        let p = r.alloc_plain(42u64).unwrap();
        assert_eq!(*p, 42);
        assert_eq!(r.drop_entries_len(), 0); // Plain data adds zero drop log entries.

        r.alloc_with_drop(Tracker { id: 1, log: order.clone() }).unwrap();
        r.alloc_with_drop(Tracker { id: 2, log: order.clone() }).unwrap();
        r.alloc_with_drop(Tracker { id: 3, log: order.clone() }).unwrap();
        assert_eq!(r.drop_entries_len(), 3);

        // Budget enforcement.
        assert!(matches!(r.alloc_bytes(2048, 8), Err(RuntimeError::BudgetExceeded { .. })));
        // Alignment enforcement.
        let ptr = r.alloc_bytes(16, 64).unwrap();
        assert_eq!((ptr.as_ptr() as usize) % 64, 0);
    }
    // LIFO teardown guaranteed!
    assert_eq!(*order.borrow(), vec![3, 2, 1]);
}

#[test]
fn collections_correctness_and_zero_alloc_remove() {
    let mut v = TypedVec::with_capacity(4, 16).unwrap();
    for i in 0..4 {
        v.push(i).unwrap();
    }
    assert_eq!(v.alloc_events(), 1);
    assert!(matches!(v.get(4), Err(RuntimeError::OutOfBounds { index: 4, len: 4 })));

    let mut arr = FixedArray::new([10, 20, 30]);
    assert_eq!(arr.len(), 3);
    arr.set(1, 99).unwrap();
    assert_eq!(*arr.get(1).unwrap(), 99);
    assert!(matches!(arr.get(3), Err(RuntimeError::OutOfBounds { .. })));

    let mut iv = SpecializedIntVec::with_capacity(5);
    for x in [5, 1, 4, 2, 3] {
        iv.push(x);
    }
    iv.sort();
    assert_eq!(iv.as_slice(), &[1, 2, 3, 4, 5]);
    assert_eq!(iv.checked_sum().unwrap(), 15);

    let mut m = FlatMap::with_capacity(16, 0x1234_5678);
    for i in 0..10 {
        m.insert(i, i * 10);
    }
    let before = m.alloc_events();
    assert_eq!(m.remove(&3), Some(30));
    assert_eq!(m.remove(&7), Some(70));
    assert_eq!(m.alloc_events(), before); // Zero allocations on remove!
    assert_eq!(m.get(&3), None);
    assert_eq!(m.get(&8), Some(&80));

    let mut sm = StrMap::with_capacity(16, 99);
    sm.insert("alpha", 1);
    let before_lookup = sm.alloc_events();
    assert_eq!(sm.get("alpha"), Some(&1));
    assert_eq!(sm.alloc_events(), before_lookup); // Zero temp allocation on lookup!
}

#[test]
fn rc_arc_weak_and_contract_selection() {
    let rc = LocalRc::new(String::from("shared"));
    let weak = rc.downgrade().unwrap();
    let rc2 = rc.try_clone().unwrap();
    assert_eq!(rc.strong_count(), 2);
    drop(rc);
    assert!(weak.upgrade().is_some());
    drop(rc2);
    assert!(weak.upgrade().is_none());

    let arc = SharedArc::new(77usize);
    let aweak = arc.downgrade().unwrap();
    let arc2 = arc.try_clone().unwrap();
    let handle = std::thread::spawn(move || {
        assert_eq!(*arc2.as_ref(), 77);
    });
    handle.join().unwrap();
    drop(arc);
    assert!(aweak.upgrade().is_none());

    let ob = RuntimeObligation {
        version: CONTRACT_VERSION,
        place_id: 1,
        storage: StorageClass::OwnedHeap,
        size_bytes: 64,
        align_bytes: 8,
        proved_non_escaping: true,
        requires_drop_order: false,
    };
    assert_eq!(select_strategy(&ob), StorageClass::Stack);
    let ob_drop = RuntimeObligation {
        requires_drop_order: true,
        ..ob
    };
    assert_eq!(select_strategy(&ob_drop), StorageClass::OwnedHeap);

    let ledger = AllocLedger::new();
    let _o = Owned::try_new(123u64, &ledger, 1024).unwrap();
    assert_eq!(ledger.snapshot().live_bytes, 8);
}

#[test]
fn report_actual_compiler_measured_layouts_and_std_rc_parity() {
    // Print real compiler-measured sizes (never assume type name == size_of!).
    println!("size_of::<G4HeapString>() = {}", std::mem::size_of::<G4HeapString>());
    println!("size_of::<Sso16>() = {}", std::mem::size_of::<Sso16>());
    println!("size_of::<Sso24>() = {}", std::mem::size_of::<Sso24>());
    println!("size_of::<Sso32>() = {}", std::mem::size_of::<Sso32>());
    println!("size_of::<StrView<'_>>() = {}", std::mem::size_of::<StrView<'_>>());
    println!("size_of::<Region>() = {}", std::mem::size_of::<Region>());
    println!("size_of::<LocalRc<u64>>() = {}", std::mem::size_of::<LocalRc<u64>>());
    println!("size_of::<SharedArc<u64>>() = {}", std::mem::size_of::<SharedArc<u64>>());

    // Side-by-side behavioral parity against std::rc::Rc and std::sync::Arc.
    let std_rc = Rc::new(String::from("parity"));
    let std_weak = Rc::downgrade(&std_rc);
    let custom_rc = LocalRc::new(String::from("parity"));
    let custom_weak = custom_rc.downgrade().unwrap();
    assert_eq!(std_rc.as_str(), custom_rc.as_ref().as_str());
    assert_eq!(Rc::strong_count(&std_rc), custom_rc.strong_count());
    drop(std_rc);
    drop(custom_rc);
    assert!(std_weak.upgrade().is_none());
    assert!(custom_weak.upgrade().is_none());

    let std_arc = std::sync::Arc::new(99u64);
    let std_aweak = std::sync::Arc::downgrade(&std_arc);
    let custom_arc = SharedArc::new(99u64);
    let custom_aweak = custom_arc.downgrade().unwrap();
    assert_eq!(*std_arc, *custom_arc.as_ref());
    assert_eq!(std::sync::Arc::strong_count(&std_arc), custom_arc.strong_count());
    drop(std_arc);
    drop(custom_arc);
    assert!(std_aweak.upgrade().is_none());
    assert!(custom_aweak.upgrade().is_none());
}

#[test]
fn region_reset_runs_lifo_destructors_and_reuses_chunk() {
    let order = Rc::new(RefCell::new(Vec::new()));
    struct DropId(usize, Rc<RefCell<Vec<usize>>>);
    impl Drop for DropId {
        fn drop(&mut self) {
            self.1.borrow_mut().push(self.0);
        }
    }
    let mut r = Region::with_chunk_size(256, 4096);
    r.alloc_with_drop(DropId(1, order.clone())).unwrap();
    r.alloc_with_drop(DropId(2, order.clone())).unwrap();
    let chunks_before = r.chunk_bytes_total();
    r.reset();
    assert_eq!(*order.borrow(), vec![2, 1]);
    assert_eq!(r.allocated_bytes(), 0);
    assert_eq!(r.drop_entries_len(), 0);
    assert_eq!(r.chunk_bytes_total(), chunks_before);
    // Reuse existing chunk without allocating new slab.
    let x = r.alloc_plain(7u64).unwrap();
    assert_eq!(*x, 7);
    assert_eq!(r.chunk_bytes_total(), chunks_before);
}
