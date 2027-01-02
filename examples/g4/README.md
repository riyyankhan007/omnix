# Omnix G4 Demo Programs

Ten self-contained, deterministic demos written against the implemented G4 surface: `Int`, `UInt`, `Float`, `Bool`, `String`, `ListInt`, `ListString`,
`MapStringInt`, `OptionInt`, `OptionString`, `ResultInt`, `ResultString`;
structs with field access/assignment; enums with payload and empty
variants; `Some`/`None`/`Ok`/`Err`; `match` (including `_`); `for` over
lists and `range(a, b)`; `while`/`if`; `break`/`continue`; list literals
and indexing; and the G4 builtins (`print`, `len`, `push_int`,
`push_string`, `get_int`, `get_string`, `set_int`, `set_string`,
`sort_int`, `contains_int`, `contains_string`, `map_string_int`,
`map_put`, `map_get`, `map_contains`, `map_keys`, `string_split`,
`string_join`, `string_contains`, `string_len`, `int_to_string`,
`string_to_int`, `read_file`, `write_file`, `to_float`, `to_int`).

No demo reads interactive or environment input (`read_line`, `arg`,
`env` are intentionally unused), so every run prints the same output.
File demos use fixed filenames in the working directory and handle
`Result` values with `match`. Float values print in the runtime's
default format, so summaries below give them to a few decimal places.

| Demo | What it shows | Expected output summary |
| --- | --- | --- |
| `word_frequency.omx` | `string_split`, `MapStringInt` counting, `contains_string`, `map_keys`, `OptionInt` match | 16 total words, 11 unique; frequencies in first-seen order (`the = 4`, `fox = 2`, `dog = 2`, the rest `1`); most frequent word `the` with count 4; `fox` present, `zebra` reported absent; vocabulary line joined with `, `. |
| `student_records.omx` | Struct literal/field assignment, enum with payload (`Honours(Int)`) and empty variants, parallel lists, `sort_int`, `to_float` | Featured student Asha re-marked 88 → 92 (grade B → A, standing pass → honours); class of 5 (Asha 92, Bala 78, Chitra 85, Dev 64, Esha 97); total 416, average 83.2; top scorer Esha (97); sorted scores 64 78 85 92 97, median 85; Chitra enrolled. |
| `inventory.omx` | Struct, name→row `MapStringInt`, `set_int` Bool result, `UInt`, `while` + `continue`, `break` | Capacity 500; 4 products, 62 total units, total value 26178 cents, average ≈ 422.23 cents/unit; low stock lists `gadget` and `gizmo`; gadget restocked 3 → 23; out-of-range `set_int` returns false; first product over 30 units is `sprocket`; ends with 5 products after adding `doohickey`. |
| `csv_processor.omx` | `write_file`/`read_file` (`ResultInt`/`ResultString`), split lines/fields, `string_to_int` | Writes and reads back `g4_csv_processor.csv` (header + 4 rows); rows apples 120, bananas 85, cherries 240, dates 60; grand total 505, average 126.25, largest row cherries (240); reading a missing file is reported as a handled `Err`. |
| `sorting_searching.omx` | Deterministic LCG values, `sort_int`, `contains_int`, hand-written binary search, `break`/`continue` | 20 generated values printed before/after sorting; minimum, maximum, median, sum and mean of the sorted list; binary search finds the median at its index and returns -1 for absent -7; counts evens that are not multiples of 3; first value over 9000 (or -1); sorted order verified `yes`. |
| `json_subset_parser.omx` | Flat-object JSON subset parsed by splitting (no char indexing in G4), `ResultString`/`ResultInt`/`OptionString` | Parses `{"name":"ada","age":36,"score":98,"city":"bengaluru"}` into 4 fields: 2 string fields (name ada, city bengaluru), 2 integer fields (age 36, score 98) summing to 134; an array input and a non-numeric `string_to_int` are rejected as handled `Err`s; `string_to_int("2026")` = 2026. |
| `financial_ledger.omx` | Enum transactions with `Int` payloads, `ResultInt` overdraft rejection, struct account, Float interest, statement file | Opens at 100000 cents; deposit 50000, withdraw 20000, fee 2500, deposit 75000, withdraw 10000 all apply; a 500000 withdrawal is rejected (insufficient funds); 5 applied, 1 rejected, closing balance 192500 cents; 4% interest = 7700 cents, balance with interest 200200; statement written to and read back from `g4_ledger_statement.txt`. |
| `task_manager.omx` | Struct lifecycle, status enum with `_` wildcard match, parallel columns, `set_int`, save/load file | Featured task moves todo → doing → done; 6 tasks, 2 completed (`Write G4 demos`, `Update README`), 4 remaining, ≈ 33.33% complete; next task `Tag release` (priority 1); tasks saved to and reloaded from `g4_tasks.txt` as `title\|priority\|done` lines (6 lines). |
| `unicode_processor.omx` | Unicode literals (accented Latin, Devanagari, Japanese, emoji), `string_len`, `string_contains`, split/join on multi-byte separators | Each sample text printed with its runtime-reported `string_len`, word count, and words joined with ` \| `; mixed text contains `wörld` and 🚀 but not `goodbye`; greetings for english/hindi/japanese/french with map-stored lengths; greetings joined with ` • ` split back into 4 pieces; `string_len("")` = 0 and `string_len("omnix")` = 5. `string_len` counts Unicode codepoints; `string_bytes` counts UTF-8 bytes. |
| `large_collection.omx` | 10,000-element list, large `sort_int`, 2,000-entry map, early `break` | Reversed list 9999…0 sorted to 0…9999; sum 49995000 before and after sorting; 5000 evens; mean 4999.5; middle element 5000; contains 9999 but not 10000; index 1234 holds 1234, out-of-range `get_int` returns `None`; first element above 9990 is 9991; map of 2000 entries sums to 1999000; overwriting key `"42"` returns previous value 42 and size stays 2000. |

## Surface conventions

- Struct fields and enum variants are comma-separated; struct literals
  use `Name { field: expr, ... }`; empty enum variants are constructed
  and matched as `Name.Variant` with no parentheses.
- `push_int`/`push_string`, `sort_int`, `set_int`/`set_string`, and
  `map_put` mutate their collection argument in place.
- `string_join(list, sep)` takes the list first, mirroring
  `string_split(s, sep)`; `map_get` returns `OptionInt`; `Err` carries
  a `String` message for both `ResultInt` and `ResultString`.
- `print` accepts `Int`, `UInt`, `Float`, `Bool`, and `String`, one
  value per call; formatted lines are built with `string_join` rather
  than string concatenation.
- There is no list-of-struct type in G4 (`ListBool` exists), so record sets
  use parallel `ListString`/`ListInt` columns alongside single struct
  values.
