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
    if f.effects
        .iter()
        .any(|e| !matches!(*e, "output" | "allocation" | "mutation"))
    {
        return Err(("EFFECT", f.span));
    }
    let mut decl = vec![];
    for (i, l) in f.locals.iter().enumerate() {
        if (l.mutable && l.ty != Ty::ListInt)
            || l.param
            || !matches!(
                l.ty,
                Ty::Int | Ty::Bool | Ty::Unit | Ty::String | Ty::ListInt
            )
        {
            return Err(("LOCAL", f.span));
        }
        decl.push(format!("let m{i} {:?}", l.ty));
    }
    if decl.is_empty() {
        return Err(("EMPTY", f.span));
    }
    let b = &f.blocks[0];
    if b.instrs.len() > 255 || f.locals.len() > 64 {
        return Err(("LIMIT", b.span));
    }
    // Only lower a list copy as a relocation when its source is a dead
    // temporary in this single block. Reject any observable alias.
    let mut last = vec![None; f.locals.len()];
    for (pc, ins) in b.instrs.iter().enumerate() {
        let mut mark = |i: usize| last[i] = Some(pc);
        match &ins.kind {
            InstrKind::Const(_) => (),
            InstrKind::Copy(i) | InstrKind::Print(i) => mark(*i),
            InstrKind::Binary { left, right, .. } => {
                mark(*left);
                mark(*right)
            }
            InstrKind::Builtin { args, .. } => {
                for &i in args {
                    mark(i)
                }
            }
            _ => return Err(("INSTRUCTION", ins.span)),
        }
    }
    let mut owners = Vec::new();
    let mut declared = std::collections::HashSet::new();
    let mut ops = vec![];
    let mut spans = vec![];
    for (pc, ins) in b.instrs.iter().enumerate() {
        if let Some(d) = ins.dest {
            if !declared.insert(d) {
                return Err(("REASSIGN", ins.span));
            }
            if matches!(f.locals[d].ty, Ty::String | Ty::ListInt) {
                owners.push(d)
            }
        }
        let op = match (&ins.kind, ins.dest) {
            (InstrKind::Const(Value::String(s)), Some(d)) => {
                if s.len() > 2048 {
                    return Err(("LIMIT", ins.span));
                }
                let hex: String = s.as_bytes().iter().map(|n| format!("{n:02x}")).collect();
                format!("text m{d} x{hex}")
            }
            (InstrKind::Copy(src), Some(d)) if f.locals[*src].ty == Ty::ListInt => {
                if !f.locals[*src].temp || last[*src] != Some(pc) {
                    return Err(("LIST_ALIAS", ins.span));
                }
                owners.retain(|n| n != src);
                format!("move m{src} m{d}")
            }
            (InstrKind::Copy(src), Some(d)) if f.locals[*src].ty == Ty::String => {
                format!("clone_text m{src} m{d}")
            }
            (
                InstrKind::Binary {
                    op: "+",
                    left,
                    right,
                },
                Some(d),
            ) if f.locals[d].ty == Ty::String => format!("concat m{left} m{right} m{d}"),
            (InstrKind::Builtin { name, args }, Some(d)) => {
                match (name.as_str(), args.as_slice()) {
                    ("list_int", []) => format!("list m{d}"),
                    ("push_int", [p, v]) => format!("append m{p} m{v} m{d}"),
                    ("index_int", [p, v]) => format!("at m{p} m{v} m{d}"),
                    ("str_len" | "len_int", [p]) => format!("{name} m{p} m{d}"),
                    _ => return Err(("BUILTIN", ins.span)),
                }
            }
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
    for i in owners.into_iter().rev() {
        ops.push(format!("drop m{i}"));
        spans.push(b.span)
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
            println!("EFFECTS {:?}", mir.functions[0].effects);
            for (i, l) in mir.functions[0].locals.iter().enumerate() {
                println!(
                    "LOCAL m{i} {:?} mutable={} temp={}",
                    l.ty, l.mutable, l.temp
                )
            }
            for (pc, ins) in mir.functions[0].blocks[0].instrs.iter().enumerate() {
                if let InstrKind::Copy(src) = ins.kind {
                    if mir.functions[0].locals[src].ty == Ty::ListInt {
                        println!("LAST_USE_COPY {pc} m{src}")
                    }
                }
            }
            for (pc, s) in spans.iter().enumerate() {
                println!("SPAN {pc} {} {} {}", s.line, s.column, s.byte_offset)
            }
            match typed::verify(&ir) {
                Ok(()) => println!("ADVISORY OK"),
                Err((pc, code)) => println!("ADVISORY {code} {pc} {:?}", spans.get(pc)),
            }
            // Interpret only the supported single block. No native code.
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
