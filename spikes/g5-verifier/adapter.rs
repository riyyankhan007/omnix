//! Read-only advisory projection. Production code never imports this file.
use omnix_compiler::{
    mir::{InstrKind, MirProgram, Terminator, IR_VERSION},
    syntax::{Ty, Value},
    Limits, Span,
};
mod typed;
type Failure = (&'static str, Span);
fn translate(m: &MirProgram) -> Result<(String, Vec<Span>), Failure> {
    if m.version != IR_VERSION
        || m.functions.len() != 1
        || !m.enums.is_empty()
        || !m.structs.is_empty()
    {
        return Err(("PROGRAM", Span::default()));
    }
    let f = &m.functions[0];
    if f.name != "main"
        || !f.params.is_empty()
        || f.result != Ty::Unit
        || !f.contracts.is_empty()
        || f.blocks.len() != 1
    {
        return Err(("SIGNATURE_OR_CFG", f.span));
    }
    if f.effects.iter().any(|e| *e != "output") {
        return Err(("EFFECT", f.span));
    }
    let mut decl = vec![];
    for (i, l) in f.locals.iter().enumerate() {
        if l.mutable || l.param || !matches!(l.ty, Ty::Int | Ty::Bool | Ty::Unit) {
            return Err(("LOCAL", f.span));
        }
        decl.push(format!("let m{i} {:?}", l.ty));
    }
    if decl.is_empty() {
        return Err(("EMPTY", f.span));
    }
    let b = &f.blocks[0];
    let mut ops = vec![];
    let mut spans = vec![];
    for ins in &b.instrs {
        let op = match (&ins.kind, ins.dest) {
            (InstrKind::Const(Value::Unit), Some(d)) => format!("const m{d} unit"),
            (InstrKind::Const(Value::Int(n)), Some(d)) => format!("const m{d} {n}"),
            (InstrKind::Const(Value::Bool(v)), Some(d)) => format!("const m{d} {v}"),
            (InstrKind::Copy(src), Some(d)) => format!("copy m{src} m{d}"),
            (InstrKind::Print(i), None) => format!("output m{i}"),
            _ => return Err(("INSTRUCTION", ins.span)),
        };
        ops.push(op);
        spans.push(ins.span);
    }
    if !matches!(b.term, Some(Terminator::Return(None))) {
        return Err(("TERMINATOR", b.span));
    }
    ops.push("ok".into());
    spans.push(b.span);
    Ok((format!("{}|{}", decl.join(";"), ops.join(";")), spans))
}
fn main() {
    use std::io::Read;
    let mut source = String::new();
    if std::io::stdin()
        .take(65537)
        .read_to_string(&mut source)
        .is_err()
        || source.len() > 65536
    {
        println!("REJECT INPUT");
        return;
    }
    let limits = Limits::default();
    let Ok((_, mir)) = omnix_compiler::compile(&source, &limits) else {
        println!("REJECT FRONTEND");
        return;
    };
    match translate(&mir) {
        Err((why, span)) => println!("REJECT {why} {span:?}"),
        Ok((ir, spans)) => {
            println!("IR v2 {ir}");
            for (pc, s) in spans.iter().enumerate() {
                println!("SPAN {pc} {} {} {}", s.line, s.column, s.byte_offset)
            }
            match typed::verify(&ir) {
                Ok(()) => println!("ADVISORY OK"),
                Err((pc, code)) => println!("ADVISORY {code} {pc} {:?}", spans.get(pc)),
            }
            // Interpret only the supported, finite scalar subset. No native code.
            match omnix_compiler::run(&source, &limits, 10000) {
                Ok(lines) => {
                    for l in lines {
                        println!("G4 {l}")
                    }
                }
                Err(_) => println!("REJECT INTERPRETER"),
            }
        }
    }
}
