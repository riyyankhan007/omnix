#![forbid(unsafe_code)]
use omnix_compiler::{
    compile_bytes,
    diagnostics::{Diagnostic, Limits, Span},
    hir, interp, mir,
};
use std::io::Read;
use std::process::ExitCode;

fn fail(d: &Diagnostic, json: bool, file: &str) -> ExitCode {
    if json {
        eprintln!("{}", d.to_json());
    } else {
        eprintln!("{file}: {d}");
    }
    ExitCode::from(1)
}
fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let json = args.iter().any(|a| a == "--json");
    let mut cmd: Option<String> = None;
    let mut file: Option<String> = None;
    let mut steps: u64 = 1_000_000;
    let mut limits = Limits::default();
    let mut emit: Option<String> = None;
    let mut i = 0;
    let parse_pos = |v: &str| -> Option<u64> { v.parse::<u64>().ok().filter(|x| *x > 0) };
    while i < args.len() {
        match args[i].as_str() {
            "--json" => {}
            "--version" => {
                println!("omnix-rs 0.2.0 (G2)");
                return ExitCode::SUCCESS;
            }
            "--steps" | "--max-source-bytes" | "--max-ast-depth" | "--emit" => {
                let flag = args[i].clone();
                i += 1;
                let Some(v) = args.get(i) else {
                    return fail(
                        &Diagnostic::new(
                            "OMX-CLI-001",
                            format!("{flag} requires a value"),
                            Span::default(),
                        ),
                        json,
                        "omnix-rs",
                    );
                };
                if flag == "--emit" {
                    if v != "hir" && v != "mir" {
                        return fail(
                            &Diagnostic::new(
                                "OMX-CLI-001",
                                "--emit must be hir or mir",
                                Span::default(),
                            ),
                            json,
                            "omnix-rs",
                        );
                    }
                    emit = Some(v.clone());
                } else {
                    let Some(n) = parse_pos(v) else {
                        return fail(
                            &Diagnostic::new(
                                "OMX-CLI-001",
                                format!("{flag} must be a positive integer"),
                                Span::default(),
                            ),
                            json,
                            "omnix-rs",
                        );
                    };
                    match flag.as_str() {
                        "--steps" => steps = n,
                        "--max-source-bytes" => limits.max_source_bytes = n as usize,
                        _ => {
                            limits.max_ast_depth = n as usize;
                            limits.max_expr_depth = n as usize;
                        }
                    }
                }
            }
            s if s.starts_with("--") => {
                return fail(
                    &Diagnostic::new(
                        "OMX-CLI-001",
                        format!("unknown argument {s}"),
                        Span::default(),
                    ),
                    json,
                    "omnix-rs",
                );
            }
            s if cmd.is_none() => cmd = Some(s.to_string()),
            s if file.is_none() => file = Some(s.to_string()),
            s => {
                return fail(
                    &Diagnostic::new(
                        "OMX-CLI-001",
                        format!("unexpected argument {s}"),
                        Span::default(),
                    ),
                    json,
                    "omnix-rs",
                )
            }
        }
        i += 1;
    }
    let (Some(cmd), Some(file)) = (cmd, file) else {
        return fail(
            &Diagnostic::new(
                "OMX-CLI-001",
                "usage: omnix-rs check|run <file> [--json] [--emit hir|mir] [--steps N]",
                Span::default(),
            ),
            json,
            "omnix-rs",
        );
    };
    if cmd != "check" && cmd != "run" {
        return fail(
            &Diagnostic::new(
                "OMX-CLI-001",
                "command must be check or run",
                Span::default(),
            ),
            json,
            &file,
        );
    }
    // Bounded read: at most limit+1 bytes.
    let raw = match std::fs::File::open(&file) {
        Ok(mut f) => {
            let mut buf = Vec::new();
            match f
                .by_ref()
                .take(limits.max_source_bytes as u64 + 1)
                .read_to_end(&mut buf)
            {
                Ok(_) => buf,
                Err(e) => {
                    return fail(
                        &Diagnostic::new("OMX-IO-001", e.to_string(), Span::default()),
                        json,
                        &file,
                    )
                }
            }
        }
        Err(e) => {
            return fail(
                &Diagnostic::new(
                    "OMX-IO-001",
                    format!("cannot read {file}: {e}"),
                    Span::default(),
                ),
                json,
                &file,
            )
        }
    };
    let (hir_prog, mir_prog) = match compile_bytes(&raw, &limits) {
        Ok(v) => v,
        Err(d) => return fail(&d, json, &file),
    };
    if let Some(kind) = emit {
        print!(
            "{}",
            if kind == "hir" {
                hir::dump_hir(&hir_prog)
            } else {
                mir::dump_mir(&mir_prog)
            }
        );
        return ExitCode::SUCCESS;
    }
    if cmd == "check" {
        if json {
            let effects: Vec<String> = mir_prog
                .functions
                .iter()
                .flat_map(|f| f.effects.iter().map(|e| e.to_string()))
                .collect();
            println!("{{\"effects\": {:?}, \"functions\": {}, \"ir_version\": {}, \"ok\": true, \"schema_version\": 1}}",
                effects,mir_prog.functions.len(),mir_prog.version);
        } else {
            println!("OK");
        }
        return ExitCode::SUCCESS;
    }
    let mut interp = match interp::Interpreter::new(&mir_prog, steps, limits) {
        Ok(v) => v,
        Err(d) => return fail(&d, json, &file),
    };
    match interp.run_main() {
        Ok(()) => {
            for line in &interp.output {
                println!("{line}");
            }
            ExitCode::SUCCESS
        }
        Err(d) => {
            for line in &interp.output {
                println!("{line}");
            }
            fail(&d, json, &file)
        }
    }
}
