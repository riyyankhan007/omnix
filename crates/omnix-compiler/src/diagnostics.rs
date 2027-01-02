//! COMP-01/AGENT-01/03: spans and stable diagnostics (schema v1 parity).
use std::fmt;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Span {
    pub line: u32,
    pub column: u32,
    pub byte_offset: usize,
}
impl Span {
    pub fn new(line: u32, column: u32, byte_offset: usize) -> Self {
        Self {
            line,
            column,
            byte_offset,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub code: &'static str,
    pub message: String,
    pub span: Span,
}
impl Diagnostic {
    pub fn new(code: &'static str, message: impl Into<String>, span: Span) -> Self {
        Self {
            code,
            message: message.into(),
            span,
        }
    }
    pub fn to_json(&self) -> String {
        format!("{{\"code\": {}, \"message\": {}, \"schema_version\": 1, \"severity\": \"error\", \"span\": {{\"byte_offset\": {}, \"column\": {}, \"line\": {}}}}}",
            json_str(self.code), json_str(&self.message), self.span.byte_offset, self.span.column, self.span.line)
    }
}
impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}:{}: {}: {}",
            self.span.line, self.span.column, self.code, self.message
        )
    }
}
impl std::error::Error for Diagnostic {}
pub type Result<T> = std::result::Result<T, Diagnostic>;

pub fn json_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// SEC-02/COMP-12 limits; defaults identical to G1 Python reference.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub max_source_bytes: usize,
    pub max_tokens: usize,
    pub max_nesting_depth: usize,
    pub max_string_bytes: usize,
    pub max_functions: usize,
    pub max_ast_depth: usize,
    pub max_expr_depth: usize,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            max_source_bytes: 1_000_000,
            max_tokens: 200_000,
            max_nesting_depth: 200,
            max_string_bytes: 100_000,
            max_functions: 10_000,
            max_ast_depth: 100,
            max_expr_depth: 100,
        }
    }
}
impl Limits {
    pub fn validate(&self) -> Result<()> {
        for (name, v) in [
            ("max_source_bytes", self.max_source_bytes),
            ("max_tokens", self.max_tokens),
            ("max_nesting_depth", self.max_nesting_depth),
            ("max_string_bytes", self.max_string_bytes),
            ("max_functions", self.max_functions),
            ("max_ast_depth", self.max_ast_depth),
            ("max_expr_depth", self.max_expr_depth),
        ] {
            if v == 0 || (name == "max_string_bytes" && v > i64::MAX as usize) {
                return Err(Diagnostic::new(
                    "OMX-LIMIT-000",
                    format!("limit {name} must be a positive integer within i64 range"),
                    Span::default(),
                ));
            }
        }
        Ok(())
    }
}
