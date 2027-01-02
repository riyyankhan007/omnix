# Omnix language reference 0.1

Programs consist of named functions. Exactly one entry point fn main() -> Unit is required; omitted return type means Unit. Functions may call each other in any declaration order. Functions cannot be overloaded. Parameters are immutable. The built-in print accepts one non-Unit value.

Statements are terminated by semicolons except if and while blocks. Conditions are Bool expressions without required parentheses. let is immutable; var is mutable. Every binding is initialized and inferred unless explicitly annotated. Nested blocks introduce lexical scopes; same-scope duplicate names are rejected. Non-Unit functions require a return on all statically recognized paths; loops are conservatively not considered guaranteed to return. Unreachable statements after guaranteed returns are rejected.

Types: Int is signed 64-bit, Bool is true/false, String is immutable Unicode text, Unit denotes no value. No implicit conversions or null values. Unit bindings and parameters are unsupported.

Operators, low to high precedence: ||, &&, == !=, < <= > >=, + -, * / %, unary ! and -. Binary operators associate left to right. Logical operators short-circuit. Arithmetic is checked, division truncates towards zero and modulo follows the dividend sign. Division or modulo by zero and overflow trap. String supports concatenation and equality; Bool supports equality and logical operators. Int supports arithmetic and comparison. Unit cannot be compared.

String literals use JSON escape syntax and must contain Unicode scalar values. Line comments start with //. Identifiers use ASCII letters, digits and underscores, starting with a letter or underscore. Decimal integer literals only.

Execution starts after every function is type-checked. Interpreter execution (Python oracle and Rust MIR interpreter) has a configurable step limit and fixed call depth limit (64); these are development safeguards, not a secure sandbox and **not a native security boundary**. One step is charged before entry into a user function call (including `main`), before each `while`-condition evaluation (including the final false one), and per `for`-iteration test plus one final exhaustion test on normal completion; statements, expressions, builtins and `print` charge nothing (normative detail: `docs/G4-D10.md`, founder conditional approval 29 Dec 2026). **The native engine has no step limit** (documented deviation DEV-NATIVE-STEP): native non-terminating programs are bounded only by the 1 GiB live-byte heap budget, which bounds live heap, not CPU time or output. Do not claim DoS resistance or safe untrusted-code execution from step accounting. Source processing and string allocation are not comprehensively resource-bounded in the interpreters.

## G4 additions (candidate, PARTIAL)

Types add UInt (checked u64, `42u`; non-negative integer literals adapt
to expected UInt/Float), Float (f64 IEEE; finite literals; division by
zero yields inf/NaN; printed with six decimal places, trailing zeros
trimmed, at least `.0`), List<T>, Map<String,T>, Option<T>,
Result<T,String>, Array<T,N> for documented scalar/String T, records
(`struct`) and enums with scalar/String payloads. No implicit numeric
conversions otherwise; explicit conversion builtins only.

Heap values use the ADR 0003 hybrid conservative tracing GC
(native; host GC / Rc in the interpreters): no manual free, no null,
collections/records alias with observable mutation, strings immutable.
`for x in xs` iterates a snapshot of the list, so mutating `xs`
inside the loop does not affect iteration (QA-D3).
Indexing traps OMX-RUNTIME-004 out of bounds; `get` returns Option.
Map iteration is insertion order. String length/slicing/indexing are
Unicode-codepoint based; `string_bytes` is UTF-8 bytes.

`match` (statement and expression) is exhaustiveness-checked for
Option/Result/enum/Bool; other scrutinees require a wildcard/binding.
`for x in list`, `for i in range(a,b)`, `break`, `continue`, `else if`,
field/index assignment (record root must be `var`) are supported.
Result/Option constructors require an expected type for `None`/`Err`.
IO builtins: args after `--`, env, read_line, file read/write/append;
IO failures are Result values. Effects include allocation, mutation,
input, filesystem and environment. User generics, closures, modules,
concurrency and networking are deferred to G5.
