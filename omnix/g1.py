import hashlib
import json
import re
import tomllib
from dataclasses import dataclass, field
from enum import Enum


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


@dataclass(frozen=True)
class Limits:
    max_source_bytes: int = 1_000_000
    max_tokens: int = 200_000
    max_nesting_depth: int = 200
    max_string_bytes: int = 100_000
    max_functions: int = 10_000

    def __post_init__(self):
        for name in ("max_source_bytes", "max_tokens", "max_nesting_depth",
                     "max_string_bytes", "max_functions"):
            if getattr(self, name) <= 0:
                _fail("OMX-LIMIT-000", f"limit {name} must be positive")


_TOKEN_RE = re.compile(
    r'"(?:[^"\\\n\r]|\\.)*"|//[^\n]*|[A-Za-z_][A-Za-z_0-9]*|[0-9]+|->|==|!=|<=|>=|&&|\|\||[{}():;,=+*/%<>!\-]|\s+|.',
    re.DOTALL,
)


def check_source_limits(source, limits=Limits()):
    """SEC-02/COMP-12: bounded source processing, controlled diagnostics.

    Returns a stats dict. Raises OmnixG1Error on invalid UTF-8 (bytes input),
    NUL, or any limit exceeded. Never hangs: single linear scan.
    """
    if isinstance(source, (bytes, bytearray)):
        try:
            source = bytes(source).decode("utf-8")
        except UnicodeDecodeError as e:
            _fail("OMX-SRC-001", f"invalid UTF-8 at byte {e.start}",
                  byte_offset=e.start)
    if not isinstance(source, str):
        _fail("OMX-SRC-002", "source must be str or UTF-8 bytes")
    # Reject lone surrogates before encoding (invalid Unicode scalars).
    for i, ch in enumerate(source):
        if 0xD800 <= ord(ch) <= 0xDFFF:
            _fail("OMX-SRC-004", "invalid Unicode scalar (surrogate) in source",
                  byte_offset=i)
    raw = source.encode("utf-8")
    if len(raw) > limits.max_source_bytes:
        _fail("OMX-LIMIT-001",
              f"source {len(raw)} bytes exceeds limit {limits.max_source_bytes}")
    if "\x00" in source:
        _fail("OMX-SRC-003", "NUL character in source",
              byte_offset=source.index("\x00"))
    tokens = depth = max_depth = functions = 0
    line = col = 1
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
        if "\n" in text:
            line += text.count("\n")
            col = len(text.rsplit("\n", 1)[1]) + 1
        else:
            col += len(text)
    return {"source_bytes": len(raw), "tokens": tokens,
            "max_nesting_depth": max_depth, "functions": functions}


def effect_summary(source):
    """EFF-01 partial: 0.1 surface has exactly one effect, print -> output.

    Conservative: any `print(` call token marks output effect. This is a
    lexical summary pending typed HIR; it never claims purity when print
    appears, including in comments/strings (over-approximate, fail-safe).
    """
    effects = set()
    if re.search(r"\bprint\s*\(", source):
        effects.add("output")
    return {"effects": sorted(effects), "pure": not effects,
            "basis": "lexical-0.1-partial"}


# --- AI-01 intent manifest -------------------------------------------------

_RISK = {"low", "medium", "high", "critical"}
_EVIDENCE_KINDS = {"proof", "property_test", "runtime_contract",
                   "integration_test", "fault_injection", "unit_test",
                   "conformance_test", "mutation_test"}


@dataclass(frozen=True)
class IntentManifest:
    schema_version: int
    component: str
    intent_id: str
    risk_class: str
    allowed_effects: tuple
    forbidden_effects: tuple
    oracle: str
    properties: tuple  # tuple of dicts, validated


def load_intent_manifest(text):
    """Parse+validate an intent manifest (TOML). Invalid/dangling -> error."""
    try:
        data = tomllib.loads(text)
    except tomllib.TOMLDecodeError as e:
        _fail("OMX-INTENT-001", f"invalid TOML: {e}")
    def need(key):
        if key not in data:
            _fail("OMX-INTENT-002", f"manifest missing required field {key!r}")
        return data[key]
    if need("schema_version") != 1:
        _fail("OMX-INTENT-003", "unsupported manifest schema_version (want 1)")
    component, intent_id = need("component"), need("intent_id")
    if not isinstance(component, str) or not component.strip():
        _fail("OMX-INTENT-004", "component must be a non-empty string")
    if not isinstance(intent_id, str) or not intent_id.strip():
        _fail("OMX-INTENT-004", "intent_id must be a non-empty string")
    risk = need("risk_class")
    if risk not in _RISK:
        _fail("OMX-INTENT-005", f"risk_class must be one of {sorted(_RISK)}")
    allowed = need("allowed_effects")
    forbidden = need("forbidden_effects")
    for name, val in (("allowed_effects", allowed), ("forbidden_effects", forbidden)):
        if not isinstance(val, list) or not all(isinstance(x, str) and x for x in val):
            _fail("OMX-INTENT-006", f"{name} must be a list of non-empty strings")
    overlap = set(allowed) & set(forbidden)
    if overlap:
        _fail("OMX-INTENT-007",
              f"effects both allowed and forbidden: {sorted(overlap)}")
    oracle = need("oracle")
    if not isinstance(oracle, str) or not oracle.strip():
        _fail("OMX-INTENT-008", "oracle must name an independent oracle path")
    props = need("properties")
    if not isinstance(props, list) or not props:
        _fail("OMX-INTENT-009", "properties must be a non-empty list")
    seen = set()
    for p in props:
        if not isinstance(p, dict):
            _fail("OMX-INTENT-010", "each property must be a table")
        for key in ("id", "kind", "description", "required_evidence"):
            if key not in p:
                _fail("OMX-INTENT-011", f"property missing {key!r}")
        if p["id"] in seen:
            _fail("OMX-INTENT-012", f"duplicate property id {p['id']!r}")
        seen.add(p["id"])
        if not str(p["description"]).strip():
            _fail("OMX-INTENT-013", f"property {p['id']} has empty description")
        ev = p["required_evidence"]
        if not isinstance(ev, list) or not ev:
            _fail("OMX-INTENT-014",
                  f"property {p['id']} requires at least one evidence kind")
        bad = set(ev) - _EVIDENCE_KINDS
        if bad:
            _fail("OMX-INTENT-015",
                  f"property {p['id']} unknown evidence kinds {sorted(bad)}")
    return IntentManifest(1, component, intent_id, risk, tuple(allowed),
                          tuple(forbidden), oracle, tuple(props))


# --- AI-04 / AGENT-05 evidence binding -------------------------------------

@dataclass(frozen=True)
class Evidence:
    digest: str
    inputs: dict = field(default_factory=dict)

    def to_json(self):
        return json.dumps({"schema_version": 1, "digest": self.digest,
                           "inputs": self.inputs}, sort_keys=True)


def _digest(inputs):
    h = hashlib.sha256()
    for name in sorted(inputs):
        h.update(name.encode("utf-8")); h.update(b"\0")
        val = inputs[name]
        h.update(val if isinstance(val, bytes) else str(val).encode("utf-8"))
        h.update(b"\0")
    return h.hexdigest()


def make_evidence(inputs):
    """Bind evidence to exact inputs (source, intent, flags, versions...)."""
    if not inputs:
        _fail("OMX-EVIDENCE-001", "evidence requires at least one bound input")
    return Evidence(_digest(inputs), {k: hashlib.sha256(
        v if isinstance(v, bytes) else str(v).encode()).hexdigest()
        for k, v in inputs.items()})


def verify_evidence(evidence, inputs):
    """True only if every bound input is unchanged; stale -> False."""
    return _digest(inputs) == evidence.digest


# --- Section 8.5 assurance policy ------------------------------------------

class AssuranceStatus(Enum):
    PROVEN = "PROVEN"
    PROVEN_BOUNDED = "PROVEN_BOUNDED"
    TESTED = "TESTED"
    MONITORED = "MONITORED"
    FAILED = "FAILED"
    UNKNOWN = "UNKNOWN"
    NOT_APPLICABLE = "NOT_APPLICABLE"
    WAIVED = "WAIVED"


_ACCEPT = {AssuranceStatus.PROVEN, AssuranceStatus.PROVEN_BOUNDED,
           AssuranceStatus.TESTED, AssuranceStatus.MONITORED}


def evaluate_policy(obligations, required):
    """obligations: {id: AssuranceStatus}; required: iterable of ids.

    Returns (accepted: bool, reasons: dict). UNKNOWN/FAILED/missing reject
    when required. WAIVED never counts as proof and rejects in strict mode.
    No single green badge hides an unresolved obligation.
    """
    reasons, accepted = {}, True
    for oid in required:
        status = obligations.get(oid)
        if status is None:
            reasons[oid] = "missing evidence -> UNKNOWN"; accepted = False
        elif status in _ACCEPT:
            reasons[oid] = f"{status.value} accepted for this policy"
        elif status is AssuranceStatus.NOT_APPLICABLE:
            reasons[oid] = "NOT_APPLICABLE requires reviewed rationale"
            accepted = False
        elif status is AssuranceStatus.WAIVED:
            reasons[oid] = "WAIVED is not proof; strict policy rejects"
            accepted = False
        else:
            reasons[oid] = f"{status.value} rejects release"; accepted = False
    return accepted, reasons
