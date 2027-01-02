//! QA-D10 acceptance: execution-step semantics (docs/G4-D10.md).
//!
//! One step is charged, before the charged action, for entry into a
//! user function call (including main), each while-condition
//! evaluation (including the final false one), and each for-iteration
//! test (one per element begun plus one final exhaustion test on
//! normal completion). The identical table is asserted in
//! tests/test_g4_d10.py, pinning both engines to the same
//! stdout-before-trap for every budget. Expected values are
//! hand-derived from the charge counts in docs/G4-D10.md.

use omnix_compiler::interp::Interpreter;
use omnix_compiler::{compile, Limits};

/// (source, steps, expected stdout lines, completes)
const CASES: &[(&str, u64, &[&str], bool)] = &[
    // Straight-line code charges only main entry.
    (
        "fn main(){print(1);print(2);print(3);print(4);print(5);}",
        1,
        &["1", "2", "3", "4", "5"],
        true,
    ),
    // while: main + 3 true tests + 1 final false test = 5.
    (
        "fn main(){var i=0;while i<3{print(i);i=i+1;}}",
        5,
        &["0", "1", "2"],
        true,
    ),
    (
        "fn main(){var i=0;while i<3{print(i);i=i+1;}}",
        4,
        &["0", "1", "2"],
        false,
    ),
    (
        "fn main(){var i=0;while i<3{print(i);i=i+1;}}",
        3,
        &["0", "1"],
        false,
    ),
    ("fn main(){var i=0;while i<3{print(i);i=i+1;}}", 1, &[], false),
    // while false: main + 1 test = 2.
    ("fn main(){while false{print(1);}print(2);}", 2, &["2"], true),
    ("fn main(){while false{print(1);}print(2);}", 1, &[], false),
    // for: main + 3 iterations + 1 exhaustion test = 5.
    (
        "fn main(){for x in range(0,3){print(x);}}",
        5,
        &["0", "1", "2"],
        true,
    ),
    (
        "fn main(){for x in range(0,3){print(x);}}",
        4,
        &["0", "1", "2"],
        false,
    ),
    (
        "fn main(){for x in range(0,3){print(x);}}",
        3,
        &["0", "1"],
        false,
    ),
    // for over empty: main + exhaustion test = 2.
    (
        "fn main(){for x in range(5,5){print(x);}print(7);}",
        2,
        &["7"],
        true,
    ),
    ("fn main(){for x in range(5,5){print(x);}print(7);}", 1, &[], false),
    // break: main + 3 iterations begun, no exhaustion test = 4.
    (
        "fn main(){for x in [10,20,30,40]{if x==30{break;}print(x);}print(99);}",
        4,
        &["10", "20", "99"],
        true,
    ),
    (
        "fn main(){for x in [10,20,30,40]{if x==30{break;}print(x);}print(99);}",
        3,
        &["10", "20"],
        false,
    ),
    // continue still charges each iteration test: main + 4 + 1 = 6.
    (
        "fn main(){for x in range(0,4){if x%2==0{continue;}print(x);}}",
        6,
        &["1", "3"],
        true,
    ),
    (
        "fn main(){for x in range(0,4){if x%2==0{continue;}print(x);}}",
        5,
        &["1", "3"],
        false,
    ),
    // Recursion: main + f(3)+f(2)+f(1)+f(0) entries = 5.
    (
        "fn f(n:Int)->Int{if n<=0{return 0;}print(n);return f(n-1);}fn main(){print(f(3));}",
        5,
        &["3", "2", "1", "0"],
        true,
    ),
    (
        "fn f(n:Int)->Int{if n<=0{return 0;}print(n);return f(n-1);}fn main(){print(f(3));}",
        4,
        &["3", "2", "1"],
        false,
    ),
    // Call in while condition: main + 3 tests + 3 condition calls = 7;
    // the test charges before the condition, the call before its body.
    (
        "fn c(n:Int)->Bool{print(n);return n<2;}fn main(){var i=0;while c(i){i=i+1;}print(99);}",
        7,
        &["0", "1", "2", "99"],
        true,
    ),
    (
        "fn c(n:Int)->Bool{print(n);return n<2;}fn main(){var i=0;while c(i){i=i+1;}print(99);}",
        6,
        &["0", "1"],
        false,
    ),
    // Nested for: main + (1 + (2+1)) + (1 + (2+1)) + 1 exhaustion = 10.
    (
        "fn main(){for a in range(0,2){for b in range(0,2){print(a*10+b);}}}",
        10,
        &["0", "1", "10", "11"],
        true,
    ),
    (
        "fn main(){for a in range(0,2){for b in range(0,2){print(a*10+b);}}}",
        9,
        &["0", "1", "10", "11"],
        false,
    ),
    // Infinite loop traps after exactly budget-1 iterations.
    (
        "fn main(){var i=0;while true{print(i);i=i+1;}}",
        4,
        &["0", "1", "2"],
        false,
    ),
    // return inside for: main + f entry + 3 iterations, no exhaustion = 5.
    (
        "fn f()->Int{for x in range(0,10){if x==2{return x;}print(x);}return 99;}fn main(){print(f());}",
        5,
        &["0", "1", "2"],
        true,
    ),
    (
        "fn f()->Int{for x in range(0,10){if x==2{return x;}print(x);}return 99;}fn main(){print(f());}",
        4,
        &["0", "1"],
        false,
    ),
    // Unbounded recursion: step trap (budget 5) before depth limit.
    (
        "fn f(n:Int)->Int{print(n);return f(n+1);}fn main(){print(f(0));}",
        5,
        &["0", "1", "2", "3"],
        false,
    ),
];

#[test]
fn exact_stdout_before_trap() {
    for (src, steps, expected, completes) in CASES {
        let (_, mir) = compile(src, &Limits::default()).unwrap();
        let mut interp = Interpreter::new(&mir, *steps, Limits::default()).unwrap();
        let result = interp.run_main();
        assert_eq!(
            interp.output,
            expected.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
            "stdout mismatch: {src} steps={steps}"
        );
        if *completes {
            assert!(result.is_ok(), "expected completion: {src} steps={steps}");
        } else {
            assert_eq!(
                result.unwrap_err().code,
                "OMX-LIMIT-007",
                "expected step trap: {src} steps={steps}"
            );
        }
    }
}

#[test]
fn budget_must_be_positive() {
    let (_, mir) = compile("fn main(){}", &Limits::default()).unwrap();
    assert_eq!(
        Interpreter::new(&mir, 0, Limits::default())
            .err()
            .unwrap()
            .code,
        "OMX-LIMIT-000"
    );
}
