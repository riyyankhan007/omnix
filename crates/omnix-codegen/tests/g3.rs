use omnix_codegen::{build_executable, compile_object, BuildOptions};
use omnix_compiler::{compile, diagnostics::Limits};
use std::path::PathBuf;
use std::process::Command;

fn build_and_run(src: &str, name: &str) -> (bool, String, String) {
    let (_, mir) = compile(src, &Limits::default()).expect("compile");
    let dir = std::env::temp_dir().join(format!("omnix-g3-test-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out: PathBuf = dir.join(if cfg!(windows) { "prog.exe" } else { "prog" });
    build_executable(&mir, &out, &BuildOptions::default()).expect("build executable");
    let r = Command::new(&out).output().expect("run");
    let _ = std::fs::remove_dir_all(&dir);
    (
        r.status.success(),
        String::from_utf8(r.stdout).unwrap(),
        String::from_utf8(r.stderr).unwrap(),
    )
}

#[test]
fn native_fib_strings_bool_loops() {
    let (ok, stdout, _) = build_and_run(
        "fn fib(n:Int)->Int{var a=0;var b=1;var i=0;while i<n{let t=a+b;a=b;b=t;i=i+1;}return a;}\
         fn main(){print(fib(20));print(\"hé\"+\"llo\"==\"héllo\");print(true&&!false);}",
        "fib",
    );
    assert!(ok);
    assert_eq!(stdout, "6765\ntrue\ntrue\n");
}

#[test]
fn native_traps_preserved() {
    for (src, code) in [
        (
            "fn main(){print(9223372036854775807+1);}",
            "OMX-RUNTIME-001",
        ),
        ("fn main(){print(1/0);}", "OMX-RUNTIME-002"),
        (
            "fn main(){print(-9223372036854775808/-1);}",
            "OMX-RUNTIME-001",
        ),
        (
            "fn f(n:Int)->Int{return f(n+1);}fn main(){print(f(0));}",
            "OMX-LIMIT-007",
        ),
    ] {
        let (ok, stdout, stderr) = build_and_run(src, code);
        assert!(!ok, "{src} should trap");
        assert_eq!(stdout, "", "no output before trap: {src}");
        assert!(
            stderr.contains(code),
            "{src}: stderr {stderr:?} lacks {code}"
        );
    }
    // Output before trap is preserved.
    let (ok, stdout, stderr) = build_and_run("fn main(){print(1);print(1/0);}", "partial");
    assert!(!ok);
    assert_eq!(stdout, "1\n");
    assert!(stderr.contains("OMX-RUNTIME-002"));
}

#[test]
fn windows_object_emission() {
    // COFF object for x86_64-pc-windows-msvc (link/run verified on Windows CI).
    let (_, mir) = compile("fn main(){print(\"hi\");print(1+2);}", &Limits::default()).unwrap();
    let opts = BuildOptions {
        target: Some("x86_64-pc-windows-msvc".into()),
        limits: Limits::default(),
    };
    let obj = compile_object(&mir, &opts).expect("windows object");
    assert!(obj.len() > 100);
    // COFF machine type 0x8664 (AMD64) little-endian at offset 0.
    assert_eq!(&obj[0..2], &[0x64, 0x86]);
    let opts = BuildOptions {
        target: Some("x86_64-unknown-linux-gnu".into()),
        limits: Limits::default(),
    };
    let obj = compile_object(&mir, &opts).expect("linux object");
    assert_eq!(&obj[0..4], b"\x7fELF");
}

#[test]
fn native_array_conversion_and_fields() {
    // B2: array literal conversion, record/enum Array fields,
    // for-over-array, read-only aliases, literal call argument.
    let src = "struct S{a:Array<Int,2>} enum E{Wrap(Array<String,2>),Empty} \
        fn sum(a:Array<Int,3>)->Int{var t=0;for x in a{t=t+x;}return t;} \
        fn main(){var s=S{a:[1,2]};s.a=[3,4];print(s.a[1]);print(len(s.a)); \
        print(sum([1,2,3])); \
        let e=E.Wrap([\"x\",\"y\"]); \
        match e{Wrap(a)=>{print(str_join(a,\"-\"));}Empty=>{print(0);}}}";
    let (ok, stdout, stderr) = build_and_run(src, "array");
    assert!(ok, "stderr: {stderr}");
    assert_eq!(stdout, "4\n2\n6\nx-y\n");
}

#[test]
fn native_array_conversion_wrong_length_traps() {
    // Hand-mutated MIR: one push removed, conversion must trap
    // OMX-RUNTIME-003 in native code, not read out of bounds.
    use omnix_compiler::mir::InstrKind;
    let (_, mut mir) = compile(
        "fn main(){let a: Array<Int,2> = [1,2];print(a[0]);}",
        &Limits::default(),
    )
    .unwrap();
    for b in &mut mir.functions[0].blocks {
        if let Some(pos) = b
            .instrs
            .iter()
            .position(|i| matches!(&i.kind, InstrKind::Builtin { name, .. } if name == "push_int"))
        {
            b.instrs.remove(pos);
            break;
        }
    }
    let dir = std::env::temp_dir().join(format!("omnix-g3-test-{}-arraytrap", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out: PathBuf = dir.join(if cfg!(windows) { "prog.exe" } else { "prog" });
    build_executable(&mir, &out, &BuildOptions::default()).expect("build executable");
    let r = Command::new(&out).output().expect("run");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!r.status.success());
    assert!(
        String::from_utf8_lossy(&r.stderr).contains("OMX-RUNTIME-003"),
        "stderr: {}",
        String::from_utf8_lossy(&r.stderr)
    );
}
