use omnix_compiler::{compile, run, Limits};
fn out(src: &str) -> Vec<String> {
    run(src, &Limits::default(), 10_000_000).expect("run")
}
fn err_code(src: &str) -> &'static str {
    compile(src, &Limits::default()).unwrap_err().code
}
#[test]
fn collections_and_map() {
    assert_eq!(out("fn main(){var xs=[3,1,2];push_int(xs,4);sort_int(xs);print(xs);print(xs[0]);var m=map_string_int();map_put(m,\"a\",2);print(map_keys(m));}"),
        vec!["[1, 2, 3, 4]","1","[a]"]);
}
#[test]
fn records_enums_match() {
    let src="struct S{name:String,score:Int} enum Sh{Circle(Float),Empty} fn main(){var s=S{name:\"E\",score:1};s.score=2;print(s.score);let sh=Sh.Circle(2.5);match sh{Circle(r)=>{print(r*2.0);}Empty=>{print(0.0);}}}";
    assert_eq!(out(src), vec!["2", "5.0"]);
}
#[test]
fn option_result_for_break() {
    let src="fn main(){var total=0;for i in range(0,10){if i==3{continue;}if i==6{break;}total=total+i;}print(total);let r:ResultInt=string_to_int(\"x\");match r{Ok(v)=>{print(v);}Err(e)=>{print(e);}}}";
    assert_eq!(out(src), vec!["12", "invalid integer: x"]);
}
#[test]
fn uint_float_string() {
    assert_eq!(out("fn main(){print(7u+1u);print(1.5+2.25);print(string_len(\"héllo\"));print(\"b\">\"a\");}"),
        vec!["8","3.75","5","true"]);
}
#[test]
fn aliasing_and_bounds() {
    assert_eq!(out("fn main(){var a=[1];var b=a;push_int(a,2);print(len(b));match get_int(a,9){Some(v)=>{print(v);}None=>{print(\"none\");}}}"),
        vec!["2","none"]);
    assert_eq!(
        run(
            "fn main(){let xs=[1];print(xs[5]);}",
            &Limits::default(),
            100000
        )
        .unwrap_err()
        .code,
        "OMX-RUNTIME-004"
    );
}
#[test]
fn invalid_programs_rejected() {
    assert_eq!(
        err_code("fn main(){let x:OptionInt=None;match x{Some(v)=>{print(v);}}}"),
        "OMX-COMP-001"
    );
    assert_eq!(err_code("fn main(){break;}"), "OMX-COMP-001");
    assert_eq!(
        err_code("fn main(){let xs=[1,\"a\"];print(xs);}"),
        "OMX-COMP-001"
    );
    assert_eq!(
        err_code("struct S{a:Int} fn main(){let s=S{a:1,b:2};print(s.a);}"),
        "OMX-COMP-001"
    );
}
#[test]
fn ir_roundtrip_g4() {
    let (_, mir) = compile("fn main(){var xs=[1,2];print(xs);} ", &Limits::default()).unwrap();
    let bytes = omnix_compiler::ir_serde::serialize(&mir).unwrap();
    let back = omnix_compiler::ir_serde::deserialize(&bytes).unwrap();
    assert_eq!(back.version, 2);
    // Tampered IR rejected.
    let mut bad = bytes.clone();
    let n = bad.len();
    bad[n - 1] ^= 0xff;
    assert!(omnix_compiler::ir_serde::deserialize(&bad).is_err());
}
#[test]
fn effects_include_io() {
    let (_, mir) = compile(
        "fn main(){let r=read_file(\"x\");print(1);}",
        &Limits::default(),
    )
    .unwrap();
    assert!(mir.functions[0].effects.contains("filesystem"));
}
#[test]
fn for_in_snapshot_semantics_qa_d3() {
    // Popping the source during iteration must not affect the snapshot.
    let src = "fn main(){var xs=[1,2,3,4,5];var total=0;for x in xs{total=total+x;let p=pop_int(xs);}print(total);print(len(xs));}";
    assert_eq!(out(src), vec!["15", "0"]);
}
#[test]
fn contract_obligations_preserved_in_mir() {
    let src = "fn withdraw(balance:Int,amount:Int)->Int requires amount>0 ensures result>=0 ensures result==balance-amount {return balance-amount;} fn main(){print(withdraw(10,3));}";
    let (_, mir) = compile(src, &Limits::default()).unwrap();
    let f = mir.functions.iter().find(|f| f.name == "withdraw").unwrap();
    assert_eq!(f.contracts.len(), 3);
    assert_eq!(f.contracts[0].kind, "requires");
    assert!(f
        .contracts
        .iter()
        .all(|c| c.enforcement == "runtime-checked"));
    assert_eq!(out(src), vec!["7"]);
    assert_eq!(
        run(
            "fn w(b:Int,a:Int)->Int requires a>0 {return b-a;} fn main(){print(w(1,0));}",
            &Limits::default(),
            100000
        )
        .unwrap_err()
        .code,
        "OMX-CONTRACT-001"
    );
}
#[test]
fn map_aliases_qa_d8() {
    let src = "fn main(){var m=map_string_string();map_put(m,\"a\",\"b\");print(contains(m,\"a\"));print(map_contains(m,\"a\"));match map_remove(m,\"a\"){Some(v)=>{print(v);}None=>{print(\"none\");}}print(map_len(m));}";
    assert_eq!(out(src), vec!["true", "true", "b", "0"]);
}
#[test]
fn contract_metadata_without_enforcement_fails_verification() {
    // P0-2: stripping the runtime assert checks while keeping contract
    // metadata must not verify (assurance would claim MONITORED for a
    // check that never executes).
    let src =
        "fn f(x:Int)->Int requires x!=0 ensures result>=0 {return -1;} fn main(){print(f(1));}";
    let (_, mut mir) = compile(src, &Limits::default()).unwrap();
    for f in &mut mir.functions {
        for b in &mut f.blocks {
            b.instrs.retain(|i| {
                !matches!(&i.kind, omnix_compiler::mir::InstrKind::Builtin { name, .. } if name == "assert")
            });
        }
    }
    assert!(omnix_compiler::verify::verify(&mir).is_err());
}
#[test]
fn contract_multi_return_and_fallthrough_enforcement() {
    // P0-2: ensures cloned per return; stripping ONE return's assert
    // (multi-return, early return, unit fallthrough) must fail verify,
    // while the intact programs verify and run.
    for src in [
        "fn f(x:Int)->Int ensures result>=0 {if x>0{return x;} return 0;} fn main(){print(f(1));}",
        "fn g(x:Int) ensures x>=0 {if x>0{return;} print(x);} fn main(){g(1);}",
        "fn h(x:Int)->Int ensures result>=0 {while x>0{return x;} return 0;} fn main(){print(h(1));}",
        "fn k(x:Int)->Int requires x!=0 ensures result>=0 {return x;} fn main(){print(k(1));}",
    ] {
        let (_, mut mir) = compile(src, &Limits::default()).unwrap();
        assert!(omnix_compiler::verify::verify(&mir).is_ok(), "{src}");
        // Remove exactly one contract assert from a contracted fn.
        let mut removed = false;
        for f in &mut mir.functions {
            if f.contracts.is_empty() || removed {
                continue;
            }
            for b in &mut f.blocks {
                if let Some(pos) = b.instrs.iter().position(|i| {
                    matches!(&i.kind, omnix_compiler::mir::InstrKind::Builtin { name, .. } if name == "assert")
                }) {
                    b.instrs.remove(pos);
                    removed = true;
                    break;
                }
            }
        }
        assert!(removed, "{src}");
        assert!(
            omnix_compiler::verify::verify(&mir).is_err(),
            "stripped one assert must fail: {src}"
        );
    }
}
