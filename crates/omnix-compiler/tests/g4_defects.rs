//! Named regressions for G4-exit defects A6/A7/B2/B4/B6/QA-D6/QA-D9.
use omnix_compiler::mir::{Instr, InstrKind, MirLocal, Terminator};
use omnix_compiler::syntax::{Ty, Value};
use omnix_compiler::{compile, run, verify, Limits};

fn base() -> omnix_compiler::mir::MirProgram {
    compile("fn main(){let x=1;print(x);}", &Limits::default())
        .unwrap()
        .1
}

#[test]
fn b4_unreachable_undefined_use_rejected() {
    let mut m = base();
    let span = m.functions[0].span;
    let evil = m.functions[0].locals.len();
    m.functions[0].locals.push(MirLocal {
        name: "evil".into(),
        ty: Ty::Int,
        mutable: false,
        param: false,
        temp: true,
    });
    m.functions[0].blocks.push(omnix_compiler::mir::Block {
        instrs: vec![Instr {
            dest: None,
            kind: InstrKind::Print(evil),
            span,
        }],
        term: Some(Terminator::Unreachable),
        span,
    });
    assert!(verify::verify(&m).is_err());
}

#[test]
fn b2_array_push_and_alias_rejected() {
    // push_int on Array local
    let mut m = base();
    let span = m.functions[0].span;
    let arr = m.functions[0].locals.len();
    m.functions[0].locals.push(MirLocal {
        name: "a".into(),
        ty: Ty::ArrayInt(2),
        mutable: true,
        param: false,
        temp: false,
    });
    let one = m.functions[0].locals.len();
    m.functions[0].locals.push(MirLocal {
        name: "one".into(),
        ty: Ty::Int,
        mutable: false,
        param: false,
        temp: true,
    });
    m.functions[0].blocks[0].instrs.insert(
        0,
        Instr {
            dest: Some(one),
            kind: InstrKind::Const(Value::Int(1)),
            span,
        },
    );
    m.functions[0].blocks[0].instrs.insert(
        1,
        Instr {
            dest: Some(arr),
            kind: InstrKind::Builtin {
                name: "list_int".into(),
                args: vec![],
            },
            span,
        },
    );
    let unit = m.functions[0].locals.len();
    m.functions[0].locals.push(MirLocal {
        name: "u".into(),
        ty: Ty::Unit,
        mutable: false,
        param: false,
        temp: true,
    });
    m.functions[0].blocks[0].instrs.insert(
        2,
        Instr {
            dest: Some(unit),
            kind: InstrKind::Builtin {
                name: "push_int".into(),
                args: vec![arr, one],
            },
            span,
        },
    );
    m.functions[0].effects.insert("mutation");
    m.functions[0].effects.insert("allocation");
    assert!(verify::verify(&m).is_err(), "push on Array must reject");
}

#[test]
fn b6_interp_malformed_builtin_traps() {
    // Hand-built MIR via compile then corrupt builtin arg type in interp:
    // run() verifies first, so exercise Interpreter directly.
    let (_, mut m) = compile(
        "fn main(){var xs=[1];print(len_int(xs));}",
        &Limits::default(),
    )
    .unwrap();
    // Replace list local const: change len_int arg to an Int local.
    let int_local = m.functions[0]
        .locals
        .iter()
        .position(|l| l.ty == Ty::Int)
        .unwrap_or(0);
    for b in &mut m.functions[0].blocks {
        for ins in &mut b.instrs {
            if let InstrKind::Builtin { name, args } = &mut ins.kind {
                if name == "len_int" {
                    args[0] = int_local;
                }
            }
        }
    }
    let mut interp =
        omnix_compiler::interp::Interpreter::new(&m, 100000, Limits::default()).unwrap();
    assert_eq!(interp.run_main().unwrap_err().code, "OMX-RUNTIME-003");
}

#[test]
fn a6_string_limit_join_and_read() {
    let src = "fn main(){var xs=[\"aaaa\",\"bbbb\"];print(str_join(xs,\"-\"));}";
    let lim = Limits {
        max_string_bytes: 5,
        ..Limits::default()
    };
    assert_eq!(run(src, &lim, 100000).unwrap_err().code, "OMX-LIMIT-003");
}

#[test]
fn a7_io_errno_and_exists() {
    // Portable fixture: a real temp dir (exists) and a missing child of
    // it. Hardcoding "/tmp" fails on Windows, where it does not exist.
    // Forward slashes are accepted by Windows file APIs and need no
    // escaping inside an Omnix string literal.
    let dir = std::env::temp_dir().join(format!("omnix-g4-a7-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let existing = dir.to_string_lossy().replace('\\', "/");
    let missing = format!("{existing}/nonexistent-omnix-dir");
    let src = format!(
        "fn main(){{match read_file(\"{missing}/x\"){{Ok(s)=>{{print(s);}}Err(e)=>{{print(e);}}}}print(file_exists(\"{existing}\"));print(file_exists(\"{missing}\"));}}"
    );
    let out = run(&src, &Limits::default(), 100000).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(out[0].contains("No such file or directory"), "{out:?}");
    assert_eq!(out[1], "true");
    assert_eq!(out[2], "false");
}

#[test]
fn qa_d6_nbsp_conversion_rejected() {
    let out = run(
        "fn main(){match string_to_int(\"\\u00a05\"){Ok(v)=>{print(v);}Err(e)=>{print(e);}}}",
        &Limits::default(),
        100000,
    )
    .unwrap();
    assert!(out[0].starts_with("invalid integer"), "{out:?}");
}

#[test]
fn qa_d9_lexer_ascii_whitespace() {
    // U+001D is not whitespace; NBSP outside string is not whitespace.
    assert_eq!(
        compile("fn main(){\u{1d}print(1);}", &Limits::default())
            .unwrap_err()
            .code,
        "OMX-LEX-001"
    );
    assert!(compile("fn main(){\u{a0}print(1);}", &Limits::default()).is_err());
}

#[test]
fn decl_validation_rejects_self_reference() {
    let mut m = base();
    m.structs.push(omnix_compiler::syntax::StructDecl {
        name: "Node".into(),
        span: m.functions[0].span,
        fields: vec![("next".into(), Ty::Record(0), m.functions[0].span)],
    });
    assert!(verify::verify(&m).is_err());
}

#[test]
fn b2_array_wrong_length_construction_rejected() {
    // Source-level: literal length must equal N.
    assert!(compile(
        "fn main(){let a: Array<Int,3> = [1,2];print(a[0]);}",
        &Limits::default()
    )
    .is_err());
    // B2-1: construction is the array_from_list_int_2 conversion, not
    // a retyping Copy; removing a push makes the conversion trap
    // OMX-RUNTIME-003 at runtime (verifier no longer does known-length
    // analysis, the length is checked by the conversion itself).
    let (_, mut m) = compile(
        "fn main(){let a: Array<Int,2> = [1,2];print(a[0]);}",
        &Limits::default(),
    )
    .unwrap();
    assert!(verify::verify(&m).is_ok(), "exact-length literal verifies");
    assert!(
        m.functions[0]
            .blocks
            .iter()
            .flat_map(|b| &b.instrs)
            .any(|i| matches!(
                &i.kind,
                InstrKind::Builtin { name, .. } if name == "array_from_list_int_2"
            )),
        "array literal lowers to conversion builtin"
    );
    let mut removed = false;
    for b in &mut m.functions[0].blocks {
        if let Some(pos) = b
            .instrs
            .iter()
            .position(|i| matches!(&i.kind, InstrKind::Builtin { name, .. } if name == "push_int"))
        {
            b.instrs.remove(pos);
            removed = true;
            break;
        }
    }
    assert!(removed);
    assert!(
        verify::verify(&m).is_ok(),
        "conversion is runtime-checked, verifier accepts the shape"
    );
    let mut interp =
        omnix_compiler::interp::Interpreter::new(&m, 100000, Limits::default()).unwrap();
    assert_eq!(interp.run_main().unwrap_err().code, "OMX-RUNTIME-003");
    // Hand-built Copy from List temp into Array dest is rejected.
    let (_, mut m) = compile(
        "fn main(){let a: Array<Int,2> = [1,2];print(a[0]);}",
        &Limits::default(),
    )
    .unwrap();
    for b in &mut m.functions[0].blocks {
        for ins in &mut b.instrs {
            if let InstrKind::Builtin { name, args } = &ins.kind {
                if name == "array_from_list_int_2" {
                    ins.kind = InstrKind::Copy(args[0]);
                }
            }
        }
    }
    assert!(verify::verify(&m).is_err(), "Copy List->Array must reject");
    // Non-canonical / out-of-range conversion names are unknown builtins.
    for bad in [
        "array_from_list_int_02",
        "array_from_list_int_0",
        "array_from_list_int_65536",
        "array_from_list_int_+2",
        "array_from_list_string_2x",
    ] {
        let (_, mut m) = compile(
            "fn main(){let a: Array<Int,2> = [1,2];print(a[0]);}",
            &Limits::default(),
        )
        .unwrap();
        for b in &mut m.functions[0].blocks {
            for ins in &mut b.instrs {
                if let InstrKind::Builtin { name, .. } = &mut ins.kind {
                    if name == "array_from_list_int_2" {
                        *name = bad.into();
                    }
                }
            }
        }
        assert!(verify::verify(&m).is_err(), "{bad} must reject");
    }
}

#[test]
fn b2_record_enum_array_fields_interp() {
    // B2-2: record/enum Array fields construct, read, assign and match
    // in the interpreter (declared Array type + exact-length value).
    let src = "struct S{a:Array<Int,2>} enum E{Wrap(Array<String,2>),Empty} \
        fn main(){var s=S{a:[1,2]};print(s.a[1]);print(len(s.a)); \
        s.a=[3,4];for x in s.a{print(x);} \
        let e=E.Wrap([\"x\",\"y\"]); \
        match e{Wrap(a)=>{print(str_join(a,\"-\"));print(contains(a,\"y\"));}Empty=>{print(0);}}}";
    let out = run(src, &Limits::default(), 100000).unwrap();
    assert_eq!(out, vec!["2", "2", "3", "4", "x-y", "true"]);
}

#[test]
fn b2_readonly_aliases_and_mutation_rejected() {
    // B2-3: len/contains/get/index/snapshot/str_join read an Array;
    // the snapshot is a mutable List copy.
    let src = "fn main(){let a: Array<Int,3> = [3,1,2];print(len(a)); \
        print(contains(a,1));print(a[0]); \
        match get(a,2){Some(v)=>{print(v);}None=>{print(-1);}} \
        var xs=snapshot_int(a);push_int(xs,4);print(len(xs));print(len(a)); \
        let w: Array<String,2> = [\"a\",\"b\"];print(str_join(w,\",\"));print(len(w));}";
    let out = run(src, &Limits::default(), 100000).unwrap();
    assert_eq!(out, vec!["3", "true", "3", "2", "4", "3", "a,b", "2"]);
    // Mutating builtins and index assignment on Array are rejected.
    for src in [
        "fn main(){let a: Array<Int,2> = [1,2];push_int(a,3);}",
        "fn main(){let a: Array<Int,2> = [1,2];print(pop_int(a));}",
        "fn main(){let a: Array<Int,2> = [1,2];sort_int(a);}",
        "fn main(){let a: Array<Int,2> = [1,2];print(set_int(a,0,9));}",
        "fn main(){var a: Array<Int,2> = [1,2];a[0]=9;print(a[0]);}",
        "fn main(){var a: Array<String,1> = [\"x\"];a[0]=\"y\";}",
    ] {
        assert_eq!(
            compile(src, &Limits::default()).unwrap_err().code,
            "OMX-COMP-001",
            "{src}"
        );
    }
}

#[test]
fn b2_for_over_array_param_and_call_literal() {
    // B2-3: for-over-Array parameter (snapshot on the array local,
    // allocation effect present) and array literal call argument via
    // expected-type propagation.
    let src = "fn sum(a:Array<Int,3>)->Int{var t=0;for x in a{t=t+x;}return t;} \
        fn main(){print(sum([1,2,3]));let w: Array<String,2> = [\"a\",\"b\"]; \
        for s in w{print(s);}}";
    let out = run(src, &Limits::default(), 100000).unwrap();
    assert_eq!(out, vec!["6", "a", "b"]);
    assert!(compile(
        "fn sum(a:Array<Int,3>)->Int{return a[0];} fn main(){print(sum([1,2]));}",
        &Limits::default()
    )
    .is_err());
}

#[test]
fn b2_match_default_array() {
    // Match-result default for Array (and record containing Array)
    // builds n defaults + conversion, with allocation/mutation effects.
    let src = "struct S{a:Array<Int,2>} \
        fn pick(b:Bool)->Array<Int,2>{let a: Array<Int,2> = match b{true=>[7,8],false=>[9,10]};return a;} \
        fn main(){print(pick(true)[1]);print(pick(false)[0]); \
        let s: S = match true{true=>S{a:[5,6]},false=>S{a:[0,0]}};print(s.a[1]);}";
    let out = run(src, &Limits::default(), 100000).unwrap();
    assert_eq!(out, vec!["8", "9", "6"]);
}

#[test]
fn m1_m3_verifier_names_and_types() {
    // M-1: out-of-range Record/Enum ids in locals and results reject.
    let mut m = base();
    m.functions[0].locals.push(MirLocal {
        name: "bad".into(),
        ty: Ty::Record(99),
        mutable: false,
        param: false,
        temp: true,
    });
    assert!(verify::verify(&m).is_err(), "local Record(99) must reject");
    let (_, mut m) = compile(
        "fn f()->Int{return 1;} fn main(){print(f());}",
        &Limits::default(),
    )
    .unwrap();
    m.functions[0].result = Ty::Enum(99);
    assert!(verify::verify(&m).is_err(), "result Enum(99) must reject");
    // M-3: reserved builtin / dynamic / non-identifier / keyword names.
    for bad in [
        "len_int",
        "record_make_0",
        "field_get_0_0",
        "enum_make_0_0",
        "array_from_list_int_2",
        "print",
        "bad-name",
        "9lives",
        "fn",
        "",
    ] {
        let (_, mut m) = compile(
            "fn f()->Int{return 1;} fn main(){print(f());}",
            &Limits::default(),
        )
        .unwrap();
        m.functions[0].name = bad.into();
        // Keep the call site consistent so only the name check can fail.
        for b in &mut m.functions[1].blocks {
            for ins in &mut b.instrs {
                if let InstrKind::Call { name, .. } = &mut ins.kind {
                    *name = bad.into();
                }
            }
        }
        assert!(verify::verify(&m).is_err(), "fn name {bad:?} must reject");
    }
    // Dynamic ids must be canonical decimal.
    let (_, mut m) = compile(
        "struct S{a:Int} fn main(){let s=S{a:1};print(s.a);}",
        &Limits::default(),
    )
    .unwrap();
    for b in &mut m.functions[0].blocks {
        for ins in &mut b.instrs {
            if let InstrKind::Builtin { name, .. } = &mut ins.kind {
                if name == "record_make_0" {
                    *name = "record_make_00".into();
                }
            }
        }
    }
    assert!(verify::verify(&m).is_err(), "record_make_00 must reject");
}

#[test]
fn malformed_mir_negative_cases() {
    // Goto target out of range.
    let mut m = base();
    m.functions[0].blocks[0].term = Some(Terminator::Goto(99));
    assert!(verify::verify(&m).is_err());
    // Dest local out of range.
    let mut m = base();
    let span = m.functions[0].span;
    m.functions[0].blocks[0].instrs.insert(
        0,
        Instr {
            dest: Some(999),
            kind: InstrKind::Const(Value::Int(1)),
            span,
        },
    );
    assert!(verify::verify(&m).is_err());
    // Heap constant in MIR.
    let mut m = base();
    let span = m.functions[0].span;
    let d = m.functions[0].locals.len();
    m.functions[0].locals.push(MirLocal {
        name: "h".into(),
        ty: Ty::ListInt,
        mutable: false,
        param: false,
        temp: true,
    });
    m.functions[0].blocks[0].instrs.insert(
        0,
        Instr {
            dest: Some(d),
            kind: InstrKind::Const(Value::ListInt(std::rc::Rc::new(std::cell::RefCell::new(
                vec![1],
            )))),
            span,
        },
    );
    assert!(verify::verify(&m).is_err());
    // Missing terminator.
    let mut m = base();
    m.functions[0].blocks[0].term = None;
    assert!(verify::verify(&m).is_err());
}
