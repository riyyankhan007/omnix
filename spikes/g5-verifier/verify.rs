mod typed;
use std::{
    collections::{HashSet, VecDeque},
    io::{self, BufRead, Read},
};
type Error = &'static str;
type Result<T> = std::result::Result<T, Error>;
// Places are masks of disjoint leaf slots. Arena is always a subset of live.
// A live nontrivial bit also represents exactly one pending cleanup duty.
#[derive(Clone, Copy, Hash, PartialEq, Eq)]
struct State {
    live: u16,
    arena: u16,
    open: bool,
    loans: [(u16, bool); 4],
}
const PARAM: u16 = 256;
fn place(s: &str) -> Result<u16> {
    Ok(match s {
        "x" => 3,
        "x.a" => 1,
        "x.b" => 2,
        "y" => 12,
        "y.a" => 4,
        "y.b" => 8,
        "z" => 16,
        "v" => 32,
        "w" => 64,
        "t" => 128,
        "p" => PARAM,
        _ => return Err("PLACE"),
    })
}
fn kind(m: u16) -> u8 {
    match m {
        3 | 12 => 1,
        32 | 64 => 2,
        128 => 3,
        256 => 4,
        _ => 0,
    }
}
fn reg(s: &str) -> Result<usize> {
    match s {
        "a" => Ok(0),
        "b" => Ok(1),
        "c" => Ok(2),
        "d" => Ok(3),
        _ => Err("REGISTER"),
    }
}
fn number(s: &str) -> Result<usize> {
    s.parse().map_err(|_| "NUMBER")
}
fn step(s: &mut State, i: &[&str]) -> Result<()> {
    let ready = |m| {
        if s.live & m == m {
            Ok(())
        } else {
            Err("UNINIT")
        }
    };
    let free = |m, write| {
        if s.loans.iter().any(|&(p, e)| p & m != 0 && (write || e)) {
            Err("ALIAS")
        } else {
            Ok(())
        }
    };
    match i {
        ["open"] if !s.open => s.open = true,
        ["close"] if s.open => {
            free(s.arena, true)?;
            s.live &= !s.arena;
            s.arena = 0;
            s.open = false
        }
        ["open" | "close"] => return Err("REGION"),
        ["init" | "alloc", p] => {
            let m = place(p)?;
            if s.live & m != 0 {
                return Err("OVERWRITE");
            }
            if i[0] == "alloc" {
                if !s.open {
                    return Err("REGION");
                }
                s.arena |= m
            }
            s.live |= m
        }
        ["read" | "write" | "push" | "drop" | "send" | "return" | "capture", p] => {
            let m = place(p)?;
            ready(m)?;
            free(m, i[0] != "read")?;
            if m == PARAM && i[0] != "read" {
                return Err("PUBLIC");
            }
            if i[0] == "push" && kind(m) != 0 {
                return Err("TYPE");
            }
            if matches!(i[0], "send" | "return" | "capture") {
                if s.arena & m != 0 {
                    return Err("ESCAPE");
                }
                if i[0] == "send" && m == 128 {
                    return Err("THREAD");
                }
            }
            if matches!(i[0], "drop" | "send" | "return" | "capture") {
                s.live &= !m;
                s.arena &= !m
            }
        }
        ["move" | "copy", p, q] => {
            let (m, n) = (place(p)?, place(q)?);
            ready(m)?;
            if kind(m) != kind(n) || m == PARAM {
                return Err("TYPE");
            }
            let copy = i[0] == "copy";
            if copy && kind(m) != 2 {
                return Err("NONCOPY");
            }
            free(m, !copy)?;
            if s.live & n != 0 {
                return Err("OVERWRITE");
            }
            if !copy {
                s.live &= !m;
                s.arena |= ((s.arena & m) >> m.trailing_zeros()) << n.trailing_zeros();
                s.arena &= !m
            }
            s.live |= n
        }
        ["share" | "mut" | "view" | "closure", r, p] => {
            let m = place(p)?;
            let l = reg(r)?;
            ready(m)?;
            let exclusive = i[0] == "mut";
            if exclusive && m == PARAM {
                return Err("PUBLIC");
            }
            if i[0] == "view" && kind(m) != 0 {
                return Err("TYPE");
            }
            if s.loans[l].0 != 0 {
                return Err("BUSY");
            }
            free(m, exclusive)?;
            s.loans[l] = (m, exclusive)
        }
        ["use" | "end" | "edit" | "escape", r] => {
            let l = reg(r)?;
            let (m, e) = s.loans[l];
            if m == 0 {
                return Err("EXPIRED");
            }
            match i[0] {
                "end" => s.loans[l] = (0, false),
                "edit" if !e => return Err("READONLY"),
                "escape" => return Err("ESCAPE"),
                _ => (),
            }
        }
        ["origin", r, p] => {
            let m = s.loans[reg(r)?].0;
            if m == 0 {
                return Err("EXPIRED");
            }
            if m != PARAM || *p != "p" {
                return Err("ORIGIN");
            }
        }
        ["array", n, k] => {
            let a = number(n)?;
            if a == 0 || a > 4096 || a != number(k)? {
                return Err("LENGTH");
            }
        }
        ["ok" | "err"] => {
            if s.loans.iter().any(|x| x.0 != 0) {
                return Err("LOAN");
            }
            if s.open {
                return Err("REGION");
            }
            if s.live & !(PARAM | 96) != 0 {
                return Err("LEAK");
            }
        }
        _ => return Err("UNSUPPORTED"),
    };
    Ok(())
}
pub fn verify(line: &str) -> std::result::Result<(), (usize, Error)> {
    if line.len() > 8192 {
        return Err((0, "LIMIT"));
    }
    if let Some(body) = line.strip_prefix("v2 ") {
        return typed::verify(body);
    }
    let ops: Vec<Vec<_>> = line
        .split(';')
        .map(|x| x.split_ascii_whitespace().collect())
        .collect();
    if ops.len() > 256 {
        return Err((0, "LIMIT"));
    }
    // A join is union of whole reachable states, preserving correlations
    // between loans, ownership and region membership through back edges.
    let mut seen = HashSet::new();
    let mut reached = vec![false; ops.len()];
    let mut todo = VecDeque::from([(
        0usize,
        State {
            live: PARAM,
            arena: 0,
            open: false,
            loans: [(0, false); 4],
        },
    )]);
    let mut exit = false;
    while let Some((pc, mut state)) = todo.pop_front() {
        if pc >= ops.len() {
            return Err((pc, "EDGE"));
        }
        if !seen.insert((pc, state)) {
            continue;
        }
        if seen.len() > 8192 {
            return Err((pc, "LIMIT"));
        }
        reached[pc] = true;
        match ops[pc].as_slice() {
            ["goto", a] | ["if", a] => {
                let target = number(a).map_err(|e| (pc, e))?;
                if target >= ops.len() {
                    return Err((pc, "EDGE"));
                }
                todo.push_back((target, state));
                if ops[pc][0] == "if" {
                    todo.push_back((pc + 1, state))
                }
            }
            inst => {
                step(&mut state, inst).map_err(|e| (pc, e))?;
                if matches!(inst, ["ok" | "err"]) {
                    exit = true
                } else {
                    todo.push_back((pc + 1, state))
                }
            }
        }
    }
    if let Some(pc) = reached.iter().position(|x| !*x) {
        return Err((pc, "DEAD"));
    }
    if !exit {
        return Err((0, "NOEXIT"));
    }
    Ok(())
}
fn main() {
    let mut input = io::stdin().lock();
    loop {
        let mut bytes = Vec::new();
        match (&mut input).take(8195).read_until(b'\n', &mut bytes) {
            Ok(0) => break,
            Err(_) => {
                println!("IO 0");
                break;
            }
            _ => (),
        }
        if bytes.len() >= 8195 {
            println!("LIMIT 0");
            break;
        }
        if bytes.last() == Some(&b'\n') {
            bytes.pop();
            if bytes.last() == Some(&b'\r') {
                bytes.pop();
            }
        }
        if bytes.iter().any(|b| b.is_ascii_control() && *b != b'\t') {
            println!("ENCODING 0");
            continue;
        }
        let res = std::str::from_utf8(&bytes)
            .map_err(|_| (0, "ENCODING"))
            .and_then(verify);
        match res {
            Ok(()) => println!("OK 0"),
            Err((pc, e)) => println!("{e} {pc}"),
        }
    }
}
