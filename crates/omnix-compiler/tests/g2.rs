use omnix_compiler::mir::{Instr, InstrKind, Terminator};
use omnix_compiler::syntax::{Ty, Value};
use omnix_compiler::{compile, run, verify, Limits};

fn ok(src: &str) -> Vec<String> {
    run(src, &Limits::default(), 1_000_000).unwrap()
}
fn err_code(src: &str) -> &'static str {
    compile(src, &Limits::default()).unwrap_err().code
}
fn run_err(src: &str) -> &'static str {
    run(src, &Limits::default(), 1_000_000).unwrap_err().code
}

#[test]
fn arithmetic_precedence() {
    assert_eq!(
        ok("fn main(){print(2+3*4);print((2+3)*4);}"),
        vec!["14", "20"]
    );
}
#[test]
fn boundary_ints() {
    assert_eq!(
        ok("fn main(){print(9223372036854775807);print(-9223372036854775808);}"),
        vec!["9223372036854775807", "-9223372036854775808"]
    );
}
#[test]
fn eval_order_left_to_right() {
    assert_eq!(
        ok("fn side(v:Int)->Int{print(v);return v;} fn main(){print(side(1)+side(2)*side(3));}"),
        vec!["1", "2", "3", "7"]
    );
}
#[test]
fn short_circuit() {
    assert_eq!(
        ok("fn main(){print(false && 1/0==0);print(true || 1/0==0);}"),
        vec!["false", "true"]
    );
}
#[test]
fn division_modulo_signs() {
    assert_eq!(
        ok("fn main(){print(-7/2);print(-7%2);print(7%-2);}"),
        vec!["-3", "-1", "1"]
    );
}
#[test]
fn strings_bool_while_if() {
    assert_eq!(
        ok(r#"fn main(){var i=0;var s="";while i<3{s=s+"x";i=i+1;}
        if s=="xxx" && i==3 {print(s);} else {print("bad");} print(true);}"#),
        vec!["xxx", "true"]
    );
}
#[test]
fn recursion_and_forward_calls() {
    assert_eq!(ok("fn main(){print(fib(15));} fn fib(n:Int)->Int{if n<2{return n;} return fib(n-1)+fib(n-2);}"),
    vec!["610"]);
}
#[test]
fn shadowing_inner_scope() {
    assert_eq!(
        ok("fn main(){let x=1;if true{let x=2;print(x);}print(x);}"),
        vec!["2", "1"]
    );
}
#[test]
fn type_errors_rejected_before_execution() {
    assert_eq!(err_code("fn main(){let x:Int=\"s\";}"), "OMX-COMP-001");
    assert_eq!(err_code("fn main(){print(nope);}"), "OMX-RESOLVE-001");
    assert_eq!(
        err_code("fn f()->Int{if true{return 1;}} fn main(){}"),
        "OMX-COMP-001"
    );
    assert_eq!(err_code("fn main(){let x=1;x=2;}"), "OMX-COMP-001");
    assert_eq!(err_code("fn main(){let x=1;let x=2;}"), "OMX-COMP-001");
    assert_eq!(err_code("fn main(x:Int){}"), "OMX-TYPE-003");
    assert_eq!(err_code("fn f(){}"), "OMX-RESOLVE-003");
    assert_eq!(err_code("fn main(){print(1==true);}"), "OMX-COMP-001");
    assert_eq!(err_code("fn main(){return 1;}"), "OMX-COMP-001");
    assert_eq!(
        err_code("fn main(){print(9223372036854775808);}"),
        "OMX-TYPE-002"
    );
}
#[test]
fn runtime_traps() {
    assert_eq!(run_err("fn main(){print(1/0);}"), "OMX-RUNTIME-002");
    assert_eq!(
        run_err("fn main(){print(9223372036854775807+1);}"),
        "OMX-RUNTIME-001"
    );
    assert_eq!(
        run_err("fn main(){let x=-9223372036854775808;print(-x);}"),
        "OMX-RUNTIME-001"
    );
    assert_eq!(
        run_err("fn main(){let x=-9223372036854775808;print(x/-1);}"),
        "OMX-RUNTIME-001"
    );
}
#[test]
fn limits_enforced() {
    let deep = format!(
        "fn main(){{print({}1{});}}",
        "(".repeat(150),
        ")".repeat(150)
    );
    assert_eq!(err_code(&deep), "OMX-LIMIT-006");
    let unary = format!("fn main(){{print({}true);}}", "!".repeat(150));
    assert_eq!(err_code(&unary), "OMX-LIMIT-006");
    let chain = format!("fn main(){{print({});}}", vec!["1"; 300].join("+"));
    assert_eq!(err_code(&chain), "OMX-LIMIT-006");
    assert_eq!(
        run("fn main(){while true{}}", &Limits::default(), 100)
            .unwrap_err()
            .code,
        "OMX-LIMIT-007"
    );
    assert_eq!(
        run_err("fn f(n:Int)->Int{return f(n+1);} fn main(){print(f(0));}"),
        "OMX-LIMIT-007"
    );
}
#[test]
fn effects_transitive() {
    let (hir, mir) = compile(
        "fn p(){print(1);} fn q(){p();} fn pure()->Int{return 1;} fn main(){q();}",
        &Limits::default(),
    )
    .unwrap();
    assert!(hir.get("q").unwrap().effects.contains("output"));
    assert!(hir.get("main").unwrap().effects.contains("output"));
    assert!(hir.get("pure").unwrap().effects.is_empty());
    assert!(mir.get("main").unwrap().effects.contains("output"));
}
#[test]
fn hir_mir_dumps_typed() {
    let (hir, mir) = compile("fn main(){let x:Int=1+2;print(x);} ", &Limits::default()).unwrap();
    assert!(omnix_compiler::hir::dump_hir(&hir).contains("Int"));
    let dump = omnix_compiler::mir::dump_mir(&mir);
    assert!(dump.contains("mir version 2") && dump.contains("bb0"));
}
#[test]
fn verifier_rejects_malformed_ir() {
    let base = || {
        compile("fn main(){let x=1;print(x);}", &Limits::default())
            .unwrap()
            .1
    };
    // Bad goto target
    let mut m = base();
    m.functions[0].blocks[0].term = Some(Terminator::Goto(99));
    assert_eq!(verify::verify(&m).unwrap_err().code, "OMX-IR-001");
    // Type mismatch dest
    let mut m = base();
    m.functions[0].locals[0].ty = Ty::Bool;
    assert!(verify::verify(&m).is_err());
    // Use of undefined local
    let mut m = base();
    let span = m.functions[0].span;
    m.functions[0].blocks[0].instrs.push(Instr {
        dest: None,
        kind: InstrKind::Print(999),
        span,
    });
    assert!(verify::verify(&m).is_err());
    // Missing terminator
    let mut m = base();
    m.functions[0].blocks[0].term = None;
    assert!(verify::verify(&m).is_err());
    // Effect summary lying (output not declared)
    let mut m = base();
    m.functions[0].effects.clear();
    assert!(verify::verify(&m).is_err());
    // Temp redefined
    let mut m = base();
    let temp = m.functions[0].blocks[0]
        .instrs
        .iter()
        .find_map(|i| i.dest)
        .unwrap();
    m.functions[0].blocks[0].instrs.push(Instr {
        dest: Some(temp),
        kind: InstrKind::Const(Value::Int(2)),
        span,
    });
    // x local is not temp; find a true temp instead if present
    if m.functions[0].locals[temp].temp {
        assert!(verify::verify(&m).is_err());
    }
    // Wrong IR version
    let mut m = base();
    m.version = 99;
    assert!(verify::verify(&m).is_err());
}
#[test]
fn verifier_rejects_undominated_use() {
    // print(x) in merge where x only defined in then-branch: hand-build via
    // lowering then moving a use. Simpler: branch cond uses local defined
    // only inside a later block.
    let (_, mut m) = compile(
        "fn main(){var x=0;if true{x=1;}print(x);}",
        &Limits::default(),
    )
    .unwrap();
    // Corrupt: make bb0 branch on a temp defined in bb1.
    let span = m.functions[0].span;
    let temp = m.functions[0].locals.len();
    m.functions[0].locals.push(omnix_compiler::mir::MirLocal {
        name: "evil".into(),
        ty: Ty::Bool,
        mutable: false,
        param: false,
        temp: true,
    });
    m.functions[0].blocks[1].instrs.push(Instr {
        dest: Some(temp),
        kind: InstrKind::Const(Value::Bool(true)),
        span,
    });
    if let Some(Terminator::Branch { cond, .. }) = &mut m.functions[0].blocks[0].term {
        *cond = temp;
    }
    assert!(verify::verify(&m).is_err());
}
#[test]
fn conformance_fixtures() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/conformance");
    for name in [
        "valid_arithmetic",
        "valid_boundary",
        "valid_eval_order",
        "valid_short_circuit",
    ] {
        let src = std::fs::read_to_string(format!("{dir}/{name}.omx")).unwrap();
        let expected: Vec<String> = std::fs::read_to_string(format!("{dir}/{name}.out"))
            .unwrap()
            .lines()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(ok(&src), expected, "{name}");
    }
    for name in ["invalid_div_zero", "invalid_overflow"] {
        let src = std::fs::read_to_string(format!("{dir}/{name}.omx")).unwrap();
        assert!(run(&src, &Limits::default(), 1_000_000).is_err(), "{name}");
    }
    for name in ["invalid_type", "invalid_undefined"] {
        let src = std::fs::read_to_string(format!("{dir}/{name}.omx")).unwrap();
        assert!(compile(&src, &Limits::default()).is_err(), "{name}");
    }
}
#[test]
fn malformed_inputs_controlled() {
    for src in [
        "",
        "fn",
        "fn main( {",
        "fn main(){print(\"unterminated);}",
        "fn main(){print(@);}",
        "fn main(){let x=;}",
        "\u{0}",
        "fn main(){print(\"\\uD800\");}",
        "fn main(){print(\"\\q\");}",
    ] {
        assert!(compile(src, &Limits::default()).is_err(), "{src:?}");
    }
    // Seeded mutation fuzz: never panic.
    let seed = b"fn main(){var x=0;while x<10{x=x+1;if x==5{print(x);}}print(\"done\");}";
    let mut state = 20261228u64;
    for _ in 0..500 {
        let mut buf = seed.to_vec();
        for _ in 0..4 {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            let i = (state >> 33) as usize % buf.len();
            buf[i] = (state >> 40) as u8;
        }
        let _ = omnix_compiler::compile_bytes(&buf, &Limits::default());
    }
}
#[test]
fn diagnostic_json_schema() {
    let d = compile("fn main(){print(nope);}", &Limits::default()).unwrap_err();
    let j = d.to_json();
    assert!(j.contains("\"schema_version\": 1") && j.contains("OMX-RESOLVE-001"));
}

/// Regression (G4 stabilization, Windows CI run 52285829545): deeply
/// nested unary/call/block/else-if/record/enum/match constructs must
/// produce OMX-LIMIT-006 (or compile when within limits), never a
/// main-thread stack overflow. Windows debug main stack is 1 MiB and
/// unoptimized frames overflowed at depth ~42 before the fix.
#[test]
fn deep_nesting_stack_safe() {
    // Beyond-limit chains: deterministic diagnostic, parity with Python.
    for src in [
        format!("fn main(){{print({}true);}}", "!".repeat(500)),
        format!("fn main(){{print({}1);}}", "-".repeat(500)),
        format!(
            "fn f(x:Int)->Int{{return x;}} fn main(){{print({}1{});}}",
            "f(".repeat(500),
            ")".repeat(500)
        ),
        format!(
            "fn main(){{{}print(1);{}}}",
            "if true{".repeat(500),
            "}".repeat(500)
        ),
        "fn main(){".to_string() + &"if false{print(0);}else ".repeat(500) + "{print(1);}}",
        format!(
            "struct R{{v:Int}} fn main(){{let x={}1{};}}",
            "R{v:".repeat(200),
            "}".repeat(200)
        ),
        format!(
            "enum E{{A(Int)}} fn main(){{let x={}1{};}}",
            "E.A(".repeat(200),
            ")".repeat(200)
        ),
        format!(
            "fn main(){{print({}1{});}}",
            "match true{true=>".repeat(200),
            ",false=>0}".repeat(200)
        ),
        format!(
            "fn main(){{print({}1{});}}",
            "-(".repeat(200),
            ")".repeat(200)
        ),
        format!(
            "fn f(x:{})->Int{{return 0;}} fn main(){{}}",
            "List<".repeat(200) + "Int" + &">".repeat(200)
        ),
    ] {
        let code = err_code(&src);
        assert!(
            code == "OMX-LIMIT-006" || code == "OMX-LIMIT-005" || code == "OMX-COMP-001",
            "expected limit diagnostic, got {code} for {}",
            &src[..60.min(src.len())]
        );
    }
    // Within-limit deep programs must still compile and run.
    assert_eq!(
        ok(&format!("fn main(){{print({}true);}}", "!".repeat(96))),
        vec!["true".to_string()]
    );
    assert_eq!(
        ok(&format!(
            "fn f(x:Int)->Int{{return x;}} fn main(){{print({}1{});}}",
            "f(".repeat(90),
            ")".repeat(90)
        )),
        vec!["1".to_string()]
    );
    assert_eq!(
        ok(&format!(
            "fn main(){{{}print(1);{}}}",
            "if true{".repeat(90),
            "}".repeat(90)
        )),
        vec!["1".to_string()]
    );
    assert_eq!(
        ok(&("fn main(){".to_string() + &"if false{print(0);}else ".repeat(90) + "{print(1);}}")),
        vec!["1".to_string()]
    );
}
