#![forbid(unsafe_code)]
//! Execute a deliberately small operational subset only after full verification.
mod typed;
use runtime::{
    collections::TypedVec,
    ffi_contract::{select_strategy, RuntimeObligation, StorageClass, CONTRACT_VERSION},
    region::Region,
    string::Sso24,
};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    io::{self, Read},
    rc::Rc,
};
type R<T> = Result<T, &'static str>;
const MAX: usize = 4096;
#[derive(Default)]
struct Trace {
    next: u32,
    drops: Vec<u32>,
    moves: usize,
    edits: usize,
    regions: usize,
    outputs: Vec<String>,
}
type Log = Rc<RefCell<Trace>>;
struct Ticket(u32, Log);
#[derive(Default)]
struct Scopes(Vec<(u32, Region)>);
impl Drop for Scopes {
    fn drop(&mut self) {
        // A trap can bypass explicit close. Unwind inner regions first.
        while let Some(scope) = self.0.pop() {
            drop(scope)
        }
    }
}
impl Drop for Ticket {
    fn drop(&mut self) {
        self.1.borrow_mut().drops.push(self.0)
    }
}
enum Payload {
    Resource(u32),
    Text(Sso24),
    List(TypedVec<i64>),
}
struct Owned {
    ticket: Ticket,
    data: Payload,
}
enum Value {
    Number(i64),
    Flag(bool),
    Unit,
    Heap(Owned),
    InRegion(u32, u32),
}
impl Value {
    fn identity(&self) -> R<u32> {
        match self {
            Self::Heap(x) => Ok(x.ticket.0),
            Self::InRegion(_, id) => Ok(*id),
            _ => Err("UNSUPPORTED_LOAN"),
        }
    }
    fn text(&self) -> R<&Sso24> {
        match self {
            Self::Heap(Owned {
                data: Payload::Text(x),
                ..
            }) => Ok(x),
            _ => Err("TEXT"),
        }
    }
    fn number(&self) -> R<i64> {
        match self {
            Self::Number(n) => Ok(*n),
            _ => Err("INT"),
        }
    }
    fn list(&self) -> R<&TypedVec<i64>> {
        match self {
            Self::Heap(Owned {
                data: Payload::List(x),
                ..
            }) => Ok(x),
            _ => Err("LIST"),
        }
    }
}
fn ticket(log: &Log, region: Option<u32>) -> R<Ticket> {
    let mut trace = log.borrow_mut();
    let storage = match region {
        Some(region_id) => StorageClass::Region {
            region_id,
            needs_drop_log: true,
        },
        None => StorageClass::OwnedHeap,
    };
    let obligation = RuntimeObligation {
        version: CONTRACT_VERSION,
        place_id: trace.next + 1,
        storage,
        size_bytes: if region.is_some() {
            size_of::<Ticket>()
        } else {
            size_of::<Owned>()
        } as u64,
        align_bytes: if region.is_some() {
            align_of::<Ticket>()
        } else {
            align_of::<Owned>()
        } as u32,
        proved_non_escaping: true,
        requires_drop_order: true,
    };
    // Only these two pre-authorized storage classes may carry our destructor.
    if obligation.version != 1 || select_strategy(&obligation) != storage {
        return Err("STRATEGY");
    }
    trace.next += 1;
    Ok(Ticket(trace.next, log.clone()))
}
fn heap(data: Payload, log: &Log) -> R<Value> {
    Ok(Value::Heap(Owned {
        data,
        ticket: ticket(log, None)?,
    }))
}
fn string(s: &str, log: &Log) -> R<Value> {
    heap(
        Payload::Text(Sso24::try_new(s, MAX).map_err(|_| "STRING_LIMIT")?),
        log,
    )
}
fn run(body: &str, log: &Log, exception: bool, budget: usize) -> R<&'static str> {
    let (decl, code) = body.split_once('|').ok_or("HEADER")?;
    let mut types = BTreeMap::new();
    for item in decl.split(';') {
        let cols: Vec<_> = item.split_ascii_whitespace().collect();
        match cols.as_slice() {
            ["let", name, ty] => {
                types.insert(*name, *ty);
            }
            _ => return Err("RUNTIME_SCHEMA"),
        }
    }
    let ops: Vec<Vec<_>> = code
        .split(';')
        .map(|i| i.split_ascii_whitespace().collect())
        .collect();
    // All paths, including unselected error edges, must be closed to ownership
    // transfer outside this run before we can assert non-escape to the selector.
    for op in &ops {
        if !matches!(
            op.first().copied(),
            Some(
                "const"
                    | "text"
                    | "clone_text"
                    | "concat"
                    | "copy"
                    | "list"
                    | "append"
                    | "at"
                    | "str_len"
                    | "len_int"
                    | "init"
                    | "alloc"
                    | "move"
                    | "open"
                    | "close"
                    | "share"
                    | "mut"
                    | "edit"
                    | "use"
                    | "end"
                    | "drop"
                    | "output"
                    | "goto"
                    | "raise"
                    | "ok"
                    | "err"
            )
        ) {
            return Err("RUNTIME_SUBSET");
        }
    }
    let mut slots: BTreeMap<&str, Value> = BTreeMap::new();
    let mut scopes = Scopes::default();
    let regions = &mut scopes.0;
    let mut loans = BTreeMap::new();
    let mut pc = 0;
    for _ in 0..512 {
        let w = ops.get(pc).ok_or("EDGE")?;
        pc += 1;
        let get = |p: &str| slots.get(p).ok_or("SLOT");
        let produced = match w.as_slice() {
            ["const", p, n] => Some((
                *p,
                match *n {
                    "unit" => Value::Unit,
                    "true" => Value::Flag(true),
                    "false" => Value::Flag(false),
                    _ => Value::Number(n.parse().map_err(|_| "NUMBER")?),
                },
            )),
            ["text", p, data] => Some((*p, string(&typed::decode_text(data)?, log)?)),
            ["clone_text", src, d] => Some((*d, string(get(src)?.text()?.as_str(), log)?)),
            ["concat", a, b, d] => {
                let x = get(a)?
                    .text()?
                    .concat(get(b)?.text()?, MAX)
                    .map_err(|_| "STRING_LIMIT")?;
                Some((*d, heap(Payload::Text(x), log)?))
            }
            ["copy", a, b] => Some((
                *b,
                match get(a)? {
                    Value::Number(n) => Value::Number(*n),
                    Value::Flag(v) => Value::Flag(*v),
                    Value::Unit => Value::Unit,
                    _ => return Err("COPY"),
                },
            )),
            ["list", d] => Some((*d, heap(Payload::List(TypedVec::new(128)), log)?)),
            ["append", p, v, d] => {
                let n = get(v)?.number()?;
                match slots.get_mut(p) {
                    Some(Value::Heap(Owned {
                        data: Payload::List(list),
                        ..
                    })) => list.push(n).map_err(|_| "LIST_LIMIT")?,
                    _ => return Err("LIST"),
                }
                Some((*d, Value::Unit))
            }
            ["at", p, i, d] => {
                let index = usize::try_from(get(i)?.number()?).map_err(|_| "BOUNDS")?;
                Some((
                    *d,
                    Value::Number(*get(p)?.list()?.get(index).map_err(|_| "BOUNDS")?),
                ))
            }
            ["len_int", p, d] => Some((*d, Value::Number(get(p)?.list()?.len() as i64))),
            ["str_len", p, d] => Some((
                *d,
                Value::Number(get(p)?.text()?.as_str().chars().count() as i64),
            )),
            ["init", p] if types.get(p) == Some(&"Resource") => {
                Some((*p, heap(Payload::Resource(0), log)?))
            }
            ["move", src, d] => {
                log.borrow_mut().moves += 1;
                Some((*d, slots.remove(src).ok_or("MOVE")?))
            }
            ["open", _] => {
                let mut t = log.borrow_mut();
                t.regions += 1;
                regions.push((t.regions as u32, Region::with_chunk_size(128, budget)));
                None
            }
            ["alloc", p] if types.get(p) == Some(&"Resource") => {
                let (region_id, arena) = regions.last_mut().ok_or("REGION")?;
                let value = ticket(log, Some(*region_id))?;
                let id = value.0;
                arena.alloc_with_drop(value).map_err(|_| "ALLOC")?;
                Some((*p, Value::InRegion(*region_id, id)))
            }
            ["close", _] => {
                let (region_id, mut arena) = regions.pop().ok_or("REGION")?;
                let mut obligations = Vec::new();
                slots.retain(|_, v| {
                    if let Value::InRegion(r, id) = v {
                        if *r == region_id {
                            obligations.push(*id);
                            return false;
                        }
                    }
                    true
                });
                obligations.sort_unstable_by(|a, b| b.cmp(a));
                if arena.drop_entries_len() != obligations.len() {
                    return Err("DROP_LOG");
                }
                let pos = log.borrow().drops.len();
                arena.reset();
                if arena.allocated_bytes() != 0
                    || arena.drop_entries_len() != 0
                    || log.borrow().drops[pos..] != obligations
                {
                    return Err("RESET");
                }
                None
            }
            ["share" | "mut", r, p] => {
                let id = get(p)?.identity()?;
                if loans
                    .values()
                    .any(|&(_, other, exclusive)| other == id && (exclusive || w[0] == "mut"))
                {
                    return Err("LOAN");
                }
                loans.insert(*r, (*p, id, w[0] == "mut"));
                None
            }
            ["use" | "edit", r] => {
                let &(p, id, exclusive) = loans.get(r).ok_or("LOAN")?;
                if get(p)?.identity()? != id {
                    return Err("STALE");
                }
                if w[0] == "edit" {
                    if !exclusive {
                        return Err("LOAN");
                    }
                    match slots.get_mut(p) {
                        Some(Value::Heap(Owned {
                            data: Payload::Resource(n),
                            ..
                        })) => *n += 1,
                        _ => return Err("EDIT"),
                    }
                    log.borrow_mut().edits += 1;
                }
                None
            }
            ["end", r] => {
                loans.remove(r).ok_or("LOAN")?;
                None
            }
            ["drop", p] => {
                let v = slots.remove(p).ok_or("DROP")?;
                if matches!(v, Value::InRegion(..)) {
                    return Err("EARLY_REGION_DROP");
                }
                drop(v);
                None
            }
            ["output", p] => {
                let s = match get(p)? {
                    Value::Number(n) => n.to_string(),
                    Value::Flag(b) => b.to_string(),
                    x => x.text()?.as_str().to_owned(),
                };
                log.borrow_mut().outputs.push(s);
                None
            }
            ["goto", target] | ["raise", target] => {
                if w[0] == "goto" || exception {
                    pc = target.parse().map_err(|_| "EDGE")?
                }
                None
            }
            ["ok" | "err"] => {
                if !loans.is_empty()
                    || !regions.is_empty()
                    || slots.values().any(|v| v.identity().is_ok())
                {
                    return Err("OUTSTANDING");
                }
                return Ok(if w[0] == "ok" { "OK" } else { "ERR" });
            }
            _ => return Err("RUNTIME_SUBSET"),
        };
        if let Some((name, value)) = produced {
            if slots.insert(name, value).is_some() {
                return Err("OVERWRITE");
            }
        }
    }
    Err("FUEL")
}
fn main() {
    let mut input = String::new();
    if io::stdin().take(8195).read_to_string(&mut input).is_err() || input.len() >= 8195 {
        println!("REJECT INPUT");
        return;
    }
    let Some(body) = input.trim_end_matches(['\r', '\n']).strip_prefix("v2 ") else {
        println!("REJECT HEADER");
        return;
    };
    if body.bytes().any(|b| b.is_ascii_control() && b != b'\t') {
        println!("REJECT FRAME");
        return;
    }
    if let Err((pc, e)) = typed::verify(body) {
        println!("REJECT {e} {pc}");
        return;
    }
    let log = Log::default();
    let outcome = run(
        body,
        &log,
        std::env::args().any(|x| x == "--raise"),
        if std::env::args().any(|x| x == "--deny") {
            0
        } else {
            4096
        },
    );
    let t = log.borrow();
    let unique: BTreeSet<_> = t.drops.iter().copied().collect();
    assert_eq!(t.drops.len(), t.next as usize);
    assert!(unique.iter().copied().eq(1..=t.next));
    for line in &t.outputs {
        println!("OUT {line}")
    }
    println!(
        "{} allocations={} moves={} edits={} regions={} drops={:?}",
        outcome.unwrap_or_else(|e| e),
        t.next,
        t.moves,
        t.edits,
        t.regions,
        t.drops
    );
}
