# Omnix language reference 0.1

Programs consist of named functions. Exactly one entry point fn main() -> Unit is required; omitted return type means Unit. Functions may call each other in any declaration order. Functions cannot be overloaded. Parameters are immutable. The built-in print accepts one non-Unit value.

Statements are terminated by semicolons except if and while blocks. Conditions are Bool expressions without required parentheses. let is immutable; var is mutable. Every binding is initialized and inferred unless explicitly annotated. Nested blocks introduce lexical scopes; same-scope duplicate names are rejected. Non-Unit functions require a return on all statically recognized paths; loops are conservatively not considered guaranteed to return. Unreachable statements after guaranteed returns are rejected.

Types: Int is signed 64-bit, Bool is true/false, String is immutable Unicode text, Unit denotes no value. No implicit conversions or null values. Unit bindings and parameters are unsupported.

Operators, low to high precedence: ||, &&, == !=, < <= > >=, + -, * / %, unary ! and -. Binary operators associate left to right. Logical operators short-circuit. Arithmetic is checked, division truncates towards zero and modulo follows the dividend sign. Division or modulo by zero and overflow trap. String supports concatenation and equality; Bool supports equality and logical operators. Int supports arithmetic and comparison. Unit cannot be compared.

String literals use JSON escape syntax and must contain Unicode scalar values. Line comments start with //. Identifiers use ASCII letters, digits and underscores, starting with a letter or underscore. Decimal integer literals only.

Execution starts after every function is type-checked. Interpreter execution has a configurable step limit and fixed call depth limit; these are development safeguards, not a secure sandbox. Source processing and string allocation are not comprehensively resource-bounded.
