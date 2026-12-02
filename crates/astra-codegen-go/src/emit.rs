//! Deterministic Go source emitter for the checked typed-IR boundary.
//!
//! The emitter never depends on hash iteration order: names are collected in
//! `BTreeSet`s and annotations are only queried by span. Unsupported AST forms
//! are recorded and returned as a stable `NS80xx` diagnostic before any output
//! is handed to the caller.

use std::collections::{BTreeSet, HashMap};

use astra_core::ast::{
    BinaryOp, Block, ElseBranch, Expr, ExprKind, FailArguments, FieldInit, Item, ItemKind, Literal,
    MapEntry, MatchArm, MatchArmBody, Pattern, PatternKind, ScriptBlock, Stmt, StmtKind,
    StructFields, Type, TypeKind, TypePath, UnaryOp,
};

use crate::{BackendError, GeneratedGo, GoModule, TARGET};

/// Small, dependency-free helpers injected into every generated file.
const PRELUDE: &str = r#"
type astraOption[T any] struct {
    Value T
    Set   bool
}

type astraResult[T any] struct {
    Value T
    Err   any
}

type astraRangeSpec struct {
    Start     int
    End       int
    Inclusive bool
}

const (
    astraTagNone = 0
    astraTagSome = 1
    astraTagErr  = 0
    astraTagOk   = 1
)

func astraSome[T any](value T) astraOption[T] {
    return astraOption[T]{Value: value, Set: true}
}

func astraNone[T any]() astraOption[T] { return astraOption[T]{} }

func astraOk[T any](value T) astraResult[T] { return astraResult[T]{Value: value} }

func astraErr[T any](err any) astraResult[T] { return astraResult[T]{Err: err} }

func astraRange(start int, end int, inclusive bool) astraRangeSpec {
    return astraRangeSpec{Start: start, End: end, Inclusive: inclusive}
}

func astraTuple2[A any, B any](a A, b B) struct {
    F0 A
    F1 B
} {
    return struct {
        F0 A
        F1 B
    }{F0: a, F1: b}
}

func astraTuple3[A any, B any, C any](a A, b B, c C) struct {
    F0 A
    F1 B
    F2 C
} {
    return struct {
        F0 A
        F1 B
        F2 C
    }{F0: a, F1: b, F2: c}
}

func astraPush[T any](slice []T, value T) []T { return append(slice, value) }

func astraInsert[K comparable, V any](m map[K]V, key K, value V) map[K]V {
    m[key] = value
    return m
}

func astraContains[K comparable, V any](m map[K]V, key K) bool {
    _, ok := m[key]
    return ok
}

// Map indexing must panic on a missing key instead of yielding the zero value.
func astraMapIndex[K comparable, V any](m map[K]V, key K) V {
    value, ok := m[key]
    if !ok {
        panic("map key not found")
    }
    return value
}

// get preserves presence: a missing key becomes a None-shaped astraOption.
func astraMapGet[K comparable, V any](m map[K]V, key K) astraOption[V] {
    value, ok := m[key]
    return astraOption[V]{Value: value, Set: ok}
}

func astraSliceGet[T any](slice []T, index int) astraOption[T] {
    if index < 0 || index >= len(slice) {
        return astraOption[T]{}
    }
    return astraOption[T]{Value: slice[index], Set: true}
}

func astraStrChars(s string) []string {
    runes := []rune(s)
    out := make([]string, len(runes))
    for i, r := range runes {
        out[i] = string(r)
    }
    return out
}

// insert replaces an existing entry and reports the previous value as an
// astraOption, matching the checked `map.insert` signature.
func astraMapInsert[K comparable, V any](m map[K]V, key K, value V) astraOption[V] {
    previous, ok := m[key]
    m[key] = value
    return astraOption[V]{Value: previous, Set: ok}
}

func astraUnwrapOption[T any](value astraOption[T]) T {
    if !value.Set {
        panic("unwrap on None")
    }
    return value.Value
}

func astraUnwrapOptionOr[T any](value astraOption[T], fallback T) T {
    if !value.Set {
        return fallback
    }
    return value.Value
}

func astraUnwrapResult[T any](value astraResult[T]) T {
    if value.Err != nil {
        panic(fmt.Sprint(value.Err))
    }
    return value.Value
}

func astraUnwrapResultOr[T any](value astraResult[T], fallback T) T {
    if value.Err != nil {
        return fallback
    }
    return value.Value
}

func astraPrint(value any) { fmt.Print(value) }

func astraPrintln(value any) { fmt.Println(value) }

func astraAssert(condition bool, message string) {
    if !condition {
        panic(message)
    }
}

func astraAbort(message string) {
    fmt.Println(message)
    os.Exit(1)
}

func astraParseInt(text string) (int32, error) {
    value, err := strconv.ParseInt(text, 10, 32)
    return int32(value), err
}

func astraReadLine() string {
    reader := bufio.NewReader(os.Stdin)
    line, _ := reader.ReadString('\n')
    return strings.TrimRight(line, "\r\n")
}

func astraReadInt() (int32, error) { return astraParseInt(astraReadLine()) }
"#;

/// Import block used by the embedded helper runtime.
const IMPORTS: &str =
    "import (\n    \"bufio\"\n    \"fmt\"\n    \"os\"\n    \"strconv\"\n    \"strings\"\n)\n\n";

/// Every package-level identifier declared by the embedded helper runtime.
/// User bindings that collide with one of these are mangled by [`local`] so a
/// source identifier can never shadow a helper (or be shadowed by it).
const HELPER_IDENTIFIERS: &[&str] = &[
    "astraOption",
    "astraResult",
    "astraRangeSpec",
    "astraTagNone",
    "astraTagSome",
    "astraTagErr",
    "astraTagOk",
    "astraSome",
    "astraNone",
    "astraOk",
    "astraErr",
    "astraRange",
    "astraTuple2",
    "astraTuple3",
    "astraPush",
    "astraInsert",
    "astraContains",
    "astraMapIndex",
    "astraMapGet",
    "astraSliceGet",
    "astraStrChars",
    "astraMapInsert",
    "astraUnwrapOption",
    "astraUnwrapOptionOr",
    "astraUnwrapResult",
    "astraUnwrapResultOr",
    "astraPrint",
    "astraPrintln",
    "astraAssert",
    "astraAbort",
    "astraParseInt",
    "astraReadLine",
    "astraReadInt",
];

/// Prefix used to mangle user names that collide with the helper namespace.
const USER_PREFIX: &str = "astraUser_";

fn is_helper_identifier(name: &str) -> bool {
    HELPER_IDENTIFIERS.contains(&name)
}

/// C keywords cannot be used as emitted C identifiers or parameter names.
fn is_c_keyword(name: &str) -> bool {
    matches!(
        name,
        "auto"
            | "break"
            | "case"
            | "char"
            | "const"
            | "continue"
            | "default"
            | "do"
            | "double"
            | "else"
            | "enum"
            | "extern"
            | "float"
            | "for"
            | "goto"
            | "if"
            | "inline"
            | "int"
            | "long"
            | "register"
            | "restrict"
            | "return"
            | "short"
            | "signed"
            | "sizeof"
            | "static"
            | "struct"
            | "switch"
            | "typedef"
            | "union"
            | "unsigned"
            | "void"
            | "volatile"
            | "while"
            | "_Bool"
            | "_Complex"
            | "_Imaginary"
    )
}

/// Go reserved words; a trailing underscore keeps sanitized names legal.
fn is_go_keyword(name: &str) -> bool {
    matches!(
        name,
        "break"
            | "default"
            | "func"
            | "interface"
            | "select"
            | "case"
            | "defer"
            | "go"
            | "map"
            | "struct"
            | "chan"
            | "else"
            | "goto"
            | "package"
            | "switch"
            | "const"
            | "fallthrough"
            | "if"
            | "range"
            | "type"
            | "continue"
            | "for"
            | "import"
            | "return"
            | "var"
    )
}

fn sanitize(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            out.push(ch);
        } else if ch.is_ascii() {
            out.push('_');
        } else {
            // Injective encoding: distinct Unicode identifiers must not
            // collapse to the same Go identifier.
            out.push_str(&format!("_u{:x}_", ch as u32));
        }
    }
    if out.is_empty() || out.as_bytes()[0].is_ascii_digit() {
        out.insert(0, '_');
    }
    out
}

/// Exported Go identifier (types, functions, struct fields, enum tags).
fn exported(name: &str) -> String {
    let mut out = sanitize(name);
    out.get_mut(0..1).map(|first| first.make_ascii_uppercase());
    out
}

/// Unexported Go identifier (locals, parameters, bindings).
///
/// Names from the helper runtime are reserved: a colliding user binding is
/// prefixed repeatedly until it is unambiguously outside that namespace.
fn local(name: &str) -> String {
    let sanitized = sanitize(name);
    let mut out = if is_go_keyword(&sanitized) {
        format!("{sanitized}_")
    } else {
        sanitized
    };
    // Exactly one prefix application is injective over the whole identifier
    // space: a user name that already starts with the prefix is pushed one
    // level deeper, so it cannot collide with a mangled helper name.
    if is_helper_identifier(&out) || out.starts_with(USER_PREFIX) {
        out = format!("{USER_PREFIX}{out}");
    }
    out
}

/// A C identifier is emitted verbatim for foreign symbols; anything that
/// cannot be spelled as a C identifier is rejected rather than mangled.
fn is_c_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == '_') {
        return false;
    }
    if !chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_') {
        return false;
    }
    !is_c_keyword(name)
}

/// C spelling of an FFI-safe Astra type. `None` means the type has no safe C
/// representation in this slice and must be rejected, never lowered to a
/// pointer placeholder.
fn c_type(ty: &Type) -> Option<&'static str> {
    match &ty.kind {
        TypeKind::Path(path) => {
            let name = path.segments.last().map(String::as_str).unwrap_or("");
            Some(match name {
                "i8" => "int8_t",
                "i16" => "int16_t",
                "i32" => "int32_t",
                "i64" => "int64_t",
                "u8" => "uint8_t",
                "u16" => "uint16_t",
                "u32" => "uint32_t",
                "u64" => "uint64_t",
                "usize" | "isize" => "intptr_t",
                "f32" => "float",
                "f64" => "double",
                "bool" => "bool",
                "char" => "int32_t",
                "Unit" | "unit" => "void",
                // str/bytes/arrays/maps/tuples and nominal types need explicit
                // marshalling; emitting `const char*` or `void*` would silently
                // misrepresent ownership, length, and layout.
                _ => return None,
            })
        }
        TypeKind::Unit => Some("void"),
        TypeKind::Array(_)
        | TypeKind::FixedArray(_, _)
        | TypeKind::Map(_, _)
        | TypeKind::Tuple(_)
        | TypeKind::Function { .. } => None,
    }
}

fn pad(indent: usize) -> String {
    "    ".repeat(indent)
}

/// Escapes a checked string literal for Go source.
fn string_literal(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c == '\u{7f}' => {
                out.push_str(&format!("\\x{:02x}", c as u32));
            }
            c if (c as u32) > 0xffff => {
                out.push_str(&format!("\\U{:08x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn char_literal(ch: char) -> String {
    match ch {
        '\\' => "'\\\\'".to_owned(),
        '\'' => "'\\\''".to_owned(),
        '\n' => "'\\n'".to_owned(),
        '\r' => "'\\r'".to_owned(),
        '\t' => "'\\t'".to_owned(),
        c if (c as u32) < 0x20 || c == '\u{7f}' => format!("'\\x{:02x}'", c as u32),
        c if (c as u32) > 0xffff => format!("'\\U{:08x}'", c as u32),
        other => format!("'{other}'"),
    }
}

/// Go spelling of an Astra primitive path name.
fn primitive_type(name: &str) -> Option<&'static str> {
    Some(match name {
        "i8" => "int8",
        "i16" => "int16",
        "i32" => "int32",
        "i64" => "int64",
        "u8" => "uint8",
        "u16" => "uint16",
        "u32" => "uint32",
        "u64" => "uint64",
        "usize" => "uint",
        "isize" => "int",
        "f32" => "float32",
        "f64" => "float64",
        "bool" => "bool",
        "char" => "rune",
        _ => return None,
    })
}

fn zero_value(go_type: &str) -> String {
    match go_type {
        "int" | "int8" | "int16" | "int32" | "int64" | "uint" | "uint8" | "uint16" | "uint32"
        | "uint64" | "uintptr" | "float32" | "float64" | "rune" => "0".to_owned(),
        "bool" => "false".to_owned(),
        "string" => "\"\"".to_owned(),
        "error" => "nil".to_owned(),
        t if t.starts_with("[]")
            || t.starts_with("map[")
            || t.starts_with("astraOption[")
            || t.starts_with("astraResult[")
            || t == "interface{}"
            || t == "any" =>
        {
            "nil".to_owned()
        }
        other => format!("{other}{{}}"),
    }
}

/// Converts a declared AST type to the semantic representation so declared
/// locals and parameters drive helper selection even when no checker
/// annotation is attached to a particular expression.
fn ast_sem_type(ty: &Type) -> astra_core::types::Type {
    use astra_core::types::Type as Sem;
    match &ty.kind {
        TypeKind::Path(path) => {
            let name = path.segments.last().map(String::as_str).unwrap_or("");
            let args: Vec<Sem> = path.arguments.iter().map(ast_sem_type).collect();
            match name {
                "i8" => Sem::I8,
                "i16" => Sem::I16,
                "i32" => Sem::I32,
                "i64" => Sem::I64,
                "u8" => Sem::U8,
                "u16" => Sem::U16,
                "u32" => Sem::U32,
                "u64" => Sem::U64,
                "usize" => Sem::Usize,
                "isize" => Sem::Isize,
                "f32" => Sem::F32,
                "f64" => Sem::F64,
                "bool" => Sem::Bool,
                "char" => Sem::Char,
                "str" => Sem::Str,
                "bytes" => Sem::Bytes,
                "Unit" | "unit" => Sem::Unit,
                "Option" => Sem::Option(Box::new(args.into_iter().next().unwrap_or(Sem::Unknown))),
                "Result" => {
                    let mut iter = args.into_iter();
                    Sem::Result(
                        Box::new(iter.next().unwrap_or(Sem::Unknown)),
                        Box::new(iter.next().unwrap_or(Sem::Unknown)),
                    )
                }
                _ => Sem::Named(name.to_owned(), args),
            }
        }
        TypeKind::Array(inner) => Sem::Array(Box::new(ast_sem_type(inner))),
        TypeKind::FixedArray(inner, length) => Sem::FixedArray(
            Box::new(ast_sem_type(inner)),
            length.parse::<usize>().unwrap_or(0),
        ),
        TypeKind::Map(key, value) => {
            Sem::Map(Box::new(ast_sem_type(key)), Box::new(ast_sem_type(value)))
        }
        TypeKind::Tuple(elements) => Sem::Tuple(elements.iter().map(ast_sem_type).collect()),
        TypeKind::Function {
            parameters,
            return_type,
            error_set,
        } => Sem::Function(astra_core::types::FunctionType {
            type_parameters: Vec::new(),
            parameters: parameters.iter().map(ast_sem_type).collect(),
            return_type: Box::new(
                return_type
                    .as_ref()
                    .map(|ty| ast_sem_type(ty))
                    .unwrap_or(Sem::Unit),
            ),
            errors: error_set
                .iter()
                .map(|path| {
                    Sem::Named(
                        path.segments.last().cloned().unwrap_or_default(),
                        Vec::new(),
                    )
                })
                .collect(),
        }),
        TypeKind::Unit => Sem::Unit,
    }
}

fn module_stem(name: &str) -> String {
    let last = name.rsplit('.').next().unwrap_or("astra_module");
    let mut out = sanitize(last);
    if out == "_" {
        out = "astra_module".to_owned();
    }
    out
}

fn element_type(ty: &astra_core::types::Type) -> astra_core::types::Type {
    use astra_core::types::Type as Sem;
    match ty {
        Sem::Array(inner) | Sem::Slice(inner) | Sem::FixedArray(inner, _) | Sem::Range(inner) => {
            (**inner).clone()
        }
        Sem::Map(key, _) => (**key).clone(),
        Sem::Str => Sem::Str,
        Sem::Bytes => Sem::U8,
        _ => Sem::Unknown,
    }
}

#[allow(clippy::too_many_arguments)]
fn collect_bindings(
    items: &[Item],
    annotations: &HashMap<(usize, usize), astra_core::types::Type>,
    type_names: &mut BTreeSet<String>,
    enum_names: &mut BTreeSet<String>,
    foreign_modules: &mut BTreeSet<String>,
    foreign_functions: &mut BTreeSet<(String, String)>,
    foreign_symbols: &mut std::collections::HashMap<(String, String), String>,
    function_names: &mut BTreeSet<String>,
    fallible_functions: &mut BTreeSet<String>,
    fallible_foreign: &mut BTreeSet<(String, String)>,
    user_identifiers: &mut BTreeSet<String>,
    variable_types: &mut std::collections::HashMap<String, astra_core::types::Type>,
    expected_types: &mut HashMap<(usize, usize), astra_core::types::Type>,
) {
    for item in items {
        match &item.kind {
            ItemKind::Struct(decl) => {
                type_names.insert(decl.name.clone());
                user_identifiers.insert(local(&decl.name));
            }
            ItemKind::Enum(decl) => {
                type_names.insert(decl.name.clone());
                enum_names.insert(decl.name.clone());
                user_identifiers.insert(local(&decl.name));
            }
            ItemKind::TypeAlias(decl) => {
                type_names.insert(decl.name.clone());
                user_identifiers.insert(local(&decl.name));
            }
            ItemKind::Constant(decl) => {
                user_identifiers.insert(local(&decl.name));
                collect_expr_bindings(&decl.value, annotations, user_identifiers);
            }
            ItemKind::Function(decl) => {
                function_names.insert(decl.name.clone());
                user_identifiers.insert(local(&decl.name));
                if !decl.error_set.is_empty() {
                    fallible_functions.insert(decl.name.clone());
                }
                for parameter in &decl.parameters {
                    user_identifiers.insert(local(&parameter.name));
                    variable_types.insert(parameter.name.clone(), ast_sem_type(&parameter.ty));
                }
                for statement in &decl.body.statements {
                    collect_stmt_bindings(
                        statement,
                        annotations,
                        user_identifiers,
                        variable_types,
                        expected_types,
                    );
                }
            }
            ItemKind::ForeignModule(decl) => {
                foreign_modules.insert(decl.name.clone());
                for function in &decl.functions {
                    let key = (decl.name.clone(), function.name.clone());
                    foreign_functions.insert(key.clone());
                    foreign_symbols.insert(key.clone(), function.name.clone());
                    if !function.error_set.is_empty() {
                        fallible_foreign.insert(key);
                    }
                }
            }
            ItemKind::ScopedItems(scoped) => collect_bindings(
                &scoped.items,
                annotations,
                type_names,
                enum_names,
                foreign_modules,
                foreign_functions,
                foreign_symbols,
                function_names,
                fallible_functions,
                fallible_foreign,
                user_identifiers,
                variable_types,
                expected_types,
            ),
            _ => {}
        }
    }
}

fn collect_stmt_bindings(
    statement: &Stmt,
    annotations: &HashMap<(usize, usize), astra_core::types::Type>,
    user_identifiers: &mut BTreeSet<String>,
    variable_types: &mut std::collections::HashMap<String, astra_core::types::Type>,
    expected_types: &mut HashMap<(usize, usize), astra_core::types::Type>,
) {
    match &statement.kind {
        StmtKind::Let {
            name, ty, value, ..
        } => {
            user_identifiers.insert(local(name));
            let sem = ty
                .as_ref()
                .map(ast_sem_type)
                .or_else(|| {
                    annotations
                        .get(&(value.span.start, value.span.end))
                        .cloned()
                })
                .or_else(|| infer_literal_sem(value));
            if let Some(sem) = sem {
                variable_types.insert(name.clone(), sem);
            }
            if let Some(expected) = ty.as_ref().map(ast_sem_type) {
                expected_types.insert((value.span.start, value.span.end), expected);
            }
            collect_expr_bindings(value, annotations, user_identifiers);
        }
        StmtKind::Return { value } => {
            if let Some(value) = value {
                collect_expr_bindings(value, annotations, user_identifiers);
            }
        }
        StmtKind::Defer(inner) => {
            collect_stmt_bindings(
                inner,
                annotations,
                user_identifiers,
                variable_types,
                expected_types,
            );
        }
        StmtKind::While { condition, body } => {
            collect_expr_bindings(condition, annotations, user_identifiers);
            for statement in &body.statements {
                collect_stmt_bindings(
                    statement,
                    annotations,
                    user_identifiers,
                    variable_types,
                    expected_types,
                );
            }
        }
        StmtKind::For {
            binding,
            iterable,
            body,
        } => {
            user_identifiers.insert(local(binding));
            let element = annotations
                .get(&(iterable.span.start, iterable.span.end))
                .map(element_type)
                .or_else(|| infer_literal_sem(iterable).map(|ty| element_type(&ty)));
            if let Some(element) = element {
                variable_types.insert(binding.clone(), element);
            }
            collect_expr_bindings(iterable, annotations, user_identifiers);
            for statement in &body.statements {
                collect_stmt_bindings(
                    statement,
                    annotations,
                    user_identifiers,
                    variable_types,
                    expected_types,
                );
            }
        }
        StmtKind::Expr(expression) => {
            collect_expr_bindings(expression, annotations, user_identifiers);
        }
        StmtKind::Scoped(scoped) => {
            for statement in &scoped.statements {
                collect_stmt_bindings(
                    statement,
                    annotations,
                    user_identifiers,
                    variable_types,
                    expected_types,
                );
            }
        }
        StmtKind::Break | StmtKind::Continue => {}
    }
}

fn infer_literal_sem(expression: &Expr) -> Option<astra_core::types::Type> {
    use astra_core::types::Type as Sem;
    match &expression.kind {
        ExprKind::Literal(Literal::String(_)) => Some(Sem::Str),
        ExprKind::Literal(Literal::Bytes(_)) => Some(Sem::Bytes),
        ExprKind::Literal(Literal::Bool(_)) => Some(Sem::Bool),
        ExprKind::Literal(Literal::Integer(_)) => Some(Sem::I32),
        ExprKind::Literal(Literal::Float(_)) => Some(Sem::F64),
        ExprKind::Literal(Literal::Character(_)) => Some(Sem::Char),
        ExprKind::Literal(Literal::Unit) => Some(Sem::Unit),
        ExprKind::Array(elements) => Some(Sem::Array(Box::new(
            elements
                .first()
                .and_then(infer_literal_sem)
                .unwrap_or(Sem::Unknown),
        ))),
        ExprKind::Map(entries) => Some(Sem::Map(
            Box::new(
                entries
                    .first()
                    .and_then(|entry| infer_literal_sem(&entry.key))
                    .unwrap_or(Sem::Unknown),
            ),
            Box::new(
                entries
                    .first()
                    .and_then(|entry| infer_literal_sem(&entry.value))
                    .unwrap_or(Sem::Unknown),
            ),
        )),
        ExprKind::Tuple(elements) => Some(Sem::Tuple(
            elements
                .iter()
                .map(|element| infer_literal_sem(element).unwrap_or(Sem::Unknown))
                .collect(),
        )),
        _ => None,
    }
}

fn collect_expr_bindings(
    expression: &Expr,
    annotations: &HashMap<(usize, usize), astra_core::types::Type>,
    user_identifiers: &mut BTreeSet<String>,
) {
    match &expression.kind {
        ExprKind::Unary { operand, .. } | ExprKind::Propagate(operand) => {
            collect_expr_bindings(operand, annotations, user_identifiers);
        }
        ExprKind::Binary { left, right, .. }
        | ExprKind::Assign {
            target: left,
            value: right,
        } => {
            collect_expr_bindings(left, annotations, user_identifiers);
            collect_expr_bindings(right, annotations, user_identifiers);
        }
        ExprKind::Call { callee, arguments } => {
            collect_expr_bindings(callee, annotations, user_identifiers);
            for argument in arguments {
                collect_expr_bindings(argument, annotations, user_identifiers);
            }
        }
        ExprKind::Index { target, index } => {
            collect_expr_bindings(target, annotations, user_identifiers);
            collect_expr_bindings(index, annotations, user_identifiers);
        }
        ExprKind::Member { target, .. } | ExprKind::TypeArguments { target, .. } => {
            collect_expr_bindings(target, annotations, user_identifiers);
        }
        ExprKind::Range { start, end, .. } => {
            collect_expr_bindings(start, annotations, user_identifiers);
            collect_expr_bindings(end, annotations, user_identifiers);
        }
        ExprKind::Array(elements) | ExprKind::Tuple(elements) => {
            for element in elements {
                collect_expr_bindings(element, annotations, user_identifiers);
            }
        }
        ExprKind::Map(entries) => {
            for entry in entries {
                collect_expr_bindings(&entry.key, annotations, user_identifiers);
                collect_expr_bindings(&entry.value, annotations, user_identifiers);
            }
        }
        ExprKind::StructInit { fields, .. } => {
            for field in fields {
                collect_expr_bindings(&field.value, annotations, user_identifiers);
            }
        }
        ExprKind::Block(block) => {
            for statement in &block.statements {
                // Pattern bindings inside nested blocks are collected through
                // their match expressions; no extra binding form is needed.
                if let StmtKind::Expr(expression) = &statement.kind {
                    collect_expr_bindings(expression, annotations, user_identifiers);
                }
            }
        }
        ExprKind::If {
            condition,
            then_branch,
            else_branch,
        } => {
            collect_expr_bindings(condition, annotations, user_identifiers);
            for statement in &then_branch.statements {
                if let StmtKind::Expr(expression) = &statement.kind {
                    collect_expr_bindings(expression, annotations, user_identifiers);
                }
            }
            match else_branch {
                Some(ElseBranch::Block(block)) => {
                    for statement in &block.statements {
                        if let StmtKind::Expr(expression) = &statement.kind {
                            collect_expr_bindings(expression, annotations, user_identifiers);
                        }
                    }
                }
                Some(ElseBranch::If(nested)) => {
                    collect_expr_bindings(nested, annotations, user_identifiers);
                }
                None => {}
            }
        }
        ExprKind::Match { value, arms } => {
            collect_expr_bindings(value, annotations, user_identifiers);
            for arm in arms {
                collect_pattern_bindings(&arm.pattern, user_identifiers);
                match &arm.body {
                    MatchArmBody::Expr(expression) => {
                        collect_expr_bindings(expression, annotations, user_identifiers);
                    }
                    MatchArmBody::Block(block) => {
                        for statement in &block.statements {
                            if let StmtKind::Expr(expression) = &statement.kind {
                                collect_expr_bindings(expression, annotations, user_identifiers);
                            }
                        }
                    }
                }
            }
        }
        ExprKind::Spawn { body } => {
            for statement in &body.statements {
                if let StmtKind::Expr(expression) = &statement.kind {
                    collect_expr_bindings(expression, annotations, user_identifiers);
                }
            }
        }
        ExprKind::Fail { arguments, .. } => match arguments {
            FailArguments::Tuple(values) => {
                for value in values {
                    collect_expr_bindings(value, annotations, user_identifiers);
                }
            }
            FailArguments::Struct(fields) => {
                for field in fields {
                    collect_expr_bindings(&field.value, annotations, user_identifiers);
                }
            }
        },
        ExprKind::Panic { message } | ExprKind::Abort { message } => {
            collect_expr_bindings(message, annotations, user_identifiers);
        }
        ExprKind::Literal(_) | ExprKind::Identifier(_) => {}
    }
}

fn collect_pattern_bindings(pattern: &Pattern, user_identifiers: &mut BTreeSet<String>) {
    match &pattern.kind {
        PatternKind::Identifier(name) => {
            user_identifiers.insert(local(name));
        }
        PatternKind::Tuple(patterns) => {
            for pattern in patterns {
                collect_pattern_bindings(pattern, user_identifiers);
            }
        }
        PatternKind::Constructor { arguments, .. } => {
            for pattern in arguments {
                collect_pattern_bindings(pattern, user_identifiers);
            }
        }
        PatternKind::Variant { arguments, .. } => {
            if let Some(arguments) = arguments {
                for pattern in arguments {
                    collect_pattern_bindings(pattern, user_identifiers);
                }
            }
        }
        PatternKind::Wildcard | PatternKind::Literal(_) => {}
    }
}

struct Emitter<'a> {
    module: &'a GoModule,
    /// Expression span to checked semantic type.
    annotations: HashMap<(usize, usize), astra_core::types::Type>,
    type_names: BTreeSet<String>,
    enum_names: BTreeSet<String>,
    foreign_modules: BTreeSet<String>,
    /// Qualified foreign functions that were declared and may be called.
    foreign_functions: BTreeSet<(String, String)>,
    /// C symbol for each declared foreign function, spelled verbatim.
    foreign_symbols: std::collections::HashMap<(String, String), String>,
    function_names: BTreeSet<String>,
    /// Functions whose declared error effect cannot yet be lowered.
    fallible_functions: BTreeSet<String>,
    fallible_foreign: BTreeSet<(String, String)>,
    /// Rendered user bindings, used to keep generated temporaries hygienic.
    user_identifiers: BTreeSet<String>,
    /// Best-effort type environment for helper selection (maps vs slices).
    variable_types: std::collections::HashMap<String, astra_core::types::Type>,
    /// Declared type expected at a value span, used to instantiate empty or
    /// partially inferred `None`/`Err` constructors.
    expected_types: HashMap<(usize, usize), astra_core::types::Type>,
    /// Sorted cgo declarations; a `BTreeSet` keeps emission deterministic.
    cgo_declarations: BTreeSet<String>,
    rejects: Vec<BackendError>,
    main_return: Option<String>,
    in_error_fn: bool,
    /// Go type of the value part of the enclosing fallible function's return,
    /// i.e. the `T` in `(T, error)`. `None` for a unit-returning fallible
    /// function, whose Go signature is just `error`.
    error_fn_ok: Option<String>,
    /// Statements that must precede the expression currently being rendered.
    /// `Propagate` lowers to a multi-value destructure plus an early return,
    /// neither of which fits inside a Go expression, so it is hoisted here and
    /// flushed by `block()` before the statement that needs it.
    pending: String,
    /// True while rendering the operand of a `Propagate`, the only position
    /// where a fallible call's `(T, error)` pair may be destructured.
    in_propagate: bool,
    temporaries: usize,
}

impl<'a> Emitter<'a> {
    fn new(module: &'a GoModule) -> Self {
        let mut annotations = HashMap::new();
        for annotation in &module.annotations {
            annotations.insert(
                (annotation.span.start, annotation.span.end),
                annotation.ty.clone(),
            );
        }
        let mut type_names = BTreeSet::new();
        let mut enum_names = BTreeSet::new();
        let mut foreign_modules = BTreeSet::new();
        let mut foreign_functions = BTreeSet::new();
        let mut foreign_symbols = std::collections::HashMap::new();
        let mut function_names = BTreeSet::new();
        let mut fallible_functions = BTreeSet::new();
        let mut fallible_foreign = BTreeSet::new();
        let mut user_identifiers = BTreeSet::new();
        let mut variable_types = std::collections::HashMap::new();
        let mut expected_types = HashMap::new();
        collect_bindings(
            &module.ast.items,
            &annotations,
            &mut type_names,
            &mut enum_names,
            &mut foreign_modules,
            &mut foreign_functions,
            &mut foreign_symbols,
            &mut function_names,
            &mut fallible_functions,
            &mut fallible_foreign,
            &mut user_identifiers,
            &mut variable_types,
            &mut expected_types,
        );
        Self {
            module,
            annotations,
            type_names,
            enum_names,
            foreign_modules,
            foreign_functions,
            foreign_symbols,
            function_names,
            fallible_functions,
            fallible_foreign,
            user_identifiers,
            variable_types,
            expected_types,
            cgo_declarations: BTreeSet::new(),
            rejects: Vec::new(),
            main_return: None,
            in_error_fn: false,
            error_fn_ok: None,
            pending: String::new(),
            in_propagate: false,
            temporaries: 0,
        }
    }

    fn reject(&mut self, code: &'static str, message: impl Into<String>) -> String {
        self.rejects.push(BackendError::new(code, message.into()));
        "nil".to_owned()
    }

    /// Only 2- and 3-tuples have generated helpers in this slice.
    fn check_tuple_arity(&mut self, arity: usize) {
        if !(2..=3).contains(&arity) {
            self.reject(
                "NS8001",
                format!("tuple arity {arity} is not supported by the Go backend first slice"),
            );
        }
    }

    fn fresh(&mut self) -> String {
        loop {
            self.temporaries += 1;
            let candidate = format!("__astra_tmp_{}", self.temporaries);
            if !self.user_identifiers.contains(&candidate) {
                return candidate;
            }
        }
    }

    fn type_of(&self, expression: &Expr) -> Option<astra_core::types::Type> {
        self.annotations
            .get(&(expression.span.start, expression.span.end))
            .cloned()
    }

    fn expr_sem_type(&mut self, expression: &Expr) -> Option<astra_core::types::Type> {
        if let Some(ty) = self.type_of(expression) {
            return Some(ty);
        }
        if let Some(ty) = infer_literal_sem(expression) {
            return Some(ty);
        }
        if let ExprKind::Identifier(name) = &expression.kind {
            return self.variable_types.get(name).cloned();
        }
        None
    }

    /// A checked annotation that cannot be represented is rejected rather than
    /// silently degraded to `interface{}`. Constructors use the lenient variant
    /// below because a `None`/`Err` annotation legitimately carries `Unknown`
    /// for the constructor's uninferred slot.
    fn annotation_type(&mut self, expression: &Expr) -> Option<String> {
        use astra_core::types::Type as Sem;
        match self.type_of(expression) {
            None => None,
            Some(ty @ (Sem::Unknown | Sem::Error | Sem::Function(_))) => {
                self.reject(
                    "NS8001",
                    format!("semantic type '{ty}' has no Go representation"),
                );
                None
            }
            Some(ty) => Some(self.semantic_type(&ty)),
        }
    }

    fn constructor_type(&mut self, expression: &Expr) -> String {
        use astra_core::types::Type as Sem;
        let key = (expression.span.start, expression.span.end);
        // `None` is annotated as `Option<Unknown>` and `Err` as
        // `Result<Never, E>`; the declared type of the binding supplies the
        // concrete payload type the constructor needs.
        let expected = self.expected_types.get(&key).cloned();
        let annotated = self.type_of(expression);
        match (expected, annotated) {
            (Some(Sem::Option(inner)), _) | (None, Some(Sem::Option(inner))) => {
                self.lenient_semantic_type(&inner)
            }
            (Some(Sem::Result(ok, _)), _) | (None, Some(Sem::Result(ok, _))) => {
                self.lenient_semantic_type(&ok)
            }
            _ => "interface{}".to_owned(),
        }
    }

    fn lenient_semantic_type(&mut self, ty: &astra_core::types::Type) -> String {
        use astra_core::types::Type as Sem;
        match ty {
            Sem::Unknown | Sem::Error | Sem::Function(_) => "interface{}".to_owned(),
            _ => self.semantic_type(ty),
        }
    }

    /// Maps a source AST type to Go.
    fn go_type(&mut self, ty: &Type) -> String {
        match &ty.kind {
            TypeKind::Path(path) => self.path_type(path),
            TypeKind::Array(inner) => format!("[]{}", self.go_type(inner)),
            TypeKind::FixedArray(inner, length) => {
                format!("[{}]{}", length, self.go_type(inner))
            }
            TypeKind::Map(key, value) => {
                format!("map[{}]{}", self.go_type(key), self.go_type(value))
            }
            TypeKind::Tuple(elements) => {
                self.check_tuple_arity(elements.len());
                let fields: Vec<String> = elements
                    .iter()
                    .enumerate()
                    .map(|(index, element)| format!("F{} {}", index, self.go_type(element)))
                    .collect();
                format!("struct {{ {} }}", fields.join("; "))
            }
            TypeKind::Function { .. } => self.reject(
                "NS8001",
                "function types are not supported by the Go backend first slice",
            ),
            TypeKind::Unit => "struct{}".to_owned(),
        }
    }

    fn path_type(&mut self, path: &TypePath) -> String {
        let name = path.segments.last().map(String::as_str).unwrap_or("");
        if let Some(primitive) = primitive_type(name) {
            return primitive.to_owned();
        }
        match name {
            "str" => return "string".to_owned(),
            "bytes" => return "[]byte".to_owned(),
            "Task" | "Channel" | "Ptr" | "Region" => {
                return self.reject(
                    "NS8001",
                    format!("type '{name}' is not supported by the Go backend first slice"),
                );
            }
            "Option" if path.arguments.len() == 1 => {
                return format!("astraOption[{}]", self.go_type(&path.arguments[0]));
            }
            "Result" if path.arguments.len() == 1 || path.arguments.len() == 2 => {
                return format!("astraResult[{}]", self.go_type(&path.arguments[0]));
            }
            "ParseIntError" | "OverflowError" | "SliceError" | "ChannelError" | "TaskError" => {
                return "error".to_owned();
            }
            _ => {}
        }
        if path.arguments.is_empty() {
            exported(name)
        } else {
            let args: Vec<String> = path.arguments.iter().map(|t| self.go_type(t)).collect();
            format!("{}[{}]", exported(name), args.join(", "))
        }
    }

    /// Maps a checked semantic type (from annotations) to Go.
    fn semantic_type(&mut self, ty: &astra_core::types::Type) -> String {
        use astra_core::types::Type as Sem;
        match ty {
            Sem::I8 => "int8".into(),
            Sem::I16 => "int16".into(),
            Sem::I32 => "int32".into(),
            Sem::I64 => "int64".into(),
            Sem::U8 => "uint8".into(),
            Sem::U16 => "uint16".into(),
            Sem::U32 => "uint32".into(),
            Sem::U64 => "uint64".into(),
            Sem::Usize => "uint".into(),
            Sem::Isize => "int".into(),
            Sem::F32 => "float32".into(),
            Sem::F64 => "float64".into(),
            Sem::Bool => "bool".into(),
            Sem::Char => "rune".into(),
            Sem::Str => "string".into(),
            Sem::Bytes => "[]byte".into(),
            Sem::Unit | Sem::Never => "struct{}".into(),
            Sem::Option(inner) => format!("astraOption[{}]", self.semantic_type(inner)),
            Sem::Result(ok, _) => format!("astraResult[{}]", self.semantic_type(ok)),
            Sem::Array(inner) | Sem::Slice(inner) => {
                format!("[]{}", self.semantic_type(inner))
            }
            Sem::FixedArray(inner, length) => {
                format!("[{length}]{}", self.semantic_type(inner))
            }
            Sem::Range(_) => "astraRangeSpec".into(),
            Sem::Map(key, value) => format!(
                "map[{}]{}",
                self.semantic_type(key),
                self.semantic_type(value)
            ),
            Sem::Tuple(elements) => {
                self.check_tuple_arity(elements.len());
                let fields: Vec<String> = elements
                    .iter()
                    .enumerate()
                    .map(|(index, element)| format!("F{} {}", index, self.semantic_type(element)))
                    .collect();
                format!("struct {{ {} }}", fields.join("; "))
            }
            Sem::Named(name, args) => {
                if name.ends_with("Error") {
                    return "error".to_owned();
                }
                if args.is_empty() {
                    exported(name)
                } else {
                    let rendered: Vec<String> =
                        args.iter().map(|t| self.semantic_type(t)).collect();
                    format!("{}[{}]", exported(name), rendered.join(", "))
                }
            }
            Sem::Generic(name) => exported(name),
            Sem::Function(_) | Sem::Error | Sem::Unknown => self.reject(
                "NS8001",
                format!("semantic type '{ty}' has no Go representation"),
            ),
        }
    }

    /// Error-effect functions return `(T, error)` (or just `error` for a unit
    /// return). Astra allows one error type per effect in this slice.
    fn function_return(&mut self, return_type: &Option<Type>, error_set: &[TypePath]) -> String {
        let base = return_type
            .as_ref()
            .map(|ty| self.go_type(ty))
            .unwrap_or_else(|| "struct{}".to_owned());
        match error_set.len() {
            0 => base,
            1 if return_type.is_some() => format!("({base}, error)"),
            1 => "error".to_owned(),
            _ => self.reject(
                "NS8001",
                "multiple error effects are not supported by the Go backend first slice",
            ),
        }
    }

    fn literal(&self, literal: &Literal) -> String {
        match literal {
            Literal::Integer(text) => astra_core::literal::integer_suffix(text).0.to_owned(),
            Literal::Float(text) => astra_core::literal::float_suffix(text).0.to_owned(),
            Literal::String(text) => string_literal(text),
            Literal::Bytes(bytes) => format!(
                "[]byte{{{}}}",
                bytes
                    .iter()
                    .map(|byte| byte.to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Literal::Character(ch) => char_literal(*ch),
            Literal::Bool(value) => value.to_string(),
            Literal::Unit => "struct{}{}".to_owned(),
        }
    }

    fn is_enum_variant<'b>(&self, expr: &'b Expr) -> Option<(&'b str, &'b str)> {
        if let ExprKind::Member { target, member } = &expr.kind {
            if let ExprKind::Identifier(name) = &target.kind {
                if self.enum_names.contains(name) {
                    return Some((name.as_str(), member.as_str()));
                }
            }
        }
        None
    }

    fn is_foreign_module<'b>(&self, expr: &'b Expr) -> Option<&'b str> {
        if let ExprKind::Identifier(name) = &expr.kind {
            if self.foreign_modules.contains(name) {
                return Some(name.as_str());
            }
        }
        None
    }

    fn match_expr(&mut self, value: &Expr, arms: &[MatchArm], whole: &Expr) -> String {
        let return_type = self
            .annotation_type(whole)
            .unwrap_or_else(|| "interface{}".to_owned());
        let fallback = zero_value(&return_type);
        let subject = self.fresh();
        let rendered_value = self.expression(value);
        // The discriminant differs per scrutinee shape: enums carry a `Tag`
        // int, `Option` a `Set` bool, and `Result` a nil-checked `Err`. A
        // single tag switch only fits the first case, so emit an if/else chain
        // whose condition is chosen from the scrutinee's semantic type.
        let subject_ty = self.expr_sem_type(value);
        let mut lines = vec![
            format!("func() {return_type} {{"),
            format!("    {subject} := {rendered_value}"),
        ];
        let mut open = false;
        let mut has_else = false;
        for arm in arms {
            let condition = self.match_condition(&arm.pattern, &subject, subject_ty.as_ref());
            match condition {
                Some(condition) => {
                    // Go's semicolon insertion forbids a newline between the
                    // closing `}` of one arm and the next `else`, so the brace
                    // that closes the previous arm is folded into this line.
                    lines.push(if open {
                        format!("    }} else if {condition} {{")
                    } else {
                        format!("    if {condition} {{")
                    });
                }
                // A wildcard, a bare binding, or a non-discriminating pattern
                // is the catch-all arm; it must be last and it closes the
                // chain rather than opening another branch.
                None => {
                    lines.push(if open {
                        "    } else {".to_owned()
                    } else {
                        // A leading catch-all arm needs no `if`: open a bare
                        // block so every arm still has a `return`.
                        "    {".to_owned()
                    });
                    has_else = true;
                }
            }
            let bindings = self.match_bindings(&arm.pattern, &subject, 2);
            if !bindings.is_empty() {
                lines.push(bindings);
            }
            let body = match &arm.body {
                MatchArmBody::Expr(expression) => {
                    let rendered = self.expression(expression);
                    // A `println(...)` arm produces no value: emit it as a
                    // statement and return the zero value so the wrapper still
                    // type-checks.
                    if matches!(
                        self.expr_sem_type(expression),
                        Some(astra_core::types::Type::Unit)
                    ) {
                        format!("        {rendered}\n        return {fallback}")
                    } else {
                        format!("        return {rendered}")
                    }
                }
                // A block arm ending in a unit-valued (or non-expression)
                // statement runs for effect, then returns the zero value.
                MatchArmBody::Block(block) => {
                    if self.block_ends_in_unit(block) {
                        let mut rendered = self.block_statements(block, 2);
                        rendered.push_str(&format!("{}return {fallback}\n", pad(3)));
                        rendered.trim_end_matches('\n').to_owned()
                    } else {
                        self.block_value(block, 2)
                    }
                }
            };
            lines.push(body);
            if has_else {
                // The catch-all arm is terminal: close it and stop.
                lines.push("    }".to_owned());
                break;
            }
            open = true;
        }
        if !has_else {
            // No arm matched: the wrapper must still return something. Fold the
            // final `}` into this line for the same semicolon-insertion reason.
            lines.push(format!("    }} else {{\n        return {fallback}\n    }}"));
        }
        lines.push("}()".to_owned());
        lines.join("\n")
    }

    /// The guard condition for one match arm, or `None` when the arm is the
    /// catch-all. `subject` is the Go name holding the scrutinee value.
    fn match_condition(
        &self,
        pattern: &Pattern,
        subject: &str,
        subject_ty: Option<&astra_core::types::Type>,
    ) -> Option<String> {
        use astra_core::types::Type as Sem;
        match &pattern.kind {
            // Wildcards and bare bindings do not discriminate.
            PatternKind::Wildcard | PatternKind::Identifier(_) => None,
            PatternKind::Literal(literal) => {
                Some(format!("{subject} == {}", self.literal(literal)))
            }
            PatternKind::Tuple(_) => {
                // Go has no structural comparison for slices/structs that are
                // not comparable; reject rather than emit a broken condition.
                None
            }
            PatternKind::Constructor { path, arguments: _ } => {
                let name = path.segments.last().map(String::as_str).unwrap_or("");
                let is_option = matches!(subject_ty, Some(Sem::Option(_)));
                let is_result = matches!(subject_ty, Some(Sem::Result(_, _)));
                match name {
                    "Some" if is_option => Some(format!("{subject}.Set")),
                    "None" if is_option => Some(format!("!{subject}.Set")),
                    "Ok" if is_result => Some(format!("{subject}.Err == nil")),
                    "Err" if is_result => Some(format!("{subject}.Err != nil")),
                    _ => Some(format!("{subject}.Tag == astraTag{}", exported(name))),
                }
            }
            PatternKind::Variant { path, variant, .. } => {
                let owner = path.segments.last().map(String::as_str).unwrap_or("");
                Some(format!("{subject}.Tag == {owner}Tag{}", exported(variant)))
            }
        }
    }

    /// Bindings introduced by a constructor arm, matched to the field that
    /// actually holds the payload for the scrutinee's shape.
    fn match_bindings(&self, pattern: &Pattern, subject: &str, indent: usize) -> String {
        // `Variant` carries `Option<Vec<Pattern>>` (payload variants only),
        // while `Constructor` carries `Vec<Pattern>` directly.
        let arguments: &[Pattern] = match &pattern.kind {
            PatternKind::Variant { arguments, .. } => match arguments {
                Some(arguments) => arguments,
                None => return String::new(),
            },
            PatternKind::Constructor { arguments, .. } => arguments,
            _ => return String::new(),
        };
        // `Ok` payloads live in `.Value`, `Err` payloads in `.Err`; `Option`
        // payloads live in `.Value`; enum payloads are wrapped in the single
        // `Value interface{}` field.
        let err_arm = matches!(&pattern.kind, PatternKind::Constructor { path, .. }
            if path.segments.last().map(String::as_str) == Some("Err"));
        let multi = arguments.len() > 1;
        let field = |index: usize| -> String {
            if err_arm {
                "Err".to_owned()
            } else if multi {
                format!("Value.F{index}")
            } else {
                "Value".to_owned()
            }
        };
        let mut out = String::new();
        for (index, pattern) in arguments.iter().enumerate() {
            if let PatternKind::Identifier(name) = &pattern.kind {
                out.push_str(&format!(
                    "{}{} := {}.{}\n",
                    pad(indent + 1),
                    local(name),
                    subject,
                    field(index)
                ));
            }
        }
        out.pop();
        out
    }

    /// Renders an expression in value position. Go has no `if`/block
    /// expressions, so those are lowered to an immediately-invoked function.
    fn expression(&mut self, expression: &Expr) -> String {
        self.expr(expression, true)
    }

    /// Renders an expression used as a Go statement. `if` and block forms stay
    /// real Go statements here so `return`/`break`/`continue` still bind to the
    /// enclosing function and loop.
    fn statement_expression(&mut self, expression: &Expr) -> String {
        self.expr(expression, false)
    }

    fn expr(&mut self, expression: &Expr, value: bool) -> String {
        use astra_core::types::Type as Sem;
        match &expression.kind {
            ExprKind::If { .. } if value => self.if_value(expression, 1),
            ExprKind::Block(block) if value => {
                let return_type = self
                    .annotation_type(expression)
                    .unwrap_or_else(|| "interface{}".to_owned());
                let body = self.block_value(block, 1);
                let fallback = zero_value(&return_type);
                format!("func() {return_type} {{\n{body}\n    return {fallback}\n}}()")
            }
            ExprKind::If {
                condition,
                then_branch,
                else_branch,
            } => self.if_statement(condition, then_branch, else_branch),
            ExprKind::Block(block) => self.block(block, 0),
            ExprKind::Literal(literal) => self.literal(literal),
            ExprKind::Identifier(name) => match name.as_str() {
                "None" => format!("astraNone[{}]()", self.constructor_type(expression)),
                _ => local(name),
            },
            ExprKind::Unary { operator, operand } => {
                let operand = self.expression(operand);
                match operator {
                    UnaryOp::Negate => format!("-({operand})"),
                    UnaryOp::Not => format!("!({operand})"),
                }
            }
            ExprKind::Binary {
                operator,
                left,
                right,
            } => {
                let lhs = self.expression(left);
                let rhs = self.expression(right);
                // Fixed-width Go integers already wrap, matching the only
                // integer policy this slice accepts.
                let symbol = match operator {
                    BinaryOp::Add | BinaryOp::AddWrap => "+",
                    BinaryOp::Subtract | BinaryOp::SubtractWrap => "-",
                    BinaryOp::Multiply | BinaryOp::MultiplyWrap => "*",
                    BinaryOp::Divide | BinaryOp::DivideWrap => "/",
                    BinaryOp::Remainder => "%",
                    BinaryOp::Equal => "==",
                    BinaryOp::NotEqual => "!=",
                    BinaryOp::Less => "<",
                    BinaryOp::LessEqual => "<=",
                    BinaryOp::Greater => ">",
                    BinaryOp::GreaterEqual => ">=",
                    BinaryOp::And => "&&",
                    BinaryOp::Or => "||",
                    BinaryOp::BitAnd => "&",
                    BinaryOp::BitOr => "|",
                    BinaryOp::BitXor => "^",
                    BinaryOp::Shl => "<<",
                    BinaryOp::Shr => ">>",
                };
                format!("({lhs}) {symbol} ({rhs})")
            }
            ExprKind::Assign { target, value } => {
                let lhs = match &target.kind {
                    ExprKind::Index {
                        target: container,
                        index,
                    } if matches!(self.expr_sem_type(container), Some(Sem::Map(_, _))) => {
                        // Keep `map[key] = value` a real assignment; the read
                        // form `astraMapIndex` is not assignable.
                        format!(
                            "({})[{}]",
                            self.expression(container),
                            self.expression(index)
                        )
                    }
                    _ => self.expression(target),
                };
                let rhs = self.expression(value);
                format!("{lhs} = {rhs}")
            }
            ExprKind::Call { callee, arguments } => self.call(callee, arguments, expression),
            ExprKind::Index { target, index } => {
                let rendered_target = self.expression(target);
                let index = self.expression(index);
                if matches!(self.expr_sem_type(target), Some(Sem::Map(_, _))) {
                    format!("astraMapIndex({rendered_target}, {index})")
                } else {
                    format!("({rendered_target})[{index}]")
                }
            }
            ExprKind::Member { target, member } => {
                if let Some((type_name, variant)) = self.is_enum_variant(expression) {
                    return format!(
                        "{}{{{}: {}Tag{}}}",
                        exported(type_name),
                        "Tag",
                        exported(type_name),
                        exported(variant)
                    );
                }
                if member.chars().all(|ch| ch.is_ascii_digit()) && !member.is_empty() {
                    return format!("{}.F{member}", self.expression(target));
                }
                format!("{}.{}", self.expression(target), exported(member))
            }
            ExprKind::TypeArguments { target, .. } => self.expression(target),
            ExprKind::Range {
                start,
                end,
                inclusive,
            } => {
                let start = self.expression(start);
                let end = self.expression(end);
                format!("astraRange({start}, {end}, {inclusive})")
            }
            ExprKind::Propagate(inner) => self.propagate_expr(inner),
            ExprKind::Array(elements) => {
                let go_type = self
                    .annotation_type(expression)
                    .filter(|ty| ty.starts_with('['))
                    .unwrap_or_else(|| "[]interface{}".to_owned());
                let parts: Vec<String> = elements.iter().map(|e| self.expression(e)).collect();
                format!("{go_type}{{{}}}", parts.join(", "))
            }
            ExprKind::Map(entries) => self.map_literal(entries, expression),
            ExprKind::Tuple(elements) => {
                self.check_tuple_arity(elements.len());
                let args: Vec<String> = elements.iter().map(|e| self.expression(e)).collect();
                if let Some(Sem::Tuple(types)) = self.type_of(expression) {
                    let type_name = format!(
                        "struct {{ {} }}",
                        types
                            .iter()
                            .enumerate()
                            .map(|(index, ty)| format!("F{} {}", index, self.semantic_type(ty)))
                            .collect::<Vec<_>>()
                            .join("; ")
                    );
                    let fields = types
                        .iter()
                        .zip(&args)
                        .enumerate()
                        .map(|(index, (_, value))| format!("F{}: {}", index, value))
                        .collect::<Vec<_>>()
                        .join(", ");
                    return format!("{}{{{}}}", type_name, fields);
                }
                format!("astraTuple{}({})", args.len(), args.join(", "))
            }
            ExprKind::StructInit { path, fields } => {
                let name = path.segments.last().map(String::as_str).unwrap_or("");
                let parts: Vec<String> = fields
                    .iter()
                    .map(|field| {
                        format!(
                            "{}: {}",
                            exported(&field.name),
                            self.expression(&field.value)
                        )
                    })
                    .collect();
                format!("{}{{{}}}", exported(name), parts.join(", "))
            }
            ExprKind::Match { value, arms } => self.match_expr(value, arms, expression),
            ExprKind::Spawn { .. } => self.reject(
                "NS8021",
                "spawn is not supported by the Go backend first slice",
            ),
            ExprKind::Fail { arguments, .. } => {
                let rendered = match arguments {
                    FailArguments::Tuple(values) => values
                        .iter()
                        .map(|e| self.expression(e))
                        .collect::<Vec<_>>()
                        .join(", "),
                    FailArguments::Struct(fields) => fields
                        .iter()
                        .map(|field: &FieldInit| {
                            format!(
                                "{}: {}",
                                exported(&field.name),
                                self.expression(&field.value)
                            )
                        })
                        .collect::<Vec<_>>()
                        .join(", "),
                };
                self.reject(
                    "NS8021",
                    format!("fail({rendered}) is not supported by the Go backend first slice"),
                )
            }
            ExprKind::Panic { message } => {
                let message = self.expression(message);
                format!("panic({message})")
            }
            ExprKind::Abort { message } => {
                let message = self.expression(message);
                format!("astraAbort({message})")
            }
        }
    }

    /// A statement-position `if`, kept as a Go `if` so control flow is not
    /// trapped inside a function literal.
    fn if_statement(
        &mut self,
        condition: &Expr,
        then_branch: &Block,
        else_branch: &Option<ElseBranch>,
    ) -> String {
        let condition = self.expression(condition);
        let then_block = self.block(then_branch, 0);
        match else_branch {
            None => format!("if {condition} {then_block}"),
            Some(ElseBranch::Block(block)) => {
                format!("if {condition} {then_block} else {}", self.block(block, 0))
            }
            Some(ElseBranch::If(nested)) => format!(
                "if {condition} {then_block} else {}",
                self.statement_expression(nested)
            ),
        }
    }

    /// Value-position `if`: every branch returns from an IIFE.
    fn if_value(&mut self, expression: &Expr, indent: usize) -> String {
        let ExprKind::If {
            condition,
            then_branch,
            else_branch,
        } = &expression.kind
        else {
            return self.reject("NS8021", "internal: if_value called on a non-if expression");
        };
        let return_type = self
            .annotation_type(expression)
            .unwrap_or_else(|| "interface{}".to_owned());
        let fallback = zero_value(&return_type);
        let condition = self.expression(condition);
        let then_body = self.block_value(then_branch, indent + 1);
        let mut body = format!("if {condition} {{\n{then_body}\n{}}}", pad(indent));
        match else_branch {
            None => {}
            Some(ElseBranch::Block(block)) => {
                let else_body = self.block_value(block, indent + 1);
                body.push_str(&format!(" else {{\n{else_body}\n{}}}", pad(indent)));
            }
            Some(ElseBranch::If(nested)) => {
                body.push_str(&format!(" else {}", self.if_value(nested, indent)));
            }
        }
        format!(
            "func() {return_type} {{\n{}{}\n{}return {fallback}\n{}}}()",
            pad(indent + 1),
            body,
            pad(indent + 1),
            pad(indent)
        )
    }

    fn map_literal(&mut self, entries: &[MapEntry], whole: &Expr) -> String {
        let go_type = self
            .annotation_type(whole)
            .filter(|ty| ty.starts_with("map["))
            .unwrap_or_else(|| "map[interface{}]interface{}".to_owned());
        let parts: Vec<String> = entries
            .iter()
            .map(|entry| {
                format!(
                    "{}: {}",
                    self.expression(&entry.key),
                    self.expression(&entry.value)
                )
            })
            .collect();
        format!("{go_type}{{{}}}", parts.join(", "))
    }

    /// Lowers `expr!` / `expr?` for a fallible call.
    ///
    /// A fallible Astra function has the Go signature `(T, error)`, and Go
    /// multi-value returns cannot appear inside a larger expression. So the
    /// call is hoisted into statements that destructure the pair and return
    /// early on a non-nil error, and the expression evaluates to the value
    /// temporary. The hoisted statements land in `self.pending`, which `block()`
    /// flushes ahead of the statement that needed them.
    fn propagate_expr(&mut self, inner: &Expr) -> String {
        // Only a call that really returns `(T, error)` can be destructured;
        // propagating anything else would emit an invalid Go assignment.
        if !self.is_fallible_call(inner) {
            return self.reject(
                "NS8021",
                "the propagate operator requires a call to an error-effect function",
            );
        }
        let value = self.fresh();
        let error = self.fresh();
        // Render the call itself first: any nested `Propagate` appends its own
        // hoisted statements before these, which preserves evaluation order.
        let previous = self.in_propagate;
        self.in_propagate = true;
        let call = self.expression(inner);
        self.in_propagate = previous;
        let value_type = self.error_fn_ok.clone().unwrap_or_default();
        // Early-return shape: `(T, error)` functions return the zero value
        // alongside the error; unit-returning ones return the error alone.
        let early = match &self.error_fn_ok {
            Some(ok) if !ok.is_empty() => {
                format!("return {}, {}", zero_value(ok), error)
            }
            _ => format!("return {error}"),
        };
        self.pending.push_str(&format!(
            "{value}, {error} := {call}\n    if {error} != nil {{\n        {early}\n    }}\n",
        ));
        // The value is only readable after the nil check. A function whose
        // value type is unknown still works, because Go infers the declaration.
        let _ = value_type;
        value
    }

    /// Whether an expression is a call whose Go signature returns `(T, error)`,
    /// i.e. it may be propagated. Covers user functions, foreign-module
    /// functions, and the host `io` module.
    fn is_fallible_call(&self, expression: &Expr) -> bool {
        let callee = match &expression.kind {
            ExprKind::Call { callee, .. } => callee.as_ref(),
            _ => return false,
        };
        let callee = match &callee.kind {
            ExprKind::TypeArguments { target, .. } => target.as_ref(),
            _ => callee,
        };
        match &callee.kind {
            ExprKind::Identifier(name) => self.fallible_functions.contains(name),
            ExprKind::Member { target, member } => {
                if let ExprKind::Identifier(module) = &target.kind {
                    self.fallible_foreign
                        .contains(&(module.clone(), member.clone()))
                } else {
                    false
                }
            }
            _ => false,
        }
    }

    fn call(&mut self, callee: &Expr, arguments: &[Expr], whole: &Expr) -> String {
        let callee = match &callee.kind {
            ExprKind::TypeArguments { target, .. } => target.as_ref(),
            _ => callee,
        };
        if let ExprKind::Identifier(name) = &callee.kind {
            // A call to an effectful function returns `(T, error)` in Go, and
            // a multi-value call is not a Go expression. The checker requires
            // every such call to propagate (`expr!`) or handle its error, so
            // the pair is only destructured inside `Propagate`; anywhere else
            // (a hand-built module, say) is rejected rather than emitting a
            // broken single-value use.
            if self.fallible_functions.contains(name) && !self.in_propagate {
                return self.reject(
                    "NS8021",
                    format!(
                        "call to error-effect function '{name}' must be propagated with '!' or '?' \
                         so its (value, error) pair can be destructured"
                    ),
                );
            }
            match name.as_str() {
                "Some" => {
                    return if arguments.len() == 1 {
                        let ty = self.constructor_type(whole);
                        format!("astraSome[{ty}]({})", self.expression(&arguments[0]))
                    } else {
                        self.reject("NS8021", "Some expects exactly one argument")
                    };
                }
                "Ok" => {
                    return if arguments.len() == 1 {
                        let ty = self.constructor_type(whole);
                        format!("astraOk[{ty}]({})", self.expression(&arguments[0]))
                    } else {
                        self.reject("NS8021", "Ok expects exactly one argument")
                    };
                }
                "Err" => {
                    return if arguments.len() == 1 {
                        let ty = self.constructor_type(whole);
                        format!("astraErr[{ty}]({})", self.expression(&arguments[0]))
                    } else {
                        self.reject("NS8021", "Err expects exactly one argument")
                    };
                }
                "print" | "println" => {
                    if arguments.len() != 1 {
                        return self.reject(
                            "NS8021",
                            format!("{name} expects exactly one argument in the Go backend"),
                        );
                    }
                    let value = self.expression(&arguments[0]);
                    let helper = if name == "print" {
                        "astraPrint"
                    } else {
                        "astraPrintln"
                    };
                    return format!("{helper}({value})");
                }
                "assert" => {
                    if arguments.is_empty() {
                        return self.reject("NS8021", "assert expects a condition");
                    }
                    let condition = self.expression(&arguments[0]);
                    let message = arguments
                        .get(1)
                        .map(|e| self.expression(e))
                        .unwrap_or_else(|| "\"assertion failed\"".to_owned());
                    return format!("astraAssert({condition}, {message})");
                }
                "dbg" => {
                    return self.reject(
                        "NS8021",
                        "dbg is not supported by the Go backend first slice",
                    );
                }
                _ => {}
            }
            if self.type_names.contains(name) || self.function_names.contains(name) {
                let args: Vec<String> = arguments.iter().map(|e| self.expression(e)).collect();
                return format!("{}({})", exported(name), args.join(", "));
            }
            let args: Vec<String> = arguments.iter().map(|e| self.expression(e)).collect();
            return format!("{}({})", local(name), args.join(", "));
        }
        if let Some((type_name, variant)) = self.is_enum_variant(callee) {
            let args: Vec<String> = arguments.iter().map(|e| self.expression(e)).collect();
            let value = match args.len() {
                0 => "nil".to_owned(),
                1 => args[0].clone(),
                _ => {
                    self.check_tuple_arity(args.len());
                    format!("astraTuple{}({})", args.len(), args.join(", "))
                }
            };
            return format!(
                "{}{{{}: {}Tag{}, Value: {}}}",
                exported(type_name),
                "Tag",
                exported(type_name),
                exported(variant),
                value
            );
        }
        if let ExprKind::Member { target, member } = &callee.kind {
            if let Some(module) = self.is_foreign_module(target) {
                let args: Vec<String> = arguments.iter().map(|e| self.expression(e)).collect();
                // Same rule as plain fallible calls: the pair is only
                // destructured inside `Propagate`, so an error-effect host
                // helper cannot be used as a plain value.
                if self
                    .fallible_foreign
                    .contains(&(module.to_owned(), member.clone()))
                    && !self.in_propagate
                {
                    return self.reject(
                        "NS8021",
                        format!(
                            "call to error-effect function {module}.{member} must be propagated \
                             with '!' or '?' so its (value, error) pair can be destructured"
                        ),
                    );
                }
                if module == "io" {
                    return match member.as_str() {
                        "read_line" => "astraReadLine()".to_owned(),
                        // The host helper returns `(int32, error)`; the
                        // propagate operator destructures it.
                        "read_int" => "astraReadInt()".to_owned(),
                        _ => self.reject(
                            "NS8021",
                            format!("io.{member} is not supported by the Go backend first slice"),
                        ),
                    };
                }
                let key = (module.to_owned(), member.clone());
                // Same rule as plain fallible calls: the pair is only
                // destructured inside `Propagate`.
                if self.fallible_foreign.contains(&key) && !self.in_propagate {
                    return self.reject(
                        "NS8021",
                        format!(
                            "call to error-effect foreign function {module}.{member} must be \
                             propagated with '!' or '?' so its (value, error) pair can be destructured"
                        ),
                    );
                }
                if !self.foreign_functions.contains(&key) {
                    return self.reject(
                        "NS8021",
                        format!("undeclared foreign function {module}.{member}"),
                    );
                }
                if self.fallible_foreign.contains(&key) {
                    return self.reject(
                        "NS8021",
                        format!(
                            "call to error-effect foreign function {module}.{member} requires (value, error) handling"
                        ),
                    );
                }
                let symbol = self.foreign_symbols.get(&key).cloned().unwrap_or_default();
                if !is_c_identifier(&symbol) {
                    return self.reject(
                        "NS8021",
                        format!("foreign symbol '{symbol}' is not a valid C identifier"),
                    );
                }
                // The C spelling is preserved verbatim: no Go-style
                // capitalization is applied to the symbol in the preamble or
                // at the call site.
                return format!("C.{symbol}({})", args.join(", "));
            }
            if let ExprKind::Identifier(name) = &target.kind {
                if name == "Channel" || name == "Memory" {
                    return self.reject(
                        "NS8001",
                        format!("{name} operations are not supported by the Go backend"),
                    );
                }
                if name == "bytes" && member == "new" {
                    if arguments.len() != 1 {
                        return self.reject("NS8021", "bytes.new expects one length argument");
                    }
                    return format!("make([]byte, {})", self.expression(&arguments[0]));
                }
            }
            return self.method_call(target, member, arguments);
        }
        let rendered_callee = self.expression(callee);
        let args: Vec<String> = arguments.iter().map(|e| self.expression(e)).collect();
        format!("({rendered_callee})({})", args.join(", "))
    }

    fn method_call(&mut self, target: &Expr, member: &str, arguments: &[Expr]) -> String {
        use astra_core::types::Type as Sem;
        let target_ty = self.expr_sem_type(target);
        let is_map = matches!(&target_ty, Some(Sem::Map(_, _)));
        let is_slice = matches!(&target_ty, Some(Sem::Array(_) | Sem::Slice(_) | Sem::Bytes));
        let is_fixed_array = matches!(&target_ty, Some(Sem::FixedArray(_, _)));
        let is_str = matches!(&target_ty, Some(Sem::Str));
        let rendered_target = self.expression(target);
        let args: Vec<String> = arguments.iter().map(|e| self.expression(e)).collect();
        let first = || args.first().cloned().unwrap_or_default();

        // `checked_*` returns a Result and carries an OverflowError effect;
        // neither shape is lowered yet, so never emit a plain arithmetic op.
        if member.starts_with("checked_") {
            return self.reject(
                "NS8021",
                format!("checked integer method '{member}' is not supported by the Go backend"),
            );
        }
        if member.starts_with("wrapping_")
            && !matches!(
                member,
                "wrapping_add" | "wrapping_sub" | "wrapping_mul" | "wrapping_div"
            )
        {
            return self.reject(
                "NS8021",
                format!("integer method '{member}' has no Go lowering"),
            );
        }

        match member {
            "len" => format!("len({rendered_target})"),
            "char_count" => {
                if !is_str {
                    return self.reject(
                        "NS8021",
                        "char_count is only defined for str in the Go backend",
                    );
                }
                format!("len([]rune({rendered_target}))")
            }
            "is_empty" => format!("len({rendered_target}) == 0"),
            "push" => {
                if !(is_slice || is_fixed_array) {
                    return self.reject("NS8021", "push requires an array target");
                }
                format!("astraPush({rendered_target}, {})", first())
            }
            "insert" => {
                if !is_map {
                    return self.reject("NS8021", "insert requires a map target");
                }
                format!(
                    "astraMapInsert({rendered_target}, {}, {})",
                    first(),
                    args.get(1).cloned().unwrap_or_default()
                )
            }
            "get" => {
                if is_map {
                    format!("astraMapGet({rendered_target}, {})", first())
                } else if is_slice {
                    format!("astraSliceGet({rendered_target}, {})", first())
                } else if is_fixed_array {
                    format!("astraSliceGet(({rendered_target})[:], {})", first())
                } else {
                    self.reject("NS8021", "get requires a known map or array target")
                }
            }
            "contains" | "contains_key" => {
                if !is_map {
                    return self.reject("NS8021", format!("{member} requires a map target"));
                }
                format!("astraContains({rendered_target}, {})", first())
            }
            "remove" => {
                if !is_map {
                    return self.reject("NS8021", "remove requires a map target");
                }
                format!("delete({rendered_target}, {})", first())
            }
            "slice" => {
                if is_str || !matches!(target_ty, Some(_)) {
                    // str.slice carries a SliceError effect; arrays and bytes
                    // always succeed.
                    return self.reject(
                        "NS8021",
                        "slice is not supported on str (SliceError effect) or an untyped target",
                    );
                }
                if args.len() != 2 {
                    return self.reject("NS8021", "slice expects two bounds");
                }
                format!("({rendered_target})[{}:{}]", args[0], args[1])
            }
            "bytes" => {
                if !is_str {
                    return self.reject("NS8021", "bytes is only defined for str");
                }
                format!("[]byte({rendered_target})")
            }
            "chars" => {
                if !is_str {
                    return self.reject("NS8021", "chars is only defined for str");
                }
                format!("astraStrChars({rendered_target})")
            }
            "to_int" => self.reject(
                "NS8021",
                "str.to_int carries a ParseIntError effect and requires (value, error) handling",
            ),
            "byte_at" | "char_at" => self.reject(
                "NS8021",
                format!("str.{member} returns Option and has no Go lowering in this slice"),
            ),
            "is_some" => format!("({rendered_target}).Set"),
            "is_none" => format!("!({rendered_target}).Set"),
            "is_ok" => format!("({rendered_target}).Err == nil"),
            "is_err" => format!("({rendered_target}).Err != nil"),
            "unwrap" => match &target_ty {
                Some(Sem::Option(_)) => format!("astraUnwrapOption({rendered_target})"),
                Some(Sem::Result(_, _)) => format!("astraUnwrapResult({rendered_target})"),
                _ => self.reject("NS8021", "unwrap requires a known Option or Result target"),
            },
            "unwrap_or" => match &target_ty {
                Some(Sem::Option(_)) => {
                    format!("astraUnwrapOptionOr({rendered_target}, {})", first())
                }
                Some(Sem::Result(_, _)) => {
                    format!("astraUnwrapResultOr({rendered_target}, {})", first())
                }
                _ => self.reject(
                    "NS8021",
                    "unwrap_or requires a known Option or Result target",
                ),
            },
            "error" => {
                if !matches!(&target_ty, Some(Sem::Result(_, _))) {
                    return self.reject("NS8021", "error requires a Result target");
                }
                format!("({rendered_target}).Err")
            }
            "wrapping_add" | "wrapping_sub" | "wrapping_mul" | "wrapping_div" => {
                let symbol = match member {
                    "wrapping_add" => "+",
                    "wrapping_sub" => "-",
                    "wrapping_mul" => "*",
                    _ => "/",
                };
                format!("({rendered_target}) {symbol} {}", first())
            }
            _ => self.reject(
                "NS8021",
                format!("method '{member}' has no Go lowering in this slice"),
            ),
        }
    }

    /// Some Astra method calls must become Go statements to preserve mutation.
    fn statement_expr(&mut self, expression: &Expr, indent: usize) -> Option<String> {
        if let ExprKind::Call { callee, arguments } = &expression.kind {
            if let ExprKind::Member { target, member } = &callee.kind {
                if let ExprKind::Identifier(name) = &target.kind {
                    match member.as_str() {
                        "push" if arguments.len() == 1 => {
                            let value = self.expression(&arguments[0]);
                            return Some(format!(
                                "{}{} = append({}, {})\n",
                                pad(indent),
                                local(name),
                                local(name),
                                value
                            ));
                        }
                        "insert" if arguments.len() == 2 => {
                            let key = self.expression(&arguments[0]);
                            let value = self.expression(&arguments[1]);
                            return Some(format!(
                                "{}{}[{}] = {}\n",
                                pad(indent),
                                local(name),
                                key,
                                value
                            ));
                        }
                        "remove" if arguments.len() == 1 => {
                            let key = self.expression(&arguments[0]);
                            return Some(format!(
                                "{}delete({}, {})\n",
                                pad(indent),
                                local(name),
                                key
                            ));
                        }
                        _ => {}
                    }
                }
            }
        }
        None
    }

    fn statement(&mut self, statement: &Stmt, indent: usize, _tail: bool) -> String {
        let prefix = pad(indent);
        match &statement.kind {
            StmtKind::Let {
                name, ty, value, ..
            } => {
                let rendered = self.expression(value);
                let go_type = ty
                    .as_ref()
                    .map(|t| self.go_type(t))
                    .or_else(|| self.annotation_type(value));
                let name = local(name);
                match go_type {
                    Some(ty) if !ty.is_empty() => {
                        format!("{prefix}var {name} {ty} = {rendered}\n")
                    }
                    _ => format!("{prefix}{name} := {rendered}\n"),
                }
            }
            StmtKind::Return { value } => {
                if self.in_error_fn {
                    match value {
                        Some(value) => {
                            let rendered = self.expression(value);
                            format!("{prefix}return {rendered}, nil\n")
                        }
                        None => format!("{prefix}return nil\n"),
                    }
                } else {
                    match value {
                        Some(value) => {
                            let rendered = self.expression(value);
                            format!("{prefix}return {rendered}\n")
                        }
                        None => format!("{prefix}return\n"),
                    }
                }
            }
            StmtKind::Break => format!("{prefix}break\n"),
            StmtKind::Continue => format!("{prefix}continue\n"),
            StmtKind::Defer(_) => {
                self.reject(
                    "NS8021",
                    "defer is not supported by the Go backend first slice",
                );
                String::new()
            }
            StmtKind::While { condition, body } => {
                let condition = self.expression(condition);
                format!("{prefix}for {condition} {}\n", self.block(body, indent))
            }
            StmtKind::For {
                binding,
                iterable,
                body,
            } => {
                let binding_name = local(binding);
                match &iterable.kind {
                    ExprKind::Range {
                        start,
                        end,
                        inclusive,
                    } => {
                        let start_ty = self
                            .annotation_type(start)
                            .or_else(|| self.annotation_type(end))
                            .filter(|ty| ty != "interface{}")
                            .unwrap_or_else(|| "int32".to_owned());
                        let start = self.expression(start);
                        let end = self.expression(end);
                        let op = if *inclusive { "<=" } else { "<" };
                        // A bare integer literal is an untyped Go constant, so `i := 1`
                        // would bind `int`; declare the element width from the
                        // range's own endpoints so the loop variable carries
                        // the integer width the checker inferred.
                        let declared = start_ty;
                        // `block()` emits its own braces, so open the loop
                        // header without a trailing one. The counter has no
                        // `i++` clause, so it is incremented explicitly at the
                        // end of the body to preserve the half-open range.
                        let mut rendered = self.block_statements(body, indent);
                        rendered.push_str(&format!("{} {} ++\n", pad(indent + 1), binding_name));
                        format!(
                            "{prefix}var {binding_name} {declared} = {start}\n{prefix}for {binding_name} {op} {end} {{\n{}{prefix}}}\n",
                            rendered
                        )
                    }
                    _ => {
                        use astra_core::types::Type as Sem;
                        let iterable_ty = self.expr_sem_type(iterable);
                        match &iterable_ty {
                            // Go's native map range order is hash order, which
                            // violates the language's insertion-order contract.
                            Some(Sem::Map(_, _)) => {
                                self.reject(
                                    "NS8021",
                                    "map iteration is not supported by the Go backend because native map order is nondeterministic",
                                );
                                String::new()
                            }
                            // Go ranges a string by byte offset and rune value;
                            // Astra iterates characters as strings, so go
                            // through the same rune-splitting helper that
                            // `str.chars` uses instead of ranging the string.
                            Some(Sem::Str) => {
                                let iterable = self.expression(iterable);
                                format!(
                                    "{prefix}for _, {binding_name} := range astraStrChars({iterable}) {}\n",
                                    self.block(body, indent)
                                )
                            }
                            Some(
                                Sem::Array(_) | Sem::Slice(_) | Sem::FixedArray(_, _) | Sem::Bytes,
                            ) => {
                                let iterable = self.expression(iterable);
                                format!(
                                    "{prefix}for _, {binding_name} := range {iterable} {}\n",
                                    self.block(body, indent)
                                )
                            }
                            _ => {
                                // Do not emit `range` over a value whose element
                                // type is unknown: Go would bind a different
                                // element shape than Astra promises.
                                self.reject(
                                    "NS8021",
                                    "iteration requires a known array, slice, fixed array, or bytes type",
                                );
                                String::new()
                            }
                        }
                    }
                }
            }
            StmtKind::Expr(expression) => match self.statement_expr(expression, indent) {
                Some(rendered) => rendered,
                None => {
                    let rendered = self.statement_expression(expression);
                    format!("{prefix}{rendered}\n")
                }
            },
            StmtKind::Scoped(scoped) => {
                if scoped.annotation.value == "manual" {
                    self.reject(
                        "NS8001",
                        "@memory(manual) is not supported by the Go backend",
                    );
                    return String::new();
                }
                let mut out = String::new();
                for statement in &scoped.statements {
                    out.push_str(&self.statement(statement, indent, false));
                }
                out
            }
        }
    }

    fn block(&mut self, block: &Block, indent: usize) -> String {
        let mut out = String::from("{\n");
        let last = block.statements.len().saturating_sub(1);
        for (index, statement) in block.statements.iter().enumerate() {
            // `Propagate` renders as statements plus a value; flush the
            // statements ahead of the statement that needed the value.
            self.pending.clear();
            let rendered = self.statement(statement, indent + 1, index == last);
            out.push_str(&self.pending);
            out.push_str(&rendered);
        }
        self.pending.clear();
        out.push_str(&pad(indent));
        out.push('}');
        out
    }

    /// /// Emits a block's statements without the trailing `return` or the wrapping
    /// braces, for match arms that run for effect and return a zero value.
    fn block_statements(&mut self, block: &Block, indent: usize) -> String {
        let mut out = String::new();
        for statement in &block.statements {
            out.push_str(&self.statement(statement, indent + 1, false));
        }
        out
    }

    /// Whether a match arm block produces no value: an empty block, or one
    /// whose trailing statement is not an expression, or is unit-valued.
    fn block_ends_in_unit(&mut self, block: &Block) -> bool {
        let Some(last) = block.statements.last() else {
            return true;
        };
        match &last.kind {
            StmtKind::Expr(expression) => matches!(
                self.expr_sem_type(expression),
                Some(astra_core::types::Type::Unit)
            ),
            _ => true,
        }
    }

    /// Renders a match arm block as statements ending in a `return`.
    fn block_value(&mut self, block: &Block, indent: usize) -> String {
        let mut out = String::new();
        let last = block.statements.len().saturating_sub(1);
        for (index, statement) in block.statements.iter().enumerate() {
            if index == last {
                if let StmtKind::Expr(expression) = &statement.kind {
                    let rendered = self.expression(expression);
                    out.push_str(&format!("{}return {rendered}\n", pad(indent)));
                    continue;
                }
            }
            out.push_str(&self.statement(statement, indent, false));
        }
        out.trim_end_matches('\n').to_owned()
    }

    fn script(&mut self, script: &ScriptBlock) -> String {
        self.reject(
            "NS8021",
            format!(
                "@script:{} is not supported by the Go backend first slice",
                script.language
            ),
        )
    }

    fn foreign_module(&mut self, declaration: &astra_core::ast::ForeignModuleDecl) -> String {
        for function in &declaration.functions {
            if declaration.name == "io" {
                if !function.parameters.is_empty() {
                    self.reject(
                        "NS8021",
                        format!(
                            "io.{} does not take parameters in the Go backend",
                            function.name
                        ),
                    );
                }
                if !matches!(function.name.as_str(), "read_line" | "read_int") {
                    self.reject(
                        "NS8021",
                        format!(
                            "io.{} is not a supported Go backend host function",
                            function.name
                        ),
                    );
                }
                continue;
            }
            if !function.error_set.is_empty() {
                self.reject(
                    "NS8001",
                    format!(
                        "foreign function {}.{} declares an error effect, which is not FFI-safe",
                        declaration.name, function.name
                    ),
                );
            }
            // The C symbol is spelled exactly as declared; never apply Go
            // capitalization to the C ABI name.
            if !is_c_identifier(&function.name) {
                self.reject(
                    "NS8021",
                    format!(
                        "foreign symbol '{}' is not a valid C identifier",
                        function.name
                    ),
                );
                continue;
            }
            let mut parameters = Vec::new();
            for parameter in &function.parameters {
                match c_type(&parameter.ty) {
                    Some("void") | None => {
                        self.reject(
                            "NS8001",
                            format!(
                                "foreign function {}.{} uses non-FFI-safe parameter type '{}'",
                                declaration.name,
                                function.name,
                                format!("{:?}", parameter.ty.kind)
                            ),
                        );
                    }
                    Some(ty) => parameters.push(ty.to_owned()),
                }
            }
            let result = match &function.return_type {
                None => "void".to_owned(),
                Some(ty) => match c_type(ty) {
                    Some(result) => result.to_owned(),
                    None => {
                        self.reject(
                            "NS8001",
                            format!(
                                "foreign function {}.{} uses non-FFI-safe return type '{}'",
                                declaration.name,
                                function.name,
                                format!("{:?}", ty.kind)
                            ),
                        );
                        "void".to_owned()
                    }
                },
            };
            self.cgo_declarations.insert(format!(
                "extern {result} {}({});",
                function.name,
                parameters.join(", ")
            ));
        }
        String::new()
    }

    fn item(&mut self, item: &Item) -> String {
        if item
            .attributes
            .iter()
            .any(|attribute| attribute.name == "export_as")
        {
            self.reject(
                "NS8021",
                "@export_as generic instantiation is not supported by the Go backend first slice",
            );
        }
        let attributes: Vec<String> = item
            .attributes
            .iter()
            .filter(|attribute| attribute.name != "export_as")
            .map(|attribute| format!("// attribute @{}\n", attribute.name))
            .collect();
        let header = attributes.join("");
        match &item.kind {
            ItemKind::Import(_) => self.reject(
                "NS8021",
                "cross-module imports are not supported by the Go backend first slice",
            ),
            ItemKind::Export(_) => self.reject(
                "NS8021",
                "export declarations are not supported by the Go backend first slice",
            ),
            ItemKind::Function(function) => {
                let name = if function.name == "main" {
                    if !function.parameters.is_empty()
                        || function.return_type.as_ref().is_some_and(|ty| {
                            !matches!(
                                &ty.kind,
                                astra_core::ast::TypeKind::Path(path)
                                    if path.segments.last().map(String::as_str) == Some("i32")
                            )
                        })
                        || function.return_type.is_none()
                    {
                        self.reject("NS8001", "main must take no parameters and return i32");
                    }
                    let main_return =
                        self.function_return(&function.return_type, &function.error_set);
                    self.main_return = Some(main_return);
                    "Main".to_owned()
                } else {
                    exported(&function.name)
                };
                let generics = if function.type_parameters.is_empty() {
                    String::new()
                } else {
                    format!(
                        "[{}]",
                        function
                            .type_parameters
                            .iter()
                            .map(|name| format!("{} any", local(name)))
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                };
                let parameters: Vec<String> = function
                    .parameters
                    .iter()
                    .map(|parameter| {
                        format!("{} {}", local(&parameter.name), self.go_type(&parameter.ty))
                    })
                    .collect();
                let return_type = self.function_return(&function.return_type, &function.error_set);
                let previous = self.in_error_fn;
                let previous_ok = self.error_fn_ok.clone();
                self.in_error_fn = !function.error_set.is_empty();
                // The value half of `(T, error)`, or `None` when the function
                // returns only `error` (an Astra unit return).
                self.error_fn_ok = if function.error_set.is_empty() {
                    None
                } else {
                    Some(
                        function
                            .return_type
                            .as_ref()
                            .map(|ty| self.go_type(ty))
                            .unwrap_or_else(|| "struct{}".to_owned()),
                    )
                };
                let body = self.block(&function.body, 0);
                self.in_error_fn = previous;
                self.error_fn_ok = previous_ok;
                format!(
                    "{header}func {name}{generics}({}) {return_type} {body}\n",
                    parameters.join(", ")
                )
            }
            ItemKind::Struct(declaration) => {
                let name = exported(&declaration.name);
                match &declaration.fields {
                    StructFields::Named(fields) => {
                        let rendered: Vec<String> = fields
                            .iter()
                            .map(|field| {
                                format!("    {} {}", exported(&field.name), self.go_type(&field.ty))
                            })
                            .collect();
                        format!(
                            "{header}type {name} struct {{\n{}\n}}\n",
                            rendered.join("\n")
                        )
                    }
                    StructFields::Tuple(fields) => {
                        let rendered: Vec<String> = fields
                            .iter()
                            .enumerate()
                            .map(|(index, field)| format!("    F{} {}", index, self.go_type(field)))
                            .collect();
                        format!(
                            "{header}type {name} struct {{\n{}\n}}\n",
                            rendered.join("\n")
                        )
                    }
                }
            }
            ItemKind::Enum(declaration) => {
                let name = exported(&declaration.name);
                let tags: Vec<String> = declaration
                    .variants
                    .iter()
                    .enumerate()
                    .map(|(index, variant)| {
                        format!("    {}Tag{} = {}", name, exported(&variant.name), index)
                    })
                    .collect();
                format!(
                    "{header}type {name} struct {{\n    Tag int\n    Value interface{{}}\n}}\n\nconst (\n{}\n)\n",
                    tags.join("\n")
                )
            }
            ItemKind::Constant(declaration) => {
                let name = exported(&declaration.name);
                let ty = self.go_type(&declaration.ty);
                let value = self.expression(&declaration.value);
                format!("{header}var {name} {ty} = {value}\n")
            }
            ItemKind::TypeAlias(declaration) => {
                let name = exported(&declaration.name);
                let ty = self.go_type(&declaration.ty);
                format!("{header}type {name} = {ty}\n")
            }
            ItemKind::ForeignModule(declaration) => self.foreign_module(declaration),
            ItemKind::ScriptBlock(script) => self.script(script),
            ItemKind::ScopedItems(scoped) => {
                if scoped.annotation.value == "manual" {
                    self.reject(
                        "NS8001",
                        "@memory(manual) is not supported by the Go backend",
                    );
                    return String::new();
                }
                let mut out = String::new();
                for item in &scoped.items {
                    out.push_str(&self.item(item));
                }
                out
            }
        }
    }

    fn cgo_preamble(&self) -> String {
        if self.cgo_declarations.is_empty() {
            return String::new();
        }
        let mut out = String::from("/*\n#include <stdint.h>\n#include <stdbool.h>\n\n");
        for declaration in &self.cgo_declarations {
            out.push_str(declaration);
            out.push('\n');
        }
        out.push_str("*/\nimport \"C\"\n\n");
        out
    }

    fn emit(mut self) -> Result<GeneratedGo, BackendError> {
        let mut body = String::new();
        for item in &self.module.ast.items {
            body.push_str(&self.item(item));
        }
        if let Some(return_type) = self.main_return.clone() {
            if return_type == "error" {
                body.push_str(
                    "func main() {\n    if err := Main(); err != nil {\n        fmt.Fprintln(os.Stderr, err)\n        os.Exit(1)\n    }\n}\n",
                );
            } else if return_type.ends_with(", error)") {
                body.push_str(
                    "func main() {\n    code, err := Main()\n    if err != nil {\n        fmt.Fprintln(os.Stderr, err)\n        os.Exit(1)\n    }\n    os.Exit(int(code))\n}\n",
                );
            } else {
                body.push_str("func main() {\n    os.Exit(int(Main()))\n}\n");
            }
        }
        if let Some(error) = self.rejects.first() {
            return Err(error.clone());
        }
        let header = format!("package main\n\n{}", self.cgo_preamble());
        let safe_name: String = self
            .module
            .name
            .chars()
            .map(|c| if c.is_control() { '_' } else { c })
            .collect();
        let source = format!(
            "// Generated by astra-codegen-go. Do not edit.\n// module: {safe_name}\n\n{}{}{}\n{}",
            header, IMPORTS, PRELUDE, body
        );
        let manifest = format!(
            "// Generated by astra-codegen-go. Do not edit.\nmodule {}\n\ngo 1.21\n",
            module_stem(&self.module.name)
        );
        Ok(GeneratedGo {
            source,
            manifest,
            target: TARGET.to_owned(),
        })
    }
}

pub fn emit(module: &GoModule) -> Result<GeneratedGo, BackendError> {
    Emitter::new(module).emit()
}
