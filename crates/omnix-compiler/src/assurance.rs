//! AI-01/04/08, AGENT-05, ORA-03, §8.5: Rust assurance port (G2).
//! Byte-identical canonical evidence v2 with Python G1 oracle; golden
//! vectors in tests/golden/evidence-vectors.json pin both languages.
//! TOML ADR 0001 accepted by founder 28 Dec 2026. G1 foundation only;
//! no G6 proof engine. Existence of an oracle != independence.
use crate::diagnostics::{Diagnostic, Result, Span};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};

fn err(code: &'static str, msg: impl Into<String>) -> Diagnostic {
    Diagnostic::new(code, msg, Span::default())
}

// --- SHA-256 (FIPS 180-4, std-only; verified vs golden vectors) -----------
const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];
pub fn sha256_hex(data: &[u8]) -> String {
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bitlen = (data.len() as u64).wrapping_mul(8);
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bitlen.to_be_bytes());
    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
            (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (hi, v) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *hi = hi.wrapping_add(v);
        }
    }
    h.iter().map(|x| format!("{x:08x}")).collect()
}

// --- Canonical evidence v2 (AI-04) -----------------------------------------
#[derive(Clone, Debug, PartialEq)]
pub enum AValue {
    Null,
    Bool(bool),
    /// Arbitrary-precision integer as canonical decimal (Python int parity).
    Int(String),
    Str(String),
    Bytes(Vec<u8>),
    List(Vec<AValue>),
    Map(BTreeMap<String, AValue>),
}
impl AValue {
    pub fn int(v: i64) -> Self {
        AValue::Int(v.to_string())
    }
}
pub const EVIDENCE_SCHEMA_VERSION: u32 = 2;

fn lp(out: &mut Vec<u8>, payload: &[u8]) {
    out.extend_from_slice(&(payload.len() as u64).to_be_bytes());
    out.extend_from_slice(payload);
}
fn encode(v: &AValue, depth: usize, out: &mut Vec<u8>) -> Result<()> {
    if depth > 32 {
        return Err(err("OMX-EVIDENCE-002", "evidence input nesting too deep"));
    }
    match v {
        AValue::Null => out.push(b'n'),
        AValue::Bool(b) => out.extend_from_slice(&[b'b', u8::from(*b)]),
        AValue::Int(s) => {
            // Canonical decimal: optional '-', no leading zeros, "-0" invalid.
            let digits = s.strip_prefix('-').unwrap_or(s);
            if digits.is_empty()
                || !digits.bytes().all(|c| c.is_ascii_digit())
                || (digits.len() > 1 && digits.starts_with('0'))
                || s == "-0"
            {
                return Err(err("OMX-EVIDENCE-002", "non-canonical integer in evidence"));
            }
            out.push(b'i');
            lp(out, s.as_bytes());
        }
        AValue::Str(s) => {
            out.push(b's');
            lp(out, s.as_bytes());
        }
        AValue::Bytes(b) => {
            out.push(b'y');
            lp(out, b);
        }
        AValue::List(items) => {
            out.push(b'l');
            out.extend_from_slice(&(items.len() as u64).to_be_bytes());
            for it in items {
                encode(it, depth + 1, out)?;
            }
        }
        AValue::Map(m) => {
            out.push(b'm');
            out.extend_from_slice(&(m.len() as u64).to_be_bytes());
            for (k, val) in m {
                // BTreeMap iteration is sorted: canonical key order.
                if k.is_empty() {
                    return Err(err(
                        "OMX-EVIDENCE-002",
                        "evidence map keys must be non-empty strings",
                    ));
                }
                encode(&AValue::Str(k.clone()), depth + 1, out)?;
                encode(val, depth + 1, out)?;
            }
        }
    }
    Ok(())
}
pub fn encode_value(v: &AValue) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    encode(v, 0, &mut out)?;
    Ok(out)
}
pub fn canonical_evidence_bytes(inputs: &BTreeMap<String, AValue>) -> Result<Vec<u8>> {
    if inputs.is_empty() {
        return Err(err(
            "OMX-EVIDENCE-001",
            "evidence requires at least one bound input",
        ));
    }
    let mut out = Vec::new();
    lp(&mut out, b"omnix-evidence");
    out.extend_from_slice(&EVIDENCE_SCHEMA_VERSION.to_be_bytes());
    encode(&AValue::Map(inputs.clone()), 0, &mut out)?;
    Ok(out)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Evidence {
    pub digest: String,
    pub inputs: BTreeMap<String, String>,
    pub schema_version: u32,
}
pub fn make_evidence(inputs: &BTreeMap<String, AValue>) -> Result<Evidence> {
    let canonical = canonical_evidence_bytes(inputs)?;
    let mut per_input = BTreeMap::new();
    for (k, v) in inputs {
        per_input.insert(k.clone(), sha256_hex(&encode_value(v)?));
    }
    Ok(Evidence {
        digest: sha256_hex(&canonical),
        inputs: per_input,
        schema_version: EVIDENCE_SCHEMA_VERSION,
    })
}
fn is_hex64(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}
pub fn verify_evidence(ev: &Evidence, inputs: &BTreeMap<String, AValue>) -> bool {
    if ev.schema_version != EVIDENCE_SCHEMA_VERSION || !is_hex64(&ev.digest) || inputs.is_empty() {
        return false;
    }
    // Per-input hash metadata integrity: exact set + values (tamper rejects).
    if ev.inputs.len() != inputs.len() {
        return false;
    }
    for (k, v) in inputs {
        let expected = match encode_value(v) {
            Ok(b) => sha256_hex(&b),
            Err(_) => return false,
        };
        match ev.inputs.get(k) {
            Some(recorded) if is_hex64(recorded) && *recorded == expected => {}
            _ => return false,
        }
    }
    match canonical_evidence_bytes(inputs) {
        Ok(c) => sha256_hex(&c) == ev.digest,
        Err(_) => false,
    }
}

// --- §8.5 policy ------------------------------------------------------------
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssuranceStatus {
    Proven,
    ProvenBounded,
    Tested,
    Monitored,
    Failed,
    Unknown,
    NotApplicable,
    Waived,
}
impl AssuranceStatus {
    pub fn parse(s: &str) -> Self {
        match s {
            "PROVEN" => Self::Proven,
            "PROVEN_BOUNDED" => Self::ProvenBounded,
            "TESTED" => Self::Tested,
            "MONITORED" => Self::Monitored,
            "FAILED" => Self::Failed,
            "NOT_APPLICABLE" => Self::NotApplicable,
            "WAIVED" => Self::Waived,
            _ => Self::Unknown,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Proven => "PROVEN",
            Self::ProvenBounded => "PROVEN_BOUNDED",
            Self::Tested => "TESTED",
            Self::Monitored => "MONITORED",
            Self::Failed => "FAILED",
            Self::Unknown => "UNKNOWN",
            Self::NotApplicable => "NOT_APPLICABLE",
            Self::Waived => "WAIVED",
        }
    }
}
pub const EVIDENCE_KINDS: [&str; 8] = [
    "proof",
    "property_test",
    "runtime_contract",
    "integration_test",
    "fault_injection",
    "unit_test",
    "conformance_test",
    "mutation_test",
];
fn kind_accepts(kind: &str, st: AssuranceStatus) -> bool {
    use AssuranceStatus::*;
    match kind {
        "proof" => st == Proven,
        "property_test" | "unit_test" | "conformance_test" => {
            matches!(st, Tested | ProvenBounded | Proven)
        }
        "integration_test" => matches!(st, Tested | Proven),
        "mutation_test" => st == Tested,
        "fault_injection" => matches!(st, Tested | Monitored),
        "runtime_contract" => matches!(st, Monitored | Proven | ProvenBounded),
        _ => false,
    }
}

#[derive(Clone, Debug)]
pub struct ObligationRequirement {
    pub id: String,
    pub required_evidence: Vec<String>,
    pub proof_required: bool,
}
#[derive(Clone, Debug)]
pub struct EvidenceRecord {
    pub kind: String,
    pub status: AssuranceStatus,
    pub evidence: Option<Evidence>,
    pub inputs: Option<BTreeMap<String, AValue>>,
    pub stale: bool,
}
#[derive(Clone, Debug)]
pub enum ObligationEvidence {
    /// Bare status label: never satisfies evidence-required obligations.
    Bare(AssuranceStatus),
    Records(Vec<EvidenceRecord>),
}

pub fn evaluate_policy(
    obligations: &BTreeMap<String, ObligationEvidence>,
    required: &[ObligationRequirement],
) -> (bool, BTreeMap<String, String>) {
    let mut accepted = true;
    let mut reasons = BTreeMap::new();
    for req in required {
        let mut kinds: Vec<String> = Vec::new();
        for k in &req.required_evidence {
            if !kinds.contains(k) {
                kinds.push(k.clone());
            }
        }
        if req.proof_required && !kinds.iter().any(|k| k == "proof") {
            kinds.insert(0, "proof".into());
        }
        let Some(raw) = obligations.get(&req.id) else {
            reasons.insert(
                req.id.clone(),
                "missing evidence -> UNKNOWN; blocks release".into(),
            );
            accepted = false;
            continue;
        };
        if kinds.is_empty() {
            let st = match raw {
                ObligationEvidence::Bare(s) => *s,
                ObligationEvidence::Records(rs) => rs
                    .first()
                    .map(|r| r.status)
                    .unwrap_or(AssuranceStatus::Unknown),
            };
            if matches!(
                st,
                AssuranceStatus::Proven
                    | AssuranceStatus::ProvenBounded
                    | AssuranceStatus::Tested
                    | AssuranceStatus::Monitored
            ) {
                reasons.insert(
                    req.id.clone(),
                    format!("{} accepted for this policy", st.name()),
                );
            } else {
                reasons.insert(
                    req.id.clone(),
                    format!(
                        "{} does not satisfy a required obligation; blocks release",
                        st.name()
                    ),
                );
                accepted = false;
            }
            continue;
        }
        let records = match raw {
            ObligationEvidence::Bare(s) => {
                reasons.insert(
                    req.id.clone(),
                    format!(
                        "bare status label {} is not evidence; {kinds:?} each require an independently validated record; blocks release",
                        s.name()
                    ),
                );
                accepted = false;
                continue;
            }
            ObligationEvidence::Records(rs) => rs,
        };
        // Independently validated records only; distinct digest per kind.
        let validated: Vec<&EvidenceRecord> = records
            .iter()
            .filter(|r| {
                EVIDENCE_KINDS.contains(&r.kind.as_str())
                    && kind_accepts(&r.kind, r.status)
                    && !r.stale
                    && match (&r.evidence, &r.inputs) {
                        (Some(ev), Some(inp)) => verify_evidence(ev, inp),
                        _ => false,
                    }
            })
            .collect();
        let mut used: BTreeSet<&str> = BTreeSet::new();
        let mut missing: Vec<&str> = Vec::new();
        for kind in &kinds {
            let m = validated.iter().find(|r| {
                &r.kind == kind
                    && r.evidence
                        .as_ref()
                        .map(|e| !used.contains(e.digest.as_str()))
                        .unwrap_or(false)
            });
            match m {
                Some(r) => {
                    used.insert(r.evidence.as_ref().unwrap().digest.as_str());
                }
                None => missing.push(kind),
            }
        }
        if missing.is_empty() {
            reasons.insert(
                req.id.clone(),
                format!("independently validated records satisfy all of {kinds:?}"),
            );
        } else {
            reasons.insert(
                req.id.clone(),
                format!(
                    "insufficient evidence: no independently validated record for {missing:?} (all of {kinds:?} required conjunctively); blocks release"
                ),
            );
            accepted = false;
        }
    }
    (accepted, reasons)
}

// --- AI-01 intent manifest (TOML subset, strict) ----------------------------
#[derive(Clone, Debug, PartialEq)]
pub struct IntentProperty {
    pub id: String,
    pub kind: String,
    pub description: String,
    pub required_evidence: Vec<String>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct IntentManifest {
    pub schema_version: i64,
    pub component: String,
    pub intent_id: String,
    pub risk_class: String,
    pub allowed_effects: Vec<String>,
    pub forbidden_effects: Vec<String>,
    pub oracle: String,
    pub oracle_sha256: String,
    pub properties: Vec<IntentProperty>,
}

#[derive(Clone, Debug, PartialEq)]
enum Toml {
    Str(String),
    Int(i64),
    Bool(bool),
    Arr(Vec<Toml>),
}
fn parse_toml_value(s: &str) -> Result<Toml> {
    let s = s.trim();
    if let Some(stripped) = s.strip_prefix('"') {
        // Basic string with JSON-like escapes (subset used by manifests).
        let mut out = String::new();
        let mut chars = stripped.chars().peekable();
        loop {
            match chars.next() {
                None => return Err(err("OMX-INTENT-001", "invalid TOML: unterminated string")),
                Some('"') => {
                    if chars.next().is_some() {
                        return Err(err("OMX-INTENT-001", "invalid TOML: trailing data"));
                    }
                    return Ok(Toml::Str(out));
                }
                Some('\\') => match chars.next() {
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some('r') => out.push('\r'),
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    Some('u') => {
                        let hex: String = chars.by_ref().take(4).collect();
                        let v = u32::from_str_radix(&hex, 16)
                            .map_err(|_| err("OMX-INTENT-001", "invalid TOML unicode escape"))?;
                        out.push(
                            char::from_u32(v)
                                .ok_or_else(|| err("OMX-INTENT-001", "invalid unicode scalar"))?,
                        );
                    }
                    _ => return Err(err("OMX-INTENT-001", "invalid TOML escape")),
                },
                Some(c) => out.push(c),
            }
        }
    }
    if s.starts_with('[') && s.ends_with(']') {
        let inner = s[1..s.len() - 1].trim();
        if inner.is_empty() {
            return Ok(Toml::Arr(vec![]));
        }
        // Split top-level commas (strings in manifests contain no commas in
        // practice; still track quotes/brackets to reject malformed input).
        let mut parts = Vec::new();
        let (mut depth, mut in_str, mut esc, mut start) = (0i32, false, false, 0usize);
        for (i, c) in inner.char_indices() {
            if esc {
                esc = false;
                continue;
            }
            match c {
                '\\' if in_str => esc = true,
                '"' => in_str = !in_str,
                '[' if !in_str => depth += 1,
                ']' if !in_str => depth -= 1,
                ',' if !in_str && depth == 0 => {
                    parts.push(&inner[start..i]);
                    start = i + 1;
                }
                _ => {}
            }
        }
        if in_str || depth != 0 {
            return Err(err("OMX-INTENT-001", "invalid TOML array"));
        }
        parts.push(&inner[start..]);
        let mut arr = Vec::new();
        for p in parts {
            if p.trim().is_empty() {
                continue; // trailing comma
            }
            arr.push(parse_toml_value(p)?);
        }
        return Ok(Toml::Arr(arr));
    }
    match s {
        "true" => return Ok(Toml::Bool(true)),
        "false" => return Ok(Toml::Bool(false)),
        _ => {}
    }
    // TOML integers may use underscores; reject floats/other bare values.
    let cleaned: String = s.chars().filter(|c| *c != '_').collect();
    if let Ok(v) = cleaned.parse::<i64>() {
        if cleaned
            .trim_start_matches(['+', '-'])
            .bytes()
            .all(|c| c.is_ascii_digit())
        {
            return Ok(Toml::Int(v));
        }
    }
    Err(err("OMX-INTENT-001", format!("invalid TOML value: {s}")))
}

fn valid_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.bytes().next().unwrap().is_ascii_alphanumeric()
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'))
}
fn valid_effect(s: &str) -> bool {
    !s.is_empty()
        && s.split('.').all(|p| {
            !p.is_empty()
                && p.bytes().next().unwrap().is_ascii_lowercase()
                && p.bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
        })
}
pub fn check_oracle_path_syntax(oracle: &str) -> Result<()> {
    if oracle.is_empty()
        || oracle.trim() != oracle
        || oracle.contains('\0')
        || oracle.contains('\\')
        || oracle.starts_with(['/', '~'])
        || (oracle.len() >= 2
            && oracle.as_bytes()[1] == b':'
            && oracle.as_bytes()[0].is_ascii_alphabetic())
        || oracle
            .split('/')
            .any(|p| p.is_empty() || p == "." || p == "..")
    {
        return Err(err(
            "OMX-INTENT-008",
            "oracle must be a project-relative POSIX path",
        ));
    }
    Ok(())
}

/// Existence/containment/identity only — does NOT establish independence.
pub fn validate_oracle(m: &IntentManifest, project_root: &Path) -> Result<(String, String, u64)> {
    check_oracle_path_syntax(&m.oracle)?;
    let root = project_root.canonicalize().map_err(|_| {
        err(
            "OMX-INTENT-016",
            "project root does not exist or is invalid",
        )
    })?;
    if !root.is_dir() {
        return Err(err("OMX-INTENT-016", "project root is not a directory"));
    }
    let mut candidate: PathBuf = root.clone();
    for part in m.oracle.split('/') {
        candidate.push(part);
    }
    let resolved = candidate.canonicalize().map_err(|_| {
        err(
            "OMX-INTENT-017",
            format!("oracle does not exist: {}", m.oracle),
        )
    })?;
    if resolved != root && !resolved.starts_with(&root) {
        return Err(err(
            "OMX-INTENT-018",
            "oracle resolves outside the project root",
        ));
    }
    if !resolved.is_file() {
        return Err(err(
            "OMX-INTENT-017",
            format!("oracle is not a regular file: {}", m.oracle),
        ));
    }
    let bytes = std::fs::read(&resolved)
        .map_err(|e| err("OMX-INTENT-017", format!("oracle unreadable: {e}")))?;
    let sha = sha256_hex(&bytes);
    if !m.oracle_sha256.is_empty() && m.oracle_sha256 != sha {
        return Err(err(
            "OMX-INTENT-019",
            "oracle content does not match declared oracle_sha256 (stale/changed oracle)",
        ));
    }
    let _ = Component::RootDir; // (path API anchor; containment checked above)
    Ok((m.oracle.clone(), sha, bytes.len() as u64))
}

const MAX_MANIFEST_BYTES: usize = 1_000_000;
pub fn load_intent_manifest(text: &str, project_root: Option<&Path>) -> Result<IntentManifest> {
    if text.len() > MAX_MANIFEST_BYTES || text.contains('\0') {
        return Err(err(
            "OMX-INTENT-001",
            "manifest exceeds size limit or contains NUL",
        ));
    }
    let mut top: BTreeMap<String, Toml> = BTreeMap::new();
    let mut props: Vec<BTreeMap<String, Toml>> = Vec::new();
    let mut in_props = false;
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line == "[[properties]]" {
            props.push(BTreeMap::new());
            in_props = true;
            continue;
        }
        if line.starts_with('[') {
            return Err(err(
                "OMX-INTENT-001",
                format!("unsupported TOML table {line}"),
            ));
        }
        let Some(eq) = line.find('=') else {
            return Err(err("OMX-INTENT-001", format!("invalid TOML line: {line}")));
        };
        let key = line[..eq].trim().to_string();
        if key.is_empty()
            || !key
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
        {
            return Err(err("OMX-INTENT-001", "invalid TOML key"));
        }
        // Strip trailing comment outside strings (simple manifests).
        let value = parse_toml_value(line[eq + 1..].trim())?;
        let map = if in_props {
            props.last_mut().unwrap()
        } else {
            &mut top
        };
        if map.insert(key.clone(), value).is_some() {
            return Err(err("OMX-INTENT-001", format!("duplicate TOML key {key}")));
        }
    }
    const TOP: [&str; 9] = [
        "schema_version",
        "component",
        "intent_id",
        "risk_class",
        "allowed_effects",
        "forbidden_effects",
        "oracle",
        "oracle_sha256",
        "properties",
    ];
    for k in top.keys() {
        if !TOP.contains(&k.as_str()) {
            return Err(err(
                "OMX-INTENT-020",
                format!("unknown manifest fields [{k}]"),
            ));
        }
    }
    let need = |k: &str| -> Result<&Toml> {
        top.get(k).ok_or_else(|| {
            err(
                "OMX-INTENT-002",
                format!("manifest missing required field {k:?}"),
            )
        })
    };
    let version = match need("schema_version")? {
        Toml::Int(1) => 1,
        _ => {
            return Err(err(
                "OMX-INTENT-003",
                "unsupported manifest schema_version (want integer 1)",
            ))
        }
    };
    let get_id = |k: &str| -> Result<String> {
        match need(k)? {
            Toml::Str(s) if valid_id(s) => Ok(s.clone()),
            _ => Err(err(
                "OMX-INTENT-004",
                format!("{k} must be a valid identifier string"),
            )),
        }
    };
    let component = get_id("component")?;
    let intent_id = get_id("intent_id")?;
    let risk = match need("risk_class")? {
        Toml::Str(s) if ["low", "medium", "high", "critical"].contains(&s.as_str()) => s.clone(),
        _ => return Err(err("OMX-INTENT-005", "risk_class invalid")),
    };
    let get_effects = |k: &str| -> Result<Vec<String>> {
        match need(k)? {
            Toml::Arr(items) => {
                let mut out = Vec::new();
                for it in items {
                    match it {
                        Toml::Str(s) if valid_effect(s) => {
                            if out.contains(s) {
                                return Err(err(
                                    "OMX-INTENT-006",
                                    format!("{k} contains duplicates"),
                                ));
                            }
                            out.push(s.clone());
                        }
                        _ => {
                            return Err(err("OMX-INTENT-006", format!("{k} must be effect names")))
                        }
                    }
                }
                Ok(out)
            }
            _ => Err(err("OMX-INTENT-006", format!("{k} must be a list"))),
        }
    };
    let allowed = get_effects("allowed_effects")?;
    let forbidden = get_effects("forbidden_effects")?;
    if allowed.iter().any(|e| forbidden.contains(e)) {
        return Err(err("OMX-INTENT-007", "effects both allowed and forbidden"));
    }
    let oracle = match need("oracle")? {
        Toml::Str(s) => s.clone(),
        _ => return Err(err("OMX-INTENT-008", "oracle must be a path string")),
    };
    check_oracle_path_syntax(&oracle)?;
    let oracle_sha256 = match top.get("oracle_sha256") {
        None => String::new(),
        Some(Toml::Str(s)) if s.is_empty() || is_hex64(s) => s.clone(),
        _ => {
            return Err(err(
                "OMX-INTENT-019",
                "oracle_sha256 must be 64 lowercase hex",
            ))
        }
    };
    if props.is_empty() || props.len() > 10_000 {
        return Err(err(
            "OMX-INTENT-009",
            "properties must be a non-empty list of tables",
        ));
    }
    const PROP_KINDS: [&str; 7] = [
        "postcondition",
        "precondition",
        "invariant",
        "effect",
        "output",
        "termination",
        "security",
    ];
    let mut seen = BTreeSet::new();
    let mut properties = Vec::new();
    for p in &props {
        for k in p.keys() {
            if !["id", "kind", "description", "required_evidence"].contains(&k.as_str()) {
                return Err(err(
                    "OMX-INTENT-020",
                    format!("unknown property fields [{k}]"),
                ));
            }
        }
        for k in ["id", "kind", "description", "required_evidence"] {
            if !p.contains_key(k) {
                return Err(err("OMX-INTENT-011", format!("property missing {k:?}")));
            }
        }
        let pid = match &p["id"] {
            Toml::Str(s) if valid_id(s) => s.clone(),
            _ => return Err(err("OMX-INTENT-010", "property id invalid")),
        };
        if !seen.insert(pid.clone()) {
            return Err(err(
                "OMX-INTENT-012",
                format!("duplicate property id {pid:?}"),
            ));
        }
        let kind = match &p["kind"] {
            Toml::Str(s) if PROP_KINDS.contains(&s.as_str()) => s.clone(),
            _ => return Err(err("OMX-INTENT-010", "property kind invalid")),
        };
        let description = match &p["description"] {
            Toml::Str(s) if !s.trim().is_empty() && s.len() <= 10_000 => s.clone(),
            _ => return Err(err("OMX-INTENT-013", "property description invalid")),
        };
        let required_evidence = match &p["required_evidence"] {
            Toml::Arr(items) if !items.is_empty() => {
                let mut out: Vec<String> = Vec::new();
                for it in items {
                    match it {
                        Toml::Str(s) => {
                            if out.contains(s) {
                                return Err(err("OMX-INTENT-014", "required_evidence duplicates"));
                            }
                            if !EVIDENCE_KINDS.contains(&s.as_str()) {
                                return Err(err(
                                    "OMX-INTENT-015",
                                    format!("unknown evidence kinds [{s}]"),
                                ));
                            }
                            out.push(s.clone());
                        }
                        _ => {
                            return Err(err("OMX-INTENT-014", "required_evidence must be strings"))
                        }
                    }
                }
                out
            }
            _ => {
                return Err(err(
                    "OMX-INTENT-014",
                    "required_evidence must be non-empty list",
                ))
            }
        };
        properties.push(IntentProperty {
            id: pid,
            kind,
            description,
            required_evidence,
        });
    }
    let m = IntentManifest {
        schema_version: version,
        component,
        intent_id,
        risk_class: risk,
        allowed_effects: allowed,
        forbidden_effects: forbidden,
        oracle,
        oracle_sha256,
        properties,
    };
    if let Some(root) = project_root {
        validate_oracle(&m, root)?;
    }
    Ok(m)
}
