//! Phase 2. A place denotes an ordered vector of statically expanded leaves.
//! State equality includes allocation identity, loan version and region stack.
use std::collections::{BTreeMap as Map, HashSet, VecDeque};
type R<T> = Result<T, &'static str>;
type Place = (String, Vec<usize>);
#[derive(Default)]
struct Schema {
    layouts: Map<String, Vec<(String, String)>>,
    places: Map<String, Place>,
    types: Vec<String>,
    public: Vec<bool>,
    functions: Map<String, (String, String, String)>,
}
#[derive(Clone, Hash, Eq, PartialEq, Default)]
struct State {
    // (fresh generation, region token). Zero generation means vacant.
    slots: Vec<(usize, usize)>,
    serial: usize,
    regions: Vec<(String, usize)>,
    loans: Map<String, (usize, bool, Vec<(usize, usize)>, bool)>,
    rounds: Map<usize, usize>,
}
fn id(s: &str) -> R<()> {
    if s.is_empty()
        || s.len() > 32
        || s.starts_with(|c: char| c.is_ascii_digit())
        || !s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
    {
        Err("NAME")
    } else {
        Ok(())
    }
}
fn num(s: &str) -> R<usize> {
    s.parse().map_err(|_| "NUMBER")
}
fn trivial(t: &str) -> bool {
    matches!(t, "Int" | "Bool" | "UInt" | "Float" | "Unit")
}
impl Schema {
    fn valid(&self, t: &str) -> R<()> {
        if trivial(t)
            || matches!(t, "Resource" | "Local" | "ListInt" | "ListBool" | "String")
            || self.layouts.contains_key(t)
        {
            Ok(())
        } else {
            Err("TYPE")
        }
    }
    fn expand(&mut self, p: String, t: &str, public: bool, depth: usize) -> R<Vec<usize>> {
        if depth > 8 || self.types.len() >= 64 || self.places.len() >= 128 {
            return Err("LIMIT");
        }
        self.valid(t)?;
        let mut leaves = vec![];
        if let Some(fields) = self.layouts.get(t).cloned() {
            for (f, ty) in fields {
                leaves.extend(self.expand(format!("{p}.{f}"), &ty, public, depth + 1)?);
            }
        } else {
            leaves.push(self.types.len());
            self.types.push(t.into());
            self.public.push(public)
        }
        if self.places.insert(p, (t.into(), leaves.clone())).is_some() {
            return Err("DUPLICATE");
        }
        Ok(leaves)
    }
    fn parse(header: &str) -> R<Self> {
        let mut schema = Self::default();
        for declaration in header.split(';') {
            let words: Vec<_> = declaration.split_ascii_whitespace().collect();
            match words.as_slice() {
                ["type", name, fields @ ..] if !fields.is_empty() => {
                    id(name)?;
                    if schema.valid(name).is_ok() {
                        return Err("DUPLICATE");
                    }
                    let mut layout = vec![];
                    let mut used = HashSet::new();
                    for field in fields {
                        let (f, t) = field.split_once(':').ok_or("FIELD")?;
                        id(f)?;
                        schema.valid(t)?;
                        if !used.insert(f) {
                            return Err("DUPLICATE");
                        }
                        layout.push((f.into(), t.into()));
                    }
                    schema.layouts.insert(name.to_string(), layout);
                }
                ["let" | "arg", name, t] => {
                    id(name)?;
                    schema.expand(name.to_string(), t, words[0] == "arg", 0)?;
                }
                ["fn", name, mode @ ("own" | "borrow"), t, out] => {
                    id(name)?;
                    schema.valid(t)?;
                    if *out != "Unit" && (*mode != "own" || out != t) {
                        return Err("SIGNATURE");
                    }
                    if schema
                        .functions
                        .insert(
                            name.to_string(),
                            (mode.to_string(), t.to_string(), out.to_string()),
                        )
                        .is_some()
                    {
                        return Err("DUPLICATE");
                    }
                }
                _ => return Err("DECL"),
            }
        }
        Ok(schema)
    }
    fn place(&self, p: &str) -> R<&Place> {
        self.places.get(p).ok_or("PLACE")
    }
    fn project(&self, p: &str, s: &State) -> R<&Place> {
        if let Some((base, index)) = p.split_once('[') {
            let index = index.strip_suffix(']').ok_or("INDEX")?;
            let (t, idx) = self.place(index)?;
            if t != "Int" {
                return Err("INDEX");
            }
            s.access(idx, false)?;
            let place = self.place(base)?;
            if !matches!(place.0.as_str(), "ListInt" | "ListBool") {
                return Err("TYPE");
            }
            // A checked dynamic element aliases the entire container, including growth.
            Ok(place)
        } else {
            self.place(p)
        }
    }
}
fn handle(name: &str) -> R<(&str, usize)> {
    let (r, g) = name.split_once('@').ok_or("REGISTER")?;
    id(r)?;
    let g = num(g)?;
    if g == 0 {
        return Err("GENERATION");
    }
    Ok((r, g))
}
impl State {
    fn operand(&self, sc: &Schema, p: &str, ty: &str, edit: bool) -> R<()> {
        let (actual, ids) = sc.place(p)?;
        if actual != ty {
            return Err("TYPE");
        }
        if edit {
            self.writable(sc, ids)?
        }
        self.access(ids, edit)
    }
    fn produce(&mut self, sc: &Schema, p: &str, ty: &str) -> R<()> {
        let (actual, ids) = sc.place(p)?;
        if actual != ty {
            return Err("TYPE");
        }
        self.empty(sc, ids)?;
        self.slots[ids[0]] = (self.fresh()?, 0);
        Ok(())
    }
    fn fresh(&mut self) -> R<usize> {
        if self.serial >= 256 {
            return Err("LIMIT");
        }
        self.serial += 1;
        Ok(self.serial)
    }
    fn access(&self, ids: &[usize], exclusive: bool) -> R<()> {
        for &i in ids {
            if self.slots[i].0 == 0 {
                return Err("UNINIT");
            }
            if self
                .loans
                .values()
                .any(|(_, e, targets, _)| (*e || exclusive) && targets.iter().any(|x| x.0 == i))
            {
                return Err("ALIAS");
            }
        }
        Ok(())
    }
    fn writable(&self, sc: &Schema, ids: &[usize]) -> R<()> {
        if ids.iter().any(|&i| sc.public[i]) {
            return Err("PUBLIC");
        }
        Ok(())
    }
    fn empty(&self, sc: &Schema, ids: &[usize]) -> R<()> {
        self.writable(sc, ids)?;
        if ids.iter().any(|&i| self.slots[i].0 != 0) {
            return Err("OVERWRITE");
        }
        Ok(())
    }
    fn transfer(&mut self, from: &[usize], to: &[usize]) {
        for (&a, &b) in from.iter().zip(to) {
            self.slots[b] = std::mem::take(&mut self.slots[a]);
        }
    }
    fn step(&mut self, sc: &Schema, pc: usize, w: &[&str]) -> R<Vec<(usize, State)>> {
        match w {
            ["text", dest, bytes] => {
                decode_text(bytes)?;
                self.produce(sc, dest, "String")?;
            }
            ["clone_text", src, dest] => {
                self.operand(sc, src, "String", false)?;
                self.produce(sc, dest, "String")?;
            }
            ["concat", a, b, dest] => {
                self.operand(sc, a, "String", false)?;
                self.operand(sc, b, "String", false)?;
                self.produce(sc, dest, "String")?;
            }
            ["list", dest] => self.produce(sc, dest, "ListInt")?,
            ["append", p, v, dest] => {
                self.operand(sc, p, "ListInt", true)?;
                self.operand(sc, v, "Int", false)?;
                self.produce(sc, dest, "Unit")?;
            }
            ["at", p, i, dest] => {
                self.operand(sc, p, "ListInt", false)?;
                self.operand(sc, i, "Int", false)?;
                self.produce(sc, dest, "Int")?;
            }
            ["str_len" | "len_int", p, dest] => {
                self.operand(
                    sc,
                    p,
                    if w[0] == "str_len" {
                        "String"
                    } else {
                        "ListInt"
                    },
                    false,
                )?;
                self.produce(sc, dest, "Int")?;
            }
            ["const", p, value] => {
                let (ty, ids) = sc.place(p)?;
                match ty.as_str() {
                    "Int" if value.parse::<i64>().is_ok() => (),
                    "Unit" if *value == "unit" => (),
                    "Bool" if value.parse::<bool>().is_ok() => (),
                    _ => return Err("TYPE"),
                }
                self.empty(sc, ids)?;
                self.slots[ids[0]] = (self.fresh()?, 0)
            }
            ["output", p] => {
                let (ty, ids) = sc.place(p)?;
                if !matches!(ty.as_str(), "Int" | "Bool" | "String") {
                    return Err("TYPE");
                }
                self.access(ids, false)?;
            }
            ["open", name] => {
                id(name)?;
                if self.regions.len() >= 12 {
                    return Err("LIMIT");
                }
                if self.regions.iter().any(|x| x.0 == *name) {
                    return Err("REGION");
                }
                let token = self.fresh()?;
                self.regions.push((name.to_string(), token));
            }
            ["close", name] => {
                let (n, token) = self.regions.pop().ok_or("REGION")?;
                if n != *name {
                    return Err("REGION");
                }
                for i in 0..self.slots.len() {
                    if self.slots[i].1 == token {
                        self.access(&[i], true)?;
                        self.slots[i] = (0, 0);
                    }
                }
            }
            ["init" | "alloc", p] => {
                let (_, ids) = sc.place(p)?;
                self.empty(sc, ids)?;
                let owner = if w[0] == "alloc" {
                    self.regions.last().ok_or("REGION")?.1
                } else {
                    0
                };
                for &i in ids {
                    self.slots[i] = (self.fresh()?, owner)
                }
            }
            ["read" | "write" | "push", p] => {
                let (ty, ids) = sc.project(p, self)?;
                let edit = w[0] != "read";
                if edit {
                    self.writable(sc, ids)?
                }
                if w[0] == "push"
                    && (p.contains('[') || !matches!(ty.as_str(), "ListInt" | "ListBool"))
                {
                    return Err("TYPE");
                }
                self.access(ids, edit)?;
            }
            ["drop" | "return" | "send", p] => {
                let (_, ids) = sc.place(p)?;
                self.writable(sc, ids)?;
                self.access(ids, true)?;
                for &i in ids {
                    if w[0] != "drop" && self.slots[i].1 != 0 {
                        return Err("ESCAPE");
                    }
                    if w[0] == "send" && sc.types[i] == "Local" {
                        return Err("THREAD");
                    }
                    self.slots[i] = (0, 0);
                }
            }
            ["move" | "copy", a, b] => {
                let (ty, src) = sc.place(a)?;
                let (other, dst) = sc.place(b)?;
                if ty != other {
                    return Err("TYPE");
                }
                let copy = w[0] == "copy";
                if !copy {
                    self.writable(sc, src)?
                }
                self.access(src, !copy)?;
                self.empty(sc, dst)?;
                if copy {
                    if src.iter().any(|&i| !trivial(&sc.types[i])) {
                        return Err("NONCOPY");
                    }
                    for &i in dst {
                        self.slots[i] = (self.fresh()?, 0)
                    }
                } else {
                    self.transfer(src, dst)
                }
            }
            ["share" | "mut", h, p] => {
                let (name, g) = handle(h)?;
                let (_, ids) = sc.project(p, self)?;
                let exclusive = w[0] == "mut";
                if exclusive {
                    self.writable(sc, ids)?
                }
                self.access(ids, exclusive)?;
                if self.loans.len() >= 64 && !self.loans.contains_key(name) {
                    return Err("LIMIT");
                }
                let loan = self.loans.entry(name.into()).or_default();
                if !loan.2.is_empty() {
                    return Err("BUSY");
                }
                if g != loan.0 + 1 {
                    return Err("GENERATION");
                }
                *loan = (
                    g,
                    exclusive,
                    ids.iter().map(|&i| (i, self.slots[i].0)).collect(),
                    p.contains('['),
                );
            }
            ["use" | "end" | "edit", h] | ["origin", h, _] => {
                let (name, g) = handle(h)?;
                let (old, exclusive, targets, element) =
                    self.loans.get_mut(name).ok_or("EXPIRED")?;
                if *old != g
                    || targets.is_empty()
                    || targets.iter().any(|&(i, alloc)| self.slots[i].0 != alloc)
                {
                    return Err("EXPIRED");
                }
                if w[0] == "edit" && !*exclusive {
                    return Err("READONLY");
                }
                if w[0] == "origin" {
                    let (_, ids) = sc.place(w[2])?;
                    if *element
                        || !ids.iter().all(|&i| sc.public[i])
                        || !targets.iter().map(|x| x.0).eq(ids.iter().copied())
                    {
                        return Err("ORIGIN");
                    }
                }
                if w[0] == "end" {
                    targets.clear()
                }
            }
            ["invoke", name, p, dest, yes, no] => {
                let (mode, ty, out) = sc.functions.get(*name).ok_or("FUNCTION")?;
                let (actual, src) = sc.place(p)?;
                if ty != actual {
                    return Err("TYPE");
                }
                let consume = mode == "own";
                if consume {
                    self.writable(sc, src)?
                }
                self.access(src, consume)?;
                if consume && src.iter().any(|&i| self.slots[i].1 != 0) {
                    return Err("ESCAPE");
                }
                let mut error = self.clone();
                if consume {
                    for &i in src {
                        error.slots[i] = (0, 0)
                    }
                }
                if out == "Unit" {
                    if *dest != "_" {
                        return Err("SIGNATURE");
                    }
                    *self = error.clone()
                } else {
                    let (dt, dst) = sc.place(dest)?;
                    if dt != out {
                        return Err("TYPE");
                    }
                    self.empty(sc, dst)?;
                    self.transfer(src, dst);
                }
                return Ok(vec![(num(yes)?, self.clone()), (num(no)?, error)]);
            }
            ["goto", target] => return Ok(vec![(num(target)?, self.clone())]),
            ["if" | "raise", target] => {
                return Ok(vec![(pc + 1, self.clone()), (num(target)?, self.clone())])
            }
            ["repeat", n, target] => {
                let n = num(n)?;
                let target = num(target)?;
                if n == 0 || n > 16 || target >= pc {
                    return Err("LOOP");
                }
                let count = self.rounds.entry(pc).or_default();
                if *count < n {
                    *count += 1;
                    return Ok(vec![(target, self.clone())]);
                }
                self.rounds.remove(&pc);
            }
            ["ok" | "err"] => {
                if !self.regions.is_empty() {
                    return Err("REGION");
                }
                if self.loans.values().any(|x| !x.2.is_empty()) {
                    return Err("LOAN");
                }
                if self
                    .slots
                    .iter()
                    .enumerate()
                    .any(|(i, x)| x.0 != 0 && !sc.public[i] && !trivial(&sc.types[i]))
                {
                    return Err("LEAK");
                }
                return Ok(vec![]);
            }
            _ => return Err("UNSUPPORTED"),
        }
        Ok(vec![(pc + 1, self.clone())])
    }
}
pub fn decode_text(bytes: &str) -> R<String> {
    let digits = bytes.strip_prefix('x').ok_or("ENCODING")?;
    if digits.len() % 2 != 0 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("ENCODING");
    }
    let data = (0..digits.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&digits[i..i + 2], 16).map_err(|_| "ENCODING"))
        .collect::<R<Vec<_>>>()?;
    String::from_utf8(data).map_err(|_| "ENCODING")
}
pub fn verify(body: &str) -> Result<(), (usize, &'static str)> {
    if body.len() > 8189 {
        return Err((0, "LIMIT"));
    }
    let (header, code) = body.split_once('|').ok_or((0, "DECL"))?;
    let sc = Schema::parse(header).map_err(|e| (0, e))?;
    let ops: Vec<Vec<_>> = code
        .split(';')
        .map(|x| x.split_ascii_whitespace().collect())
        .collect();
    if ops.len() > 256 {
        return Err((0, "LIMIT"));
    }
    let mut s = State::default();
    for &public in &sc.public {
        let generation = if public {
            s.fresh().map_err(|e| (0, e))?
        } else {
            0
        };
        s.slots.push((generation, 0))
    }
    let mut work = VecDeque::from([(0, s)]);
    let mut seen = HashSet::new();
    let mut reached = vec![false; ops.len()];
    let mut exit = false;
    while let Some((pc, mut s)) = work.pop_front() {
        if pc >= ops.len() {
            return Err((pc, "EDGE"));
        }
        if !seen.insert((pc, s.clone())) {
            continue;
        }
        if seen.len() > 2048 {
            return Err((pc, "LIMIT"));
        }
        reached[pc] = true;
        let successors = s.step(&sc, pc, &ops[pc]).map_err(|e| (pc, e))?;
        exit |= successors.is_empty();
        work.extend(successors);
    }
    if let Some(pc) = reached.iter().position(|x| !*x) {
        return Err((pc, "DEAD"));
    }
    if !exit {
        return Err((0, "NOEXIT"));
    }
    Ok(())
}
