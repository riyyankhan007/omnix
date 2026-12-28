"""G1 hardening: limits, diagnostics, intent manifest, evidence, policy.

Requirement IDs: SEC-02, COMP-12, AGENT-01/03/05, AI-01/04/08, ORA-01,
QA-06, section 8.5 assurance policy. PARTIAL: see docs/G1.md; G1 is NO-GO
until founder sign-off (ADR 0001 / TOML) and verified remote CI.
"""
import hashlib
import json
import re
import struct
import tomllib
from dataclasses import dataclass, field
from enum import Enum
from pathlib import Path, PurePosixPath


class OmnixG1Error(Exception):
    def __init__(self, diagnostic):
        self.diagnostic = diagnostic
        super().__init__(f"{diagnostic.code}: {diagnostic.message}")


@dataclass(frozen=True)
class Diagnostic:
    code: str
    message: str
    severity: str = "error"
    line: int = 1
    column: int = 1
    byte_offset: int = 0

    def to_dict(self):
        return {
            "schema_version": 1,
            "code": self.code,
            "severity": self.severity,
            "message": self.message,
            "span": {"line": self.line, "column": self.column,
                     "byte_offset": self.byte_offset},
        }

    def to_json(self):
        return json.dumps(self.to_dict(), sort_keys=True)


def _fail(code, message, line=1, column=1, byte_offset=0):
    raise OmnixG1Error(Diagnostic(code, message, "error", line, column, byte_offset))


_LIMIT_FIELDS = ("max_source_bytes", "max_tokens", "max_nesting_depth",
                 "max_string_bytes", "max_functions", "max_ast_depth",
                 "max_expr_depth")


@dataclass(frozen=True)
class Limits:
    max_source_bytes: int = 1_000_000
    max_tokens: int = 200_000
    max_nesting_depth: int = 200
    max_string_bytes: int = 100_000
    max_functions: int = 10_000
    max_ast_depth: int = 100
    max_expr_depth: int = 100

    def __post_init__(self):
        for name in _LIMIT_FIELDS:
            val = getattr(self, name)
            if isinstance(val, bool) or not isinstance(val, int) or val <= 0:
                _fail("OMX-LIMIT-000",
                      f"limit {name} must be a positive integer, got {val!r}")


_TOKEN_RE = re.compile(
    r'"(?:[^"\\\n\r]|\\.)*"|//[^\n]*|[A-Za-z_][A-Za-z_0-9]*|[0-9]+|->|==|!=|<=|>=|&&|\|\||[{}():;,=+*/%<>!\-]|\s+|.',
    re.DOTALL,
)


def check_source_limits(source, limits=Limits()):
    """SEC-02/COMP-12: bounded source processing, controlled diagnostics.

    Single linear scan. Rejects invalid UTF-8, NUL, lone surrogates, and
    source/token/string/function/nesting/unary-chain limit breaches.
    """
    if not isinstance(limits, Limits):
        _fail("OMX-LIMIT-000", "limits must be a Limits instance")
    if isinstance(source, (bytes, bytearray)):
        if len(source) > limits.max_source_bytes:
            _fail("OMX-LIMIT-001",
                  f"source {len(source)} bytes exceeds limit {limits.max_source_bytes}")
        try:
            source = bytes(source).decode("utf-8")
        except UnicodeDecodeError as e:
            _fail("OMX-SRC-001", f"invalid UTF-8 at byte {e.start}",
                  byte_offset=e.start)
    if not isinstance(source, str):
        _fail("OMX-SRC-002", "source must be str or UTF-8 bytes")
    raw_len = 0
    for i, ch in enumerate(source):
        o = ord(ch)
        if 0xD800 <= o <= 0xDFFF:
            _fail("OMX-SRC-004", "invalid Unicode scalar (surrogate) in source",
                  byte_offset=i)
        raw_len += 1 if o < 0x80 else 2 if o < 0x800 else 3 if o < 0x10000 else 4
        if raw_len > limits.max_source_bytes:
            _fail("OMX-LIMIT-001",
                  f"source exceeds limit {limits.max_source_bytes} bytes")
    if "\x00" in source:
        _fail("OMX-SRC-003", "NUL character in source",
              byte_offset=source.index("\x00"))
    tokens = depth = max_depth = functions = unary_run = 0
    line = col = 1
    prev_operand = False
    for m in _TOKEN_RE.finditer(source):
        text = m.group()
        if text.strip() and not text.startswith("//"):
            tokens += 1
            if tokens > limits.max_tokens:
                _fail("OMX-LIMIT-002", f"token count exceeds {limits.max_tokens}",
                      line, col, m.start())
            if text.startswith('"') and len(text.encode("utf-8")) > limits.max_string_bytes:
                _fail("OMX-LIMIT-003", "string literal exceeds limit", line, col, m.start())
            if text == "fn":
                functions += 1
                if functions > limits.max_functions:
                    _fail("OMX-LIMIT-004", "function count exceeds limit", line, col, m.start())
            if text in ("{", "("):
                depth += 1
                max_depth = max(max_depth, depth)
                if depth > limits.max_nesting_depth:
                    _fail("OMX-LIMIT-005",
                          f"nesting depth exceeds {limits.max_nesting_depth}",
                          line, col, m.start())
            elif text in ("}", ")"):
                depth = max(0, depth - 1)
            # Unary chain: !/- in prefix position (previous token not operand).
            if text in ("!", "-") and not prev_operand:
                unary_run += 1
                if unary_run > limits.max_expr_depth:
                    _fail("OMX-LIMIT-006",
                          f"unary/expression depth exceeds {limits.max_expr_depth}",
                          line, col, m.start())
            else:
                unary_run = 0
            prev_operand = bool(re.fullmatch(r'[A-Za-z_][A-Za-z_0-9]*|[0-9]+|".*"|[})]', text, re.DOTALL))
        if "\n" in text:
            line += text.count("\n")
            col = len(text.rsplit("\n", 1)[1]) + 1
        else:
            col += len(text)
    return {"source_bytes": raw_len, "tokens": tokens,
            "max_nesting_depth": max_depth, "functions": functions}


def effect_summary(source):
    """EFF-01 partial lexical summary; over-approximate, never claims purity
    when print appears. Pending typed HIR (G2)."""
    if not isinstance(source, str):
        _fail("OMX-SRC-002", "source must be str")
    effects = {"output"} if re.search(r"\bprint\s*\(", source) else set()
    return {"effects": sorted(effects), "pure": not effects,
            "basis": "lexical-0.1-partial"}


# --- AI-01 intent manifest -------------------------------------------------
# TOML is conditionally recommended only; founder sign-off still required
# (ADR 0001 remains proposed, not accepted).

_RISK = {"low", "medium", "high", "critical"}
_EVIDENCE_KINDS = {"proof", "property_test", "runtime_contract",
                   "integration_test", "fault_injection", "unit_test",
                   "conformance_test", "mutation_test"}
_PROPERTY_KINDS = {"postcondition", "precondition", "invariant", "effect",
                   "output", "termination", "security"}
_TOP_FIELDS = {"schema_version", "component", "intent_id", "risk_class",
               "allowed_effects", "forbidden_effects", "oracle",
               "oracle_sha256", "properties"}
_PROPERTY_FIELDS = {"id", "kind", "description", "required_evidence"}
_ID_RE = re.compile(r"^[A-Za-z0-9][A-Za-z0-9._-]{0,127}$")
_EFFECT_RE = re.compile(r"^[a-z][a-z0-9_]*(\.[a-z][a-z0-9_]*)*$")
_MAX_MANIFEST_BYTES = 1_000_000


@dataclass(frozen=True)
class IntentManifest:
    schema_version: int
    component: str
    intent_id: str
    risk_class: str
    allowed_effects: tuple
    forbidden_effects: tuple
    oracle: str
    properties: tuple
    oracle_sha256: str = ""


def _check_oracle_path_syntax(oracle):
    """Project-relative POSIX path only: no absolute, drive, .., NUL, empty
    or dot segments. Existence/containment checked separately."""
    if (not oracle or oracle != oracle.strip() or "\x00" in oracle
            or "\\" in oracle or oracle.startswith(("/", "~"))
            or re.match(r"^[A-Za-z]:", oracle)):
        _fail("OMX-INTENT-008",
              "oracle must be a project-relative POSIX path")
    parts = oracle.split("/")
    if not parts or any(p in ("", ".", "..") for p in parts):
        _fail("OMX-INTENT-008",
              "oracle path must not contain empty, '.' or '..' segments")
    return oracle


def validate_oracle(manifest, project_root):
    """AI-01/ORA-03: oracle must exist as a regular file contained in the
    project root (symlink escapes rejected) and match oracle_sha256 when
    declared. Returns identity {path, sha256, size}.

    NOTE: existence, containment and identity do NOT establish oracle
    independence. Independence (separately specified/derived oracle, not
    sharing faulty logic or authorship with the implementation) requires
    human/owner review; this check cannot prove it.
    """
    oracle = _check_oracle_path_syntax(manifest.oracle)
    try:
        root = Path(project_root).resolve(strict=True)
    except (OSError, RuntimeError, TypeError, ValueError):
        _fail("OMX-INTENT-016", "project root does not exist or is invalid")
    if not root.is_dir():
        _fail("OMX-INTENT-016", "project root is not a directory")
    candidate = root.joinpath(*PurePosixPath(oracle).parts)
    try:
        resolved = candidate.resolve(strict=True)
    except (OSError, RuntimeError):
        _fail("OMX-INTENT-017", f"oracle does not exist: {oracle}")
    if resolved != root and root not in resolved.parents:
        _fail("OMX-INTENT-018", "oracle resolves outside the project root")
    if not resolved.is_file():
        _fail("OMX-INTENT-017", f"oracle is not a regular file: {oracle}")
    digest = hashlib.sha256()
    size = 0
    try:
        with resolved.open("rb") as fh:
            while True:
                chunk = fh.read(65536)
                if not chunk:
                    break
                size += len(chunk)
                digest.update(chunk)
    except OSError as e:
        _fail("OMX-INTENT-017", f"oracle unreadable: {e}")
    sha = digest.hexdigest()
    if manifest.oracle_sha256 and manifest.oracle_sha256 != sha:
        _fail("OMX-INTENT-019",
              "oracle content does not match declared oracle_sha256 (stale/changed oracle)")
    return {"path": oracle, "sha256": sha, "size": size,
            "independence": "NOT_VERIFIED_BY_EXISTENCE_CHECK"}


def load_intent_manifest(text, project_root=None):
    """Parse+strictly validate an intent manifest (TOML, conditional).

    Every malformed input raises OmnixG1Error with a stable OMX-INTENT-*
    diagnostic; never an unhandled Python exception. When project_root is
    given, oracle existence/containment/identity are also enforced.
    """
    try:
        return _load_intent_manifest(text, project_root)
    except OmnixG1Error:
        raise
    except Exception as e:  # defensive: no unhandled exceptions escape
        _fail("OMX-INTENT-000", f"malformed manifest: {type(e).__name__}: {e}")


def _load_intent_manifest(text, project_root):
    if isinstance(text, (bytes, bytearray)):
        if len(text) > _MAX_MANIFEST_BYTES:
            _fail("OMX-INTENT-001", "manifest exceeds size limit")
        try:
            text = bytes(text).decode("utf-8")
        except UnicodeDecodeError as e:
            _fail("OMX-INTENT-001", f"manifest is not valid UTF-8 at byte {e.start}")
    if not isinstance(text, str):
        _fail("OMX-INTENT-001", "manifest must be TOML text (str or UTF-8 bytes)")
    if len(text.encode("utf-8", "surrogatepass")) > _MAX_MANIFEST_BYTES:
        _fail("OMX-INTENT-001", "manifest exceeds size limit")
    if "\x00" in text:
        _fail("OMX-INTENT-001", "manifest contains NUL")
    try:
        data = tomllib.loads(text)
    except Exception as e:
        _fail("OMX-INTENT-001", f"invalid TOML: {e}")
    if not isinstance(data, dict):
        _fail("OMX-INTENT-001", "manifest must be a TOML table")
    unknown = set(data) - _TOP_FIELDS
    if unknown:
        _fail("OMX-INTENT-020", f"unknown manifest fields {sorted(unknown)}")

    def need(key):
        if key not in data:
            _fail("OMX-INTENT-002", f"manifest missing required field {key!r}")
        return data[key]

    version = need("schema_version")
    if isinstance(version, bool) or not isinstance(version, int) or version != 1:
        _fail("OMX-INTENT-003", "unsupported manifest schema_version (want integer 1)")
    component, intent_id = need("component"), need("intent_id")
    for name, val in (("component", component), ("intent_id", intent_id)):
        if not isinstance(val, str) or not _ID_RE.match(val):
            _fail("OMX-INTENT-004",
                  f"{name} must be a string matching {_ID_RE.pattern}")
    risk = need("risk_class")
    if not isinstance(risk, str) or risk not in _RISK:
        _fail("OMX-INTENT-005", f"risk_class must be one of {sorted(_RISK)}")
    allowed, forbidden = need("allowed_effects"), need("forbidden_effects")
    for name, val in (("allowed_effects", allowed), ("forbidden_effects", forbidden)):
        if (not isinstance(val, list)
                or not all(isinstance(x, str) and _EFFECT_RE.match(x) for x in val)):
            _fail("OMX-INTENT-006",
                  f"{name} must be a list of effect names like 'db.transaction'")
        if len(set(val)) != len(val):
            _fail("OMX-INTENT-006", f"{name} contains duplicates")
    overlap = set(allowed) & set(forbidden)
    if overlap:
        _fail("OMX-INTENT-007",
              f"effects both allowed and forbidden: {sorted(overlap)}")
    oracle = need("oracle")
    if not isinstance(oracle, str):
        _fail("OMX-INTENT-008", "oracle must be a project-relative path string")
    _check_oracle_path_syntax(oracle)
    oracle_sha = data.get("oracle_sha256", "")
    if not isinstance(oracle_sha, str) or (
            oracle_sha and not re.fullmatch(r"[0-9a-f]{64}", oracle_sha)):
        _fail("OMX-INTENT-019", "oracle_sha256 must be 64 lowercase hex chars")
    props = need("properties")
    if not isinstance(props, list) or not props:
        _fail("OMX-INTENT-009", "properties must be a non-empty list of tables")
    if len(props) > 10_000:
        _fail("OMX-INTENT-009", "too many properties")
    seen, clean = set(), []
    for p in props:
        if not isinstance(p, dict):
            _fail("OMX-INTENT-010", "each property must be a table")
        unknown_p = set(p) - _PROPERTY_FIELDS
        if unknown_p:
            _fail("OMX-INTENT-020", f"unknown property fields {sorted(unknown_p)}")
        for key in ("id", "kind", "description", "required_evidence"):
            if key not in p:
                _fail("OMX-INTENT-011", f"property missing {key!r}")
        pid, kind, desc, ev = p["id"], p["kind"], p["description"], p["required_evidence"]
        if not isinstance(pid, str) or not _ID_RE.match(pid):
            _fail("OMX-INTENT-010", "property id must be a valid identifier string")
        if pid in seen:
            _fail("OMX-INTENT-012", f"duplicate property id {pid!r}")
        seen.add(pid)
        if not isinstance(kind, str) or kind not in _PROPERTY_KINDS:
            _fail("OMX-INTENT-010",
                  f"property {pid} kind must be one of {sorted(_PROPERTY_KINDS)}")
        if not isinstance(desc, str) or not desc.strip() or len(desc) > 10_000:
            _fail("OMX-INTENT-013", f"property {pid} description must be non-empty text")
        if (not isinstance(ev, list) or not ev
                or not all(isinstance(x, str) for x in ev)):
            _fail("OMX-INTENT-014",
                  f"property {pid} required_evidence must be a non-empty list of strings")
        if len(set(ev)) != len(ev):
            _fail("OMX-INTENT-014", f"property {pid} required_evidence has duplicates")
        bad = set(ev) - _EVIDENCE_KINDS
        if bad:
            _fail("OMX-INTENT-015",
                  f"property {pid} unknown evidence kinds {sorted(bad)}")
        clean.append({"id": pid, "kind": kind, "description": desc,
                      "required_evidence": list(ev)})
    manifest = IntentManifest(1, component, intent_id, risk, tuple(allowed),
                              tuple(forbidden), oracle, tuple(clean), oracle_sha)
    if project_root is not None:
        validate_oracle(manifest, project_root)
    return manifest


# --- AI-04 / AGENT-05 evidence binding (canonical v2) ----------------------
# Versioned, typed, length-prefixed encoding. No delimiter ambiguity:
# every key/value carries a type tag + u64be length (or fixed width), maps
# and sequences carry element counts, keys are sorted. Distinct input sets
# cannot serialize identically (injective encoding); see regression tests.

EVIDENCE_SCHEMA_VERSION = 2
_EVIDENCE_DOMAIN = b"omnix-evidence"


def _lp(payload):
    return struct.pack(">Q", len(payload)) + payload


def _encode_value(val, depth=0):
    if depth > 32:
        _fail("OMX-EVIDENCE-002", "evidence input nesting too deep")
    if val is None:
        return b"n"
    if isinstance(val, bool):  # before int: bool is distinct from int
        return b"b\x01" if val else b"b\x00"
    if isinstance(val, int):
        return b"i" + _lp(str(val).encode("ascii"))
    if isinstance(val, str):
        try:
            raw = val.encode("utf-8")
        except UnicodeEncodeError:
            _fail("OMX-EVIDENCE-002", "evidence string contains lone surrogates")
        return b"s" + _lp(raw)
    if isinstance(val, (bytes, bytearray)):
        return b"y" + _lp(bytes(val))
    if isinstance(val, (list, tuple)):
        return (b"l" + struct.pack(">Q", len(val))
                + b"".join(_encode_value(v, depth + 1) for v in val))
    if isinstance(val, dict):
        items = []
        for k in val:
            if not isinstance(k, str) or not k:
                _fail("OMX-EVIDENCE-002", "evidence map keys must be non-empty strings")
            items.append(k)
        return (b"m" + struct.pack(">Q", len(items))
                + b"".join(_encode_value(k, depth + 1) + _encode_value(val[k], depth + 1)
                           for k in sorted(items)))
    _fail("OMX-EVIDENCE-002",
          f"unsupported evidence input type {type(val).__name__}; "
          "use str/bytes/int/bool/None/list/dict")


def canonical_evidence_bytes(inputs):
    """Canonical serialized representation bound by the evidence digest."""
    if not isinstance(inputs, dict) or not inputs:
        _fail("OMX-EVIDENCE-001", "evidence requires at least one bound input")
    return (_lp(_EVIDENCE_DOMAIN)
            + struct.pack(">I", EVIDENCE_SCHEMA_VERSION)
            + _encode_value(inputs))


@dataclass(frozen=True)
class Evidence:
    digest: str
    inputs: dict = field(default_factory=dict)
    schema_version: int = EVIDENCE_SCHEMA_VERSION

    def to_json(self):
        return json.dumps({"schema_version": self.schema_version,
                           "digest": self.digest, "inputs": self.inputs},
                          sort_keys=True)


def make_evidence(inputs):
    """Bind evidence to exact typed inputs (source, intent, flags, ...)."""
    canonical = canonical_evidence_bytes(inputs)
    per_input = {k: hashlib.sha256(_encode_value(v)).hexdigest()
                 for k, v in inputs.items()}
    return Evidence(hashlib.sha256(canonical).hexdigest(), per_input)


def verify_evidence(evidence, inputs):
    """True only if schema version matches, every bound input is unchanged
    (value and type), AND per-input hash metadata is intact: evidence.inputs
    must be exactly {name: sha256(canonical typed encoding of value)} for
    the supplied inputs. Tampered/extra/missing/malformed per-input hashes,
    or a malformed digest, reject (stale/insufficient -> False)."""
    try:
        if not isinstance(evidence, Evidence):
            return False
        if evidence.schema_version != EVIDENCE_SCHEMA_VERSION:
            return False
        if not isinstance(evidence.digest, str) or not re.fullmatch(
                r"[0-9a-f]{64}", evidence.digest):
            return False
        if not isinstance(inputs, dict) or not inputs:
            return False
        expected_per_input = {
            k: hashlib.sha256(_encode_value(v)).hexdigest()
            for k, v in inputs.items()}
        if not isinstance(evidence.inputs, dict):
            return False
        if set(evidence.inputs) != set(expected_per_input):
            return False
        for name, digest in expected_per_input.items():
            recorded = evidence.inputs[name]
            if not isinstance(recorded, str) or not re.fullmatch(
                    r"[0-9a-f]{64}", recorded) or recorded != digest:
                return False
        return hashlib.sha256(
            canonical_evidence_bytes(inputs)).hexdigest() == evidence.digest
    except (OmnixG1Error, TypeError, ValueError):
        return False


# --- Section 8.5 assurance policy (per-obligation) --------------------------

class AssuranceStatus(Enum):
    PROVEN = "PROVEN"
    PROVEN_BOUNDED = "PROVEN_BOUNDED"
    TESTED = "TESTED"
    MONITORED = "MONITORED"
    FAILED = "FAILED"
    UNKNOWN = "UNKNOWN"
    NOT_APPLICABLE = "NOT_APPLICABLE"
    WAIVED = "WAIVED"


# Which statuses can satisfy each required evidence kind. TESTED never
# satisfies proof; bounded proof never satisfies unbounded proof.
_KIND_ACCEPT = {
    "proof": {AssuranceStatus.PROVEN},
    "property_test": {AssuranceStatus.TESTED, AssuranceStatus.PROVEN_BOUNDED,
                      AssuranceStatus.PROVEN},
    "unit_test": {AssuranceStatus.TESTED, AssuranceStatus.PROVEN_BOUNDED,
                  AssuranceStatus.PROVEN},
    "integration_test": {AssuranceStatus.TESTED, AssuranceStatus.PROVEN},
    "conformance_test": {AssuranceStatus.TESTED, AssuranceStatus.PROVEN_BOUNDED,
                         AssuranceStatus.PROVEN},
    "mutation_test": {AssuranceStatus.TESTED},
    "fault_injection": {AssuranceStatus.TESTED, AssuranceStatus.MONITORED},
    "runtime_contract": {AssuranceStatus.MONITORED, AssuranceStatus.PROVEN,
                         AssuranceStatus.PROVEN_BOUNDED},
}
_ACCEPT_ANY = {AssuranceStatus.PROVEN, AssuranceStatus.PROVEN_BOUNDED,
               AssuranceStatus.TESTED, AssuranceStatus.MONITORED}


@dataclass(frozen=True)
class ObligationRequirement:
    id: str
    required_evidence: tuple = ()
    proof_required: bool = False


def _requirement_of(entry):
    if isinstance(entry, ObligationRequirement):
        return entry
    if isinstance(entry, str):
        return ObligationRequirement(entry)
    if isinstance(entry, dict):  # manifest property shape
        ev = tuple(entry.get("required_evidence") or ())
        return ObligationRequirement(str(entry.get("id", "")), ev,
                                     proof_required="proof" in ev)
    _fail("OMX-POLICY-001", f"invalid obligation requirement {entry!r}")


def _status_of(raw):
    if isinstance(raw, AssuranceStatus):
        return raw
    if isinstance(raw, str):
        try:
            return AssuranceStatus(raw)
        except ValueError:
            return AssuranceStatus.UNKNOWN
    return AssuranceStatus.UNKNOWN


def _validated_records(raw):
    """Normalize to (records, bare_status). records: list of dicts
    {kind, status, evidence, inputs} that are independently validated:
    known kind, acceptable status for that kind, and evidence bound to
    inputs passing verify_evidence (incl. per-input hash integrity).
    A bare status label / kind claim without bound evidence yields no
    records and is never sufficient for evidence-required obligations."""
    if raw is None:
        return [], None
    if isinstance(raw, (AssuranceStatus, str)):
        return [], _status_of(raw)
    entries = raw if isinstance(raw, (list, tuple)) else [raw]
    records = []
    for entry in entries:
        if not isinstance(entry, dict):
            continue
        kind = entry.get("kind")
        if kind not in _EVIDENCE_KINDS:
            # legacy evidence_kinds claim: unbound label, not a record
            continue
        status = _status_of(entry.get("status"))
        if status not in _KIND_ACCEPT.get(kind, set()):
            continue
        if entry.get("stale"):
            continue
        ev, inputs = entry.get("evidence"), entry.get("inputs")
        if ev is None or inputs is None or not verify_evidence(ev, inputs):
            continue
        records.append({"kind": kind, "status": status,
                        "digest": ev.digest})
    return records, None


def evaluate_policy(obligations, required):
    """Per-obligation §8.5 policy. Returns (accepted, reasons).

    Evidence-required obligations (required_evidence non-empty or
    proof_required) are CONJUNCTIVE: every required kind needs its own
    independently validated record {kind, status, evidence, inputs}
    (distinct evidence digest per kind; one record cannot satisfy two
    kinds). Bare status labels (AssuranceStatus/str, or kind claims
    without bound evidence) never satisfy them. Obligations with no
    evidence requirement accept a bare PROVEN/PROVEN_BOUNDED/TESTED/
    MONITORED status. UNKNOWN/missing/FAILED/WAIVED/NOT_APPLICABLE/
    stale/tampered/insufficient always block. TESTED never satisfies
    proof. G1 assurance foundation only; no G6 proof engine.
    """
    if not isinstance(obligations, dict):
        _fail("OMX-POLICY-001", "obligations must be a dict")
    reasons, accepted = {}, True
    for entry in required:
        req = _requirement_of(entry)
        oid = req.id
        required_kinds = list(dict.fromkeys(req.required_evidence))
        if req.proof_required and "proof" not in required_kinds:
            required_kinds.insert(0, "proof")
        if oid not in obligations:
            reasons[oid] = "missing evidence -> UNKNOWN; blocks release"
            accepted = False
            continue
        raw = obligations[oid]
        if not required_kinds:
            status = _status_of(raw.get("status") if isinstance(raw, dict) else raw)
            if status in _ACCEPT_ANY:
                reasons[oid] = f"{status.value} accepted for this policy"
            else:
                reasons[oid] = f"{status.value} does not satisfy a required obligation; blocks release"
                accepted = False
            continue
        records, bare = _validated_records(raw)
        if bare is not None:
            reasons[oid] = (f"bare status label {bare.value} is not evidence; "
                            f"{required_kinds} each require an independently "
                            "validated record; blocks release")
            accepted = False
            continue
        by_kind, used_digests = {}, set()
        for kind in required_kinds:
            match = next((r for r in records if r["kind"] == kind
                          and r["digest"] not in used_digests), None)
            if match is None:
                by_kind[kind] = None
            else:
                by_kind[kind] = match
                used_digests.add(match["digest"])
        missing = [k for k, v in by_kind.items() if v is None]
        if missing:
            reasons[oid] = (f"insufficient evidence: no independently validated "
                            f"record for {missing} (all of {required_kinds} "
                            "required conjunctively); blocks release")
            accepted = False
        else:
            reasons[oid] = (f"independently validated records satisfy all of "
                            f"{required_kinds}")
    return accepted, reasons
