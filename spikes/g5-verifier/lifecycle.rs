//! Rust host experiments only. Every resource owns a heap buffer.
use std::{cell::RefCell, rc::Rc};
type Log = Rc<RefCell<Vec<&'static str>>>;
struct Resource {
    tag: &'static str,
    log: Log,
    _memory: Box<[u8]>,
    fail: bool,
}
fn make(tag: &'static str, log: &Log) -> Resource {
    Resource {
        tag,
        log: log.clone(),
        _memory: vec![1; 128].into_boxed_slice(),
        fail: false,
    }
}
impl Drop for Resource {
    fn drop(&mut self) {
        self.log.borrow_mut().push(self.tag);
        if self.fail {
            panic!("cleanup failed")
        }
    }
}
struct Pair {
    first: Resource,
    second: Resource,
}
struct Region(Vec<Resource>);
impl Drop for Region {
    fn drop(&mut self) {
        while let Some(resource) = self.0.pop() {
            drop(resource)
        }
    }
}
fn build(log: &Log, fail: bool) -> Result<Pair, &'static str> {
    let first = make("first", log);
    if fail {
        return Err("construction");
    }
    Ok(Pair {
        first,
        second: make("second", log),
    })
}
fn propagate(log: &Log) -> Result<(), &'static str> {
    let _outer = make("outer", log);
    let _pair = build(log, true)?;
    Ok(())
}
fn early(log: &Log, stop: bool) {
    let _outer = make("outer", log);
    {
        let _inner = make("inner", log);
        if stop {
            return;
        }
    }
    drop(make("after", log))
}
fn check(name: &str, expected: &[&str], scenario: impl FnOnce(&Log)) {
    let log = Log::default();
    scenario(&log);
    assert_eq!(Rc::strong_count(&log), 1, "retained resource in {name}");
    assert_eq!(log.borrow().as_slice(), expected, "{name}");
    println!("{name} {:?}", log.borrow());
}
fn main() {
    check("explicit", &["one"], |l| drop(make("one", l)));
    check("declaration_order", &["first", "second"], |l| {
        drop(build(l, false).unwrap())
    });
    check("partial_error", &["first", "outer"], |l| {
        assert_eq!(propagate(l), Err("construction"))
    });
    check("partial_move", &["second", "first"], |l| {
        let first;
        {
            let pair = build(l, false).unwrap();
            first = pair.first;
            std::hint::black_box(&pair.second);
        }
        drop(first);
    });
    check("reinit", &["first", "new", "second"], |l| {
        let mut pair = build(l, false).unwrap();
        let old = pair.first;
        pair.first = make("new", l);
        drop(old);
        drop(pair);
    });
    check("early", &["inner", "outer"], |l| early(l, true));
    check("normal", &["inner", "after", "outer"], |l| early(l, false));
    check("regions", &["inner2", "inner1", "outer2", "outer1"], |l| {
        let _outer = Region(vec![make("outer1", l), make("outer2", l)]);
        let _inner = Region(vec![make("inner1", l), make("inner2", l)]);
    });
    // A single panic during ordinary field cleanup unwinds through the remaining field.
    // Never panic again during unwinding. This experiment requires panic=unwind.
    check("cleanup_failure", &["first", "second", "outer"], |l| {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _outer = make("outer", l);
            let mut pair = build(l, false).unwrap();
            pair.first.fail = true;
            drop(pair)
        }));
        let payload = result.expect_err("cleanup must signal failure");
        assert_eq!(payload.downcast_ref::<&str>(), Some(&"cleanup failed"));
    });
}
