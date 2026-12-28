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
    let raw_args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    let mut args: Vec<String> = Vec::new();
    let mut prog_args_os: Vec<Option<String>> = Vec::new();
    let mut seen_dashdash = false;
    for a in &raw_args {
        if seen_dashdash {
            prog_args_os.push(a.to_str().map(|s| s.to_string()));
            args.push(a.to_string_lossy().into_owned());
        } else if a == "--" {
            seen_dashdash = true;
            args.push("--".into());
        } else {
            match a.to_str() {
                Some(s) => args.push(s.to_string()),
                None => {
                    eprintln!("omnix-rs: OMX-CLI-001: argument is not valid UTF-8");
                    return ExitCode::from(1);
                }
            }
        }
    }
    let json = args.iter().any(|a| a == "--json");
    let mut cmd: Option<String> = None;
    let mut file: Option<String> = None;
    let mut steps: u64 = 1_000_000;
    let mut limits = Limits::default();
    let mut emit: Option<String> = None;
    let mut output: Option<String> = None;
    let mut target: Option<String> = None;
    let mut i = 0;
    let parse_pos = |v: &str| -> Option<u64> { v.parse::<u64>().ok().filter(|x| *x > 0) };
    while i < args.len() {
        match args[i].as_str() {
            "--" => {
                break;
            }
            "--json" => {}
            "--version" => {
                println!("omnix-rs 0.4.0 (G4)");
                return ExitCode::SUCCESS;
            }
            "--steps" | "--max-source-bytes" | "--max-ast-depth" | "--emit" | "-o" | "--output"
            | "--target" => {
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
                if flag == "-o" || flag == "--output" {
                    output = Some(v.clone());
                } else if flag == "--target" {
                    target = Some(v.clone());
                } else if flag == "--emit" {
                    if v != "hir" && v != "mir" && v != "assurance" {
                        return fail(
                            &Diagnostic::new(
                                "OMX-CLI-001",
                                "--emit must be hir, mir or assurance",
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
                "usage: omnix-rs check|run|build <file> [--json] [--emit hir|mir] [--steps N] [-o out] [--target triple]",
                Span::default(),
            ),
            json,
            "omnix-rs",
        );
    };
    if cmd != "check" && cmd != "run" && cmd != "build" {
        return fail(
            &Diagnostic::new(
                "OMX-CLI-001",
                "command must be check, run or build",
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
        if kind == "assurance" {
            // Machine-readable assurance artifact (G4): effects, types,
            // verification status, explicitly unverified assumptions.
            let funcs: Vec<String> = mir_prog
                .functions
                .iter()
                .map(|f| {
                    let params: Vec<String> = f
                        .params
                        .iter()
                        .map(|i| format!("{:?}", f.locals[*i].ty.name()))
                        .collect();
                    let contracts: Vec<String> = f.contracts.iter().map(|c| format!(
                        "{{\"kind\": {:?}, \"expr\": {:?}, \"type\": {:?}, \"line\": {}, \"column\": {}, \"enforcement\": {:?}, \"status\": \"MONITORED\"}}",
                        c.kind, c.expr, c.ty.name(), c.span.line, c.span.column, c.enforcement)).collect();
                    format!(
                        "{{\"name\": {:?}, \"params\": [{}], \"result\": {:?}, \"effects\": {:?}, \"contracts\": [{}]}}",
                        f.name,
                        params.join(","),
                        f.result.name(),
                        f.effects.iter().collect::<Vec<_>>(),
                        contracts.join(",")
                    )
                })
                .collect();
            println!("{{\"schema_version\": 1, \"ir_version\": {}, \"verified\": \"mir-verifier\", \"functions\": [{}], \"unverified_assumptions\": [\"no mathematical proof claimed\", \"conservative GC may retain blocks whose address pattern remains in roots\", \"runtime IO errors are values, not proofs\"]}}",
                mir_prog.version, funcs.join(","));
        } else {
            print!(
                "{}",
                if kind == "hir" {
                    hir::dump_hir(&hir_prog)
                } else {
                    mir::dump_mir(&mir_prog)
                }
            );
        }
        return ExitCode::SUCCESS;
    }
    if cmd == "build" {
        let opts = omnix_codegen::BuildOptions {
            target: target.clone(),
            limits,
        };
        let default_out = {
            let stem = std::path::Path::new(&file)
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "program".into());
            if target.is_some() {
                format!("{stem}.o")
            } else if cfg!(windows) {
                format!("{stem}.exe")
            } else {
                stem
            }
        };
        let out = output.unwrap_or(default_out);
        let result = if target.is_some() {
            omnix_codegen::compile_object(&mir_prog, &opts).and_then(|bytes| {
                std::fs::write(&out, &bytes)
                    .map_err(|e| Diagnostic::new("OMX-IO-001", e.to_string(), Span::default()))?;
                Ok(std::path::PathBuf::from(&out))
            })
        } else {
            omnix_codegen::build_executable(&mir_prog, std::path::Path::new(&out), &opts)
        };
        return match result {
            Ok(path) => {
                let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                if json {
                    println!(
                        "{{\"bytes\": {}, \"ok\": true, \"output\": {:?}, \"schema_version\": 1}}",
                        size,
                        path.display().to_string()
                    );
                } else {
                    println!("built {} ({} bytes)", path.display(), size);
                }
                ExitCode::SUCCESS
            }
            Err(d) => fail(&d, json, &file),
        };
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
    interp.args = prog_args_os;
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
