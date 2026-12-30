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
    // Hand-built MIR: Copy a 1-element list temp into Array<Int,2>.
    let (_, mut m) = compile(
        "fn main(){let a: Array<Int,2> = [1,2];print(a[0]);}",
        &Limits::default(),
    )
    .unwrap();
    assert!(verify::verify(&m).is_ok(), "exact-length literal verifies");
    // Remove one push_int: known length becomes 1 != 2.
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
        verify::verify(&m).is_err(),
        "wrong-length Array construction must reject"
    );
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
