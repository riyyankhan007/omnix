use omnix_compiler::{compile, ownck, run, Limits};
fn out(src: &str) -> Vec<String> {
    run(src, &Limits::default(), 10_000_000).expect("run")
}
fn err_code(src: &str) -> &'static str {
    compile(src, &Limits::default()).unwrap_err().code
}
#[test]
fn take_consumes_once() {
    let src = "fn eat(take xs: ListInt) -> Int { return len(xs); } fn main(){ var a=[1,2]; print(eat(a)); }";
    assert_eq!(out(src), vec!["2"]);
}
#[test]
fn use_after_take_rejected() {
    let src = "fn eat(take xs: ListInt) -> Int { return len(xs); } fn main(){ var a=[1]; print(eat(a)); print(len(a)); }";
    assert_eq!(err_code(src), "OMX-OWN-001");
}
#[test]
fn double_take_rejected() {
    let src = "fn eat(take xs: ListInt) -> Int { return len(xs); } fn main(){ var a=[1]; print(eat(a)+eat(a)); }";
    assert_eq!(err_code(src), "OMX-OWN-001");
}
#[test]
fn branch_maybe_moved_rejected() {
    let src = "fn eat(take xs: ListInt) -> Int { return len(xs); } fn main(){ var a=[1]; if len(a)>0 { print(eat(a)); } print(len(a)); }";
    assert_eq!(err_code(src), "OMX-OWN-002");
}
#[test]
fn take_in_loop_rejected() {
    let src = "fn eat(take xs: ListInt) -> Int { return len(xs); } fn main(){ var a=[1]; var i=0; while i<2 { print(eat(a)); i=i+1; } }";
    assert!(matches!(err_code(src), "OMX-OWN-001" | "OMX-OWN-002"));
}
#[test]
fn inout_and_borrow_do_not_consume() {
    let src = "fn peek(xs: ListInt) -> Int { return len(xs); } fn bump(inout xs: ListInt) -> Int { return len(xs); } fn main(){ var a=[1,2]; print(peek(a)+bump(a)+len(a)); }";
    assert_eq!(out(src), vec!["6"]);
}
#[test]
fn copy_take_reusable() {
    let src = "fn f(take n: Int) -> Int { return n; } fn main(){ var a=3; print(f(a)+f(a)); }";
    assert_eq!(out(src), vec!["6"]);
}
#[test]
fn reinit_after_take_ok() {
    let src = "fn eat(take xs: ListInt) -> Int { return len(xs); } fn main(){ var a=[1]; print(eat(a)); a=[9,9]; print(len(a)); }";
    assert_eq!(out(src), vec!["1", "2"]);
}
/// Compatibility corpus: G4 aliasing programs must compile+run unchanged.
#[test]
fn compat_aliasing_corpus() {
    let cases: &[(&str, &[&str])] = &[
        ("fn main(){var a=[1];var b=a;push_int(a,2);print(len(b));}", &["2"]),
        ("fn main(){var a=[1];var b=a;var c=b;push_int(c,2);print(len(a));}", &["2"]),
        ("fn f(xs: ListInt) -> Int { push_int(xs,9); return len(xs); } fn main(){var a=[1];print(f(a));print(len(a));}", &["2", "2"]),
        ("fn main(){var s=\"a\";var t=s;print(s);print(t);}", &["a", "a"]),
        ("fn main(){var a=[1,2];print(a);print(a);}", &["[1, 2]", "[1, 2]"]),
        ("fn main(){var i=0;var a=[1];while i<3{push_int(a,i);i=i+1;}print(len(a));}", &["4"]),
        ("fn main(){var a=[1];if len(a)>0{push_int(a,2);}print(len(a));}", &["2"]),
        ("fn id(xs: ListInt) -> ListInt { return xs; } fn main(){var a=[1];var b=id(a);push_int(b,2);print(len(a));}", &["2"]),
        ("fn main(){var m=map_string_int();var n=m;map_put(m,\"x\",1);print(len(map_keys(n)));}", &["1"]),
        ("struct S{v:Int} fn main(){var s=S{v:1};var t=s;t.v=2;print(s.v);}", &["2"]),
    ];
    for (src, want) in cases {
        assert_eq!(out(src), *want, "compat case: {src}");
    }
}
#[test]
fn drop_plan_deterministic() {
    let src = "fn main(){ var a=[1]; var b=[2]; print(len(a)+len(b)); }";
    let (_, mir) = compile(src, &Limits::default()).unwrap();
    let plans = ownck::verify_own(&mir).unwrap();
    let main = &plans["main"];
    assert!(!main.returns.is_empty());
    let (_, uncond, cond) = &main.returns[0];
    assert_eq!(uncond.len(), 2, "a and b dropped: {uncond:?}");
    assert!(uncond[0] > uncond[1], "reverse decl order");
    assert!(cond.is_empty());
}
/// Fuzz-lite: random token soup / mutated programs never panic compiler.
#[test]
fn fuzz_no_panic() {
    let mut seed: u64 = 0x5eed;
    let mut rnd = move || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        (seed >> 33) as usize
    };
    let toks = [
        "fn", "main", "(", ")", "{", "}", "var", "a", "=", "[1]", ";", "print", "take", "inout",
        "ListInt", "len", "if", "while", "return", "eat", ",", ":", "->", "Int", "1", "+",
    ];
    for _ in 0..2000 {
        let n = rnd() % 40;
        let src: String = (0..n)
            .map(|_| toks[rnd() % toks.len()])
            .collect::<Vec<_>>()
            .join(" ");
        let _ = compile(&src, &Limits::default());
    }
    // structured mutations around take
    for i in 0..200 {
        let body = match i % 4 {
            0 => "print(eat(a));print(len(a));",
            1 => "if len(a)>0{print(eat(a));}print(len(a));",
            2 => "var i=0;while i<2{print(eat(a));i=i+1;}",
            _ => "print(eat(a));a=[1];print(len(a));",
        };
        let src = format!(
            "fn eat(take xs: ListInt) -> Int {{ return len(xs); }} fn main(){{ var a=[1]; {body} }}"
        );
        let _ = compile(&src, &Limits::default());
    }
}
#[test]
fn move_out_of_borrow_param_rejected() {
    let src = "fn eat(take xs: ListInt) -> Int { return len(xs); } fn steal(xs: ListInt) -> Int { return eat(xs); } fn main(){ var a=[1]; print(steal(a)); }";
    assert_eq!(err_code(src), "OMX-OWN-003");
}
#[test]
fn inout_must_reinit() {
    let src = "fn eat(take xs: ListInt) -> Int { return len(xs); } fn hollow(inout xs: ListInt) -> Int { return eat(xs); } fn main(){ var a=[1]; print(hollow(a)); }";
    assert_eq!(err_code(src), "OMX-OWN-004");
}

#[test]
fn assignment_move_in_opt_in_fn() {
    // main is all-Borrow: G4 aliasing unchanged (compat corpus). Inside a
    // take fn, var b = xs moves; using xs after is OMX-OWN-001.
    let ok = "fn eat(take xs: ListInt) -> Int { var b=xs; return len(b); } fn main(){ var a=[1,2]; print(eat(a)); }";
    assert_eq!(out(ok), vec!["2"]);
    let bad = "fn eat(take xs: ListInt) -> Int { var b=xs; return len(b)+len(xs); } fn main(){ var a=[1]; print(eat(a)); }";
    assert_eq!(err_code(bad), "OMX-OWN-001");
}
