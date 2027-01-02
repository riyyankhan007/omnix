//! G4 builtin registry: single source of truth for signatures/effects.
//! HIR resolves user names to canonical builtin names; MIR verifier,
//! interpreter and Cranelift backend all consume this table.
use crate::syntax::Ty;
use Ty::*;
pub struct Builtin {
    pub name: &'static str,
    pub params: &'static [Ty],
    pub result: Ty,
    pub effect: Option<&'static str>,
}
const fn b(
    name: &'static str,
    params: &'static [Ty],
    result: Ty,
    effect: Option<&'static str>,
) -> Builtin {
    Builtin {
        name,
        params,
        result,
        effect,
    }
}
pub const BUILTINS: &[Builtin] = &[
    b("assert", &[Bool], Unit, None),
    b("list_int", &[], ListInt, Some("allocation")),
    b("list_string", &[], ListString, Some("allocation")),
    b("list_float", &[], ListFloat, Some("allocation")),
    b("list_bool", &[], ListBool, Some("allocation")),
    b("map_string_int", &[], MapStringInt, Some("allocation")),
    b(
        "map_string_string",
        &[],
        MapStringString,
        Some("allocation"),
    ),
    b("range", &[Int, Int], ListInt, Some("allocation")),
    b("snapshot_int", &[ListInt], ListInt, Some("allocation")),
    b(
        "snapshot_string",
        &[ListString],
        ListString,
        Some("allocation"),
    ),
    b(
        "snapshot_float",
        &[ListFloat],
        ListFloat,
        Some("allocation"),
    ),
    b("snapshot_bool", &[ListBool], ListBool, Some("allocation")),
    b("push_int", &[ListInt, Int], Unit, Some("mutation")),
    b("push_string", &[ListString, String], Unit, Some("mutation")),
    b("push_float", &[ListFloat, Float], Unit, Some("mutation")),
    b("push_bool", &[ListBool, Bool], Unit, Some("mutation")),
    b("pop_int", &[ListInt], OptionInt, Some("mutation")),
    b("pop_string", &[ListString], OptionString, Some("mutation")),
    b("get_int", &[ListInt, Int], OptionInt, None),
    b("get_string", &[ListString, Int], OptionString, None),
    b("get_float", &[ListFloat, Int], OptionFloat, None),
    b("get_bool", &[ListBool, Int], OptionBool, None),
    b("index_int", &[ListInt, Int], Int, None),
    b("index_string", &[ListString, Int], String, None),
    b("index_float", &[ListFloat, Int], Float, None),
    b("index_bool", &[ListBool, Int], Bool, None),
    b("set_int", &[ListInt, Int, Int], Bool, Some("mutation")),
    b(
        "set_string",
        &[ListString, Int, String],
        Bool,
        Some("mutation"),
    ),
    b(
        "index_set_int",
        &[ListInt, Int, Int],
        Unit,
        Some("mutation"),
    ),
    b(
        "index_set_string",
        &[ListString, Int, String],
        Unit,
        Some("mutation"),
    ),
    b("remove_int", &[ListInt, Int], OptionInt, Some("mutation")),
    b(
        "remove_string",
        &[ListString, Int],
        OptionString,
        Some("mutation"),
    ),
    b("len_int", &[ListInt], Int, None),
    b("len_string", &[ListString], Int, None),
    b("len_float", &[ListFloat], Int, None),
    b("len_bool", &[ListBool], Int, None),
    b("sort_int", &[ListInt], Unit, Some("mutation")),
    b("sort_string", &[ListString], Unit, Some("mutation")),
    b("contains_int", &[ListInt, Int], Bool, None),
    b("contains_string", &[ListString, String], Bool, None),
    b(
        "map_put_int",
        &[MapStringInt, String, Int],
        OptionInt,
        Some("mutation"),
    ),
    b("map_get_int", &[MapStringInt, String], OptionInt, None),
    b("map_contains_int", &[MapStringInt, String], Bool, None),
    b(
        "map_remove_int",
        &[MapStringInt, String],
        OptionInt,
        Some("mutation"),
    ),
    b("map_len_int", &[MapStringInt], Int, None),
    b(
        "map_keys_int",
        &[MapStringInt],
        ListString,
        Some("allocation"),
    ),
    b(
        "map_put_string",
        &[MapStringString, String, String],
        OptionString,
        Some("mutation"),
    ),
    b(
        "map_get_string",
        &[MapStringString, String],
        OptionString,
        None,
    ),
    b(
        "map_contains_string",
        &[MapStringString, String],
        Bool,
        None,
    ),
    b(
        "map_remove_string",
        &[MapStringString, String],
        OptionString,
        Some("mutation"),
    ),
    b("map_len_string", &[MapStringString], Int, None),
    b(
        "map_keys_string",
        &[MapStringString],
        ListString,
        Some("allocation"),
    ),
    b("str_len", &[String], Int, None),
    b("str_bytes", &[String], Int, None),
    b(
        "str_slice",
        &[String, Int, Int],
        ResultString,
        Some("allocation"),
    ),
    b("str_contains", &[String, String], Bool, None),
    b(
        "str_split",
        &[String, String],
        ListString,
        Some("allocation"),
    ),
    b(
        "str_join",
        &[ListString, String],
        String,
        Some("allocation"),
    ),
    b("str_upper", &[String], String, Some("allocation")),
    b("str_lower", &[String], String, Some("allocation")),
    b("str_trim", &[String], String, Some("allocation")),
    b("str_get", &[String, Int], OptionString, Some("allocation")),
    b("str_cmp", &[String, String], Int, None),
    b("int_to_string", &[Int], String, Some("allocation")),
    b("uint_to_string", &[UInt], String, Some("allocation")),
    b("float_to_string", &[Float], String, Some("allocation")),
    b("bool_to_string", &[Bool], String, Some("allocation")),
    b("string_to_int", &[String], ResultInt, None),
    b("string_to_float", &[String], ResultFloat, None),
    b("to_float", &[Int], Float, None),
    b("to_int", &[Float], Int, None),
    b("int_to_uint", &[Int], UInt, None),
    b("uint_to_int", &[UInt], Int, None),
    b("uint_to_float", &[UInt], Float, None),
    b("arg_count", &[], Int, Some("environment")),
    b("arg", &[Int], OptionString, Some("environment")),
    b("env", &[String], OptionString, Some("environment")),
    b("read_line", &[], OptionString, Some("input")),
    b("read_file", &[String], ResultString, Some("filesystem")),
    b(
        "write_file",
        &[String, String],
        ResultInt,
        Some("filesystem"),
    ),
    b(
        "append_file",
        &[String, String],
        ResultInt,
        Some("filesystem"),
    ),
    b("file_exists", &[String], Bool, Some("filesystem")),
    // Internal constructors/accessors (not user-callable by these names in HIR
    // except through syntax): option/result/enum/record/match machinery.
    b("option_some_int", &[Int], OptionInt, Some("allocation")),
    b(
        "option_some_string",
        &[String],
        OptionString,
        Some("allocation"),
    ),
    b(
        "option_some_float",
        &[Float],
        OptionFloat,
        Some("allocation"),
    ),
    b("option_some_bool", &[Bool], OptionBool, Some("allocation")),
    b("option_none_int", &[], OptionInt, Some("allocation")),
    b("option_none_string", &[], OptionString, Some("allocation")),
    b("option_none_float", &[], OptionFloat, Some("allocation")),
    b("option_none_bool", &[], OptionBool, Some("allocation")),
    b("option_is_some_int", &[OptionInt], Bool, None),
    b("option_is_some_string", &[OptionString], Bool, None),
    b("option_is_some_float", &[OptionFloat], Bool, None),
    b("option_is_some_bool", &[OptionBool], Bool, None),
    b("option_unwrap_int", &[OptionInt], Int, None),
    b("option_unwrap_string", &[OptionString], String, None),
    b("option_unwrap_float", &[OptionFloat], Float, None),
    b("option_unwrap_bool", &[OptionBool], Bool, None),
    b("result_ok_int", &[Int], ResultInt, Some("allocation")),
    b(
        "result_ok_string",
        &[String],
        ResultString,
        Some("allocation"),
    ),
    b("result_ok_float", &[Float], ResultFloat, Some("allocation")),
    b("result_err_int", &[String], ResultInt, Some("allocation")),
    b(
        "result_err_string",
        &[String],
        ResultString,
        Some("allocation"),
    ),
    b(
        "result_err_float",
        &[String],
        ResultFloat,
        Some("allocation"),
    ),
    b("result_is_ok_int", &[ResultInt], Bool, None),
    b("result_is_ok_string", &[ResultString], Bool, None),
    b("result_is_ok_float", &[ResultFloat], Bool, None),
    b("result_unwrap_int", &[ResultInt], Int, None),
    b("result_unwrap_string", &[ResultString], String, None),
    b("result_unwrap_float", &[ResultFloat], Float, None),
    b("result_err_msg_int", &[ResultInt], String, None),
    b("result_err_msg_string", &[ResultString], String, None),
    b("result_err_msg_float", &[ResultFloat], String, None),
];
pub fn lookup(name: &str) -> Option<&'static Builtin> {
    BUILTINS.iter().find(|x| x.name == name)
}
/// User-facing aliases resolved by argument type in HIR.
pub fn alias(name: &str, args: &[Ty]) -> Option<&'static str> {
    Some(match (name, args) {
        ("len", [ListInt]) => "len_int",
        ("len", [ListString]) => "len_string",
        ("len", [ListFloat]) => "len_float",
        ("len", [ListBool]) => "len_bool",
        ("len", [ArrayInt(_)]) => "len_int",
        ("len", [ArrayString(_)]) => "len_string",
        ("len", [MapStringInt]) => "map_len_int",
        ("len", [MapStringString]) => "map_len_string",
        ("len", [String]) => "str_len",
        ("push", [ListInt, _]) => "push_int",
        ("push", [ListString, _]) => "push_string",
        ("push", [ListFloat, _]) => "push_float",
        ("push", [ListBool, _]) => "push_bool",
        ("pop", [ListInt]) => "pop_int",
        ("pop", [ListString]) => "pop_string",
        ("get", [ListInt, _]) => "get_int",
        ("get", [ListString, _]) => "get_string",
        ("get", [ListFloat, _]) => "get_float",
        ("get", [ListBool, _]) => "get_bool",
        ("get", [ArrayInt(_), _]) => "get_int",
        ("get", [ArrayString(_), _]) => "get_string",
        ("get", [MapStringInt, _]) => "map_get_int",
        ("get", [MapStringString, _]) => "map_get_string",
        ("set", [ListInt, _, _]) => "set_int",
        ("set", [ListString, _, _]) => "set_string",
        ("remove", [ListInt, _]) => "remove_int",
        ("remove", [ListString, _]) => "remove_string",
        ("remove", [MapStringInt, _]) => "map_remove_int",
        ("remove", [MapStringString, _]) => "map_remove_string",
        ("sort", [ListInt]) => "sort_int",
        ("sort", [ListString]) => "sort_string",
        ("contains", [ListInt, _]) => "contains_int",
        ("contains", [ListString, _]) => "contains_string",
        ("contains", [ArrayInt(_), _]) => "contains_int",
        ("contains", [ArrayString(_), _]) => "contains_string",
        ("contains", [MapStringInt, _]) => "map_contains_int",
        ("contains", [MapStringString, _]) => "map_contains_string",
        ("contains", [String, _]) => "str_contains",
        ("map_put", [MapStringInt, _, _]) => "map_put_int",
        ("map_put", [MapStringString, _, _]) => "map_put_string",
        ("map_get", [MapStringInt, _]) => "map_get_int",
        ("map_get", [MapStringString, _]) => "map_get_string",
        ("map_contains", [MapStringInt, _]) => "map_contains_int",
        ("map_contains", [MapStringString, _]) => "map_contains_string",
        ("map_keys", [MapStringInt]) => "map_keys_int",
        ("map_keys", [MapStringString]) => "map_keys_string",
        ("map_remove", [MapStringInt, _]) => "map_remove_int",
        ("map_remove", [MapStringString, _]) => "map_remove_string",
        ("map_len", [MapStringInt]) => "map_len_int",
        ("map_len", [MapStringString]) => "map_len_string",
        ("string_len", _) => "str_len",
        ("string_bytes", _) => "str_bytes",
        ("string_slice", _) => "str_slice",
        ("string_contains", _) => "str_contains",
        ("string_split", _) => "str_split",
        ("string_join", _) => "str_join",
        ("string_upper", _) => "str_upper",
        ("string_lower", _) => "str_lower",
        ("string_trim", _) => "str_trim",
        ("string_get", _) => "str_get",
        ("string_cmp", _) => "str_cmp",
        _ => return None,
    })
}

/// Dynamic signatures for record/enum machinery, resolved against decls.
pub fn dynamic_signature(
    name: &str,
    structs: &[crate::syntax::StructDecl],
    enums: &[crate::syntax::EnumDecl],
) -> Option<(Vec<Ty>, Ty, Option<&'static str>)> {
    let parts: Vec<&str> = name.split('_').collect();
    match parts.as_slice() {
        ["record", "make", id] => {
            let id = id_parse(id)?;
            let d = structs.get(id)?;
            Some((
                d.fields.iter().map(|f| f.1).collect(),
                Ty::Record(id as u16),
                Some("allocation"),
            ))
        }
        ["field", "get", id, idx] => {
            let (id, idx) = (id_parse(id)?, id_parse(idx)?);
            let d = structs.get(id)?;
            Some((vec![Ty::Record(id as u16)], d.fields.get(idx)?.1, None))
        }
        ["field", "set", id, idx] => {
            let (id, idx) = (id_parse(id)?, id_parse(idx)?);
            let d = structs.get(id)?;
            Some((
                vec![Ty::Record(id as u16), d.fields.get(idx)?.1],
                Ty::Unit,
                Some("mutation"),
            ))
        }
        ["enum", "make", id, tag] => {
            let (id, tag) = (id_parse(id)?, id_parse(tag)?);
            let d = enums.get(id)?;
            let payload = d.variants.get(tag)?.1.unwrap_or(Ty::Int);
            Some((vec![payload], Ty::Enum(id as u16), Some("allocation")))
        }
        ["enum", "tag", id] => {
            let id = id_parse(id)?;
            enums.get(id)?;
            Some((vec![Ty::Enum(id as u16)], Ty::Int, None))
        }
        ["enum", "payload", id, tag] => {
            let (id, tag) = (id_parse(id)?, id_parse(tag)?);
            let d = enums.get(id)?;
            Some((vec![Ty::Enum(id as u16)], d.variants.get(tag)?.1?, None))
        }
        // B2: the only List -> Array conversion. The length is part of
        // the builtin name, checked at runtime (trap OMX-RUNTIME-003 on
        // mismatch) and the result is a fresh copy, so no mutable List
        // alias to an Array value can be created through it.
        ["array", "from", "list", "int", n] => {
            let n = id_parse(n)?;
            if n == 0 || n > u16::MAX as usize {
                return None;
            }
            Some((
                vec![Ty::ListInt],
                Ty::ArrayInt(n as u16),
                Some("allocation"),
            ))
        }
        ["array", "from", "list", "string", n] => {
            let n = id_parse(n)?;
            if n == 0 || n > u16::MAX as usize {
                return None;
            }
            Some((
                vec![Ty::ListString],
                Ty::ArrayString(n as u16),
                Some("allocation"),
            ))
        }
        _ => None,
    }
}
/// Canonical decimal id: digits only, no sign, no leading zeros
/// (except "0" itself), so each dynamic builtin has exactly one name.
fn id_parse(s: &str) -> Option<usize> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) || (s.len() > 1 && s.starts_with('0'))
    {
        return None;
    }
    s.parse().ok()
}

/// B2-2 shared argument compatibility, used by HIR, the MIR verifier
/// (declared local types) and the interpreter (declared types plus a
/// runtime length check on the value): exact type, or an Array<T,N>
/// passed where List<T> is expected to a read-only builtin. Mutating
/// builtins (push_*, index_set_*, set_*, pop_*, remove_*, sort_*)
/// never accept an Array, and a List never satisfies an Array
/// parameter (construction goes through array_from_list_*_<n>).
pub fn arg_compatible(name: &str, actual: Ty, expected: Ty) -> bool {
    if actual == expected {
        return true;
    }
    let read_only = (name.starts_with("index_") && !name.starts_with("index_set"))
        || name.starts_with("len_")
        || name.starts_with("contains_")
        || name.starts_with("get_")
        || name.starts_with("snapshot_")
        || name == "str_join";
    read_only
        && ((matches!(actual, Ty::ArrayInt(_)) && expected == Ty::ListInt)
            || (matches!(actual, Ty::ArrayString(_)) && expected == Ty::ListString))
}

/// Names a user function may not take in MIR: `print`, every static
/// builtin, and every canonical dynamic builtin name (record/enum
/// machinery and array_from_list_*_<n>), whether or not the id it
/// references exists in this program.
pub fn is_reserved_name(name: &str) -> bool {
    if name == "print" || lookup(name).is_some() {
        return true;
    }
    let parts: Vec<&str> = name.split('_').collect();
    match parts.as_slice() {
        ["record", "make", id] | ["enum", "tag", id] => id_parse(id).is_some(),
        ["field", "get", id, idx]
        | ["field", "set", id, idx]
        | ["enum", "make", id, idx]
        | ["enum", "payload", id, idx] => id_parse(id).is_some() && id_parse(idx).is_some(),
        ["array", "from", "list", "int", n] | ["array", "from", "list", "string", n] => {
            id_parse(n).map(|n| n > 0).unwrap_or(false)
        }
        _ => false,
    }
}
