//! Java 21 source emitter for the checked typed-IR boundary.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use astra_core::ast::{
    BinaryOp, ElseBranch, Expr, ExprKind, FailArguments, FieldInit, Item, ItemKind, Literal,
    MapEntry, MatchArmBody, Pattern, PatternKind, ScriptBlock, Stmt, StmtKind, StructFields, Type,
    TypeKind, TypePath, UnaryOp,
};
use astra_core::types::Type as Sem;

use crate::runtime::PRELUDE;
use crate::{BackendError, GeneratedJava, JavaModule, TARGET};

/// Java keywords and reserved literals that cannot be used as identifiers.
fn is_java_keyword(name: &str) -> bool {
    matches!(
        name,
        "abstract"
            | "assert"
            | "boolean"
            | "break"
            | "byte"
            | "case"
            | "catch"
            | "char"
            | "class"
            | "const"
            | "continue"
            | "default"
            | "do"
            | "double"
            | "else"
            | "enum"
            | "extends"
            | "final"
            | "finally"
            | "float"
            | "for"
            | "goto"
            | "if"
            | "implements"
            | "import"
            | "instanceof"
            | "int"
            | "interface"
            | "long"
            | "native"
            | "new"
            | "package"
            | "private"
            | "protected"
            | "public"
            | "return"
            | "short"
            | "static"
            | "strictfp"
            | "super"
            | "switch"
            | "synchronized"
            | "this"
            | "throw"
            | "throws"
            | "transient"
            | "try"
            | "void"
            | "volatile"
            | "while"
            | "true"
            | "false"
            | "null"
            | "var"
            | "yield"
            | "record"
            | "sealed"
            | "permits"
            | "module"
            | "open"
            | "requires"
            | "exports"
            | "opens"
            | "to"
            | "uses"
            | "provides"
            | "with"
            | "_"
    )
}

/// Deterministic 64-bit FNV-1a, used to keep sanitized identifiers unique.
fn ident_hash(name: &str) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in name.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// Maps one Astra name to one Java identifier.
///
/// Plain ASCII names are preserved. Any name that needs sanitizing (Unicode,
/// punctuation, leading digit, or a Java keyword) gets a stable hash suffix so
/// two different source names can never collapse to the same Java identifier.
fn ident(name: &str) -> String {
    let plain = !name.is_empty()
        && name.char_indices().all(|(index, ch)| {
            if index == 0 {
                ch.is_ascii_alphabetic() || ch == '_' || ch == '$'
            } else {
                ch.is_ascii_alphanumeric() || ch == '_' || ch == '$'
            }
        })
        && !is_java_keyword(name);
    if plain {
        return name.to_owned();
    }
    let mut out: String = name
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '_' || ch == '$' {
                ch
            } else {
                '_'
            }
        })
        .collect();
    if out.is_empty() || out.as_bytes()[0].is_ascii_digit() {
        out.insert(0, '_');
    }
    format!("{out}_{:016x}", ident_hash(name))
}

fn pad(indent: usize) -> String {
    "    ".repeat(indent)
}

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
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn char_literal(ch: char) -> String {
    let inner = match ch {
        '\\' => "\\\\".to_owned(),
        '\'' => "\\'".to_owned(),
        '\n' => "\\n".to_owned(),
        '\r' => "\\r".to_owned(),
        '\t' => "\\t".to_owned(),
        other => other.to_string(),
    };
    format!("'{inner}'")
}

const NUMERIC_SUFFIXES: &[&str] = &[
    "usize", "isize", "i128", "u128", "i64", "u64", "i32", "u32", "i16", "u16", "i8", "u8", "f64",
    "f32",
];

/// Mirrors the lexer: consume the full number body, then look for exactly one
/// Astra type suffix. Scanning for `e`/`f` inside the body would corrupt hex
/// literals such as `0xdeadbeef`.
fn split_numeric_suffix(text: &str) -> (&str, Option<&str>) {
    let bytes = text.as_bytes();
    let mut index = 0usize;
    if text.starts_with("0x") || text.starts_with("0X") {
        index = 2;
        while index < bytes.len() && (bytes[index].is_ascii_hexdigit() || bytes[index] == b'_') {
            index += 1;
        }
    } else if text.starts_with("0b") || text.starts_with("0B") {
        index = 2;
        while index < bytes.len()
            && (bytes[index] == b'0' || bytes[index] == b'1' || bytes[index] == b'_')
        {
            index += 1;
        }
    } else {
        while index < bytes.len()
            && (bytes[index].is_ascii_digit() || bytes[index] == b'_' || bytes[index] == b'.')
        {
            index += 1;
        }
        if index < bytes.len() && (bytes[index] == b'e' || bytes[index] == b'E') {
            let mut cursor = index + 1;
            if cursor < bytes.len() && (bytes[cursor] == b'+' || bytes[cursor] == b'-') {
                cursor += 1;
            }
            if cursor < bytes.len() && bytes[cursor].is_ascii_digit() {
                while cursor < bytes.len()
                    && (bytes[cursor].is_ascii_digit() || bytes[cursor] == b'_')
                {
                    cursor += 1;
                }
                index = cursor;
            }
        }
    }
    let rest = &text[index..];
    if NUMERIC_SUFFIXES.contains(&rest) {
        (&text[..index], Some(rest))
    } else {
        (text, None)
    }
}

fn suffix_semantic(suffix: &str) -> Option<Sem> {
    Some(match suffix {
        "usize" => Sem::Usize,
        "isize" => Sem::Isize,
        "i64" => Sem::I64,
        "u64" => Sem::U64,
        "i32" => Sem::I32,
        "u32" => Sem::U32,
        "i16" => Sem::I16,
        "u16" => Sem::U16,
        "i8" => Sem::I8,
        "u8" => Sem::U8,
        "f64" => Sem::F64,
        "f32" => Sem::F32,
        _ => return None,
    })
}

fn primitive_java(name: &str) -> Option<&'static str> {
    Some(match name {
        "i8" => "Byte",
        "i16" => "Short",
        "i32" => "Integer",
        "i64" => "Long",
        "u8" => "Integer",
        "u16" => "Integer",
        "u32" => "Long",
        "u64" => "Long",
        "usize" | "isize" => "Long",
        "f32" => "Float",
        "f64" => "Double",
        "bool" => "Boolean",
        "char" => "Character",
        _ => return None,
    })
}

fn builtin_error(name: &str) -> Option<&'static str> {
    Some(match name {
        "ParseIntError" => "AstraParseIntError",
        "OverflowError" => "AstraOverflowError",
        "SliceError" => "AstraSliceError",
        "ChannelError" => "AstraChannelError",
        "TaskError" => "AstraTaskError",
        _ => return None,
    })
}

fn tuple_type(parts: &[String]) -> Result<String, BackendError> {
    match parts.len() {
        0 => Ok("AstraUnit".to_owned()),
        1 => Ok(format!("AstraTuple1<{}>", parts[0])),
        2 => Ok(format!("AstraTuple2<{}, {}>", parts[0], parts[1])),
        3 => Ok(format!(
            "AstraTuple3<{}, {}, {}>",
            parts[0], parts[1], parts[2]
        )),
        4 => Ok(format!(
            "AstraTuple4<{}, {}, {}, {}>",
            parts[0], parts[1], parts[2], parts[3]
        )),
        _ => Err(BackendError::new(
            "NS8021",
            "tuples with more than four elements are not supported by the Java backend",
        )),
    }
}

fn tuple_ctor(parts: &[String]) -> Result<String, BackendError> {
    match parts.len() {
        0 => Ok("AstraUnit.INSTANCE".to_owned()),
        1 => Ok(format!("new AstraTuple1<{}>", parts[0])),
        2 => Ok(format!("new AstraTuple2<{}, {}>", parts[0], parts[1])),
        3 => Ok(format!(
            "new AstraTuple3<{}, {}, {}>",
            parts[0], parts[1], parts[2]
        )),
        4 => Ok(format!(
            "new AstraTuple4<{}, {}, {}, {}>",
            parts[0], parts[1], parts[2], parts[3]
        )),
        _ => Err(BackendError::new(
            "NS8021",
            "tuples with more than four elements are not supported by the Java backend",
        )),
    }
}

/// Nested runtime classes and generated entry points may not be redefined by
/// user items; a collision would either shadow the runtime or fail javac.
const RESERVED_JAVA_NAMES: &[&str] = &[
    "AstraUnit",
    "AstraOption",
    "AstraResult",
    "AstraParseIntError",
    "AstraOverflowError",
    "AstraSliceError",
    "AstraChannelError",
    "AstraTaskError",
    "AstraPropagate",
    "AstraList",
    "AstraMap",
    "AstraTuple1",
    "AstraTuple2",
    "AstraTuple3",
    "AstraTuple4",
    "AstraRange",
    "String",
    "astra_main",
    "Object",
    "Integer",
    "Long",
    "Double",
    "Float",
    "Boolean",
    "Character",
    "Short",
    "Byte",
    "Number",
    "Math",
    "System",
    "AssertionError",
    "RuntimeException",
    "IllegalStateException",
    "NullPointerException",
    "UnsupportedOperationException",
    "IllegalArgumentException",
    "IndexOutOfBoundsException",
    "ClassCastException",
];

fn declared_name(item: &Item) -> Option<&str> {
    Some(match &item.kind {
        ItemKind::Function(function) => &function.name,
        ItemKind::Struct(declaration) => &declaration.name,
        ItemKind::Enum(declaration) => &declaration.name,
        ItemKind::Constant(declaration) => &declaration.name,
        ItemKind::TypeAlias(declaration) => &declaration.name,
        ItemKind::ForeignModule(declaration) => &declaration.name,
        ItemKind::Export(export) => match &export.form {
            astra_core::ast::ExportForm::DefaultFunction(function) => &function.name,
            _ => return None,
        },
        _ => return None,
    })
}

/// Finds `main` declarations at the top level, behind `export default fn`,
/// and inside scoped item blocks, so all entry points get validated.
fn main_functions(items: &[Item]) -> Vec<&astra_core::ast::FunctionDecl> {
    let mut out = Vec::new();
    for item in items {
        match &item.kind {
            ItemKind::Function(function) if function.name == "main" => out.push(function),
            ItemKind::Export(export) => {
                if let astra_core::ast::ExportForm::DefaultFunction(function) = &export.form {
                    if function.name == "main" {
                        out.push(function);
                    }
                }
            }
            ItemKind::ScopedItems(scoped) => out.extend(main_functions(&scoped.items)),
            _ => {}
        }
    }
    out
}

fn check_reserved_names(items: &[Item], class_name: &str, rejects: &mut Vec<BackendError>) {
    for item in items {
        if let Some(name) = declared_name(item) {
            let rendered = ident(name);
            if rendered == class_name || RESERVED_JAVA_NAMES.contains(&rendered.as_str()) {
                rejects.push(BackendError::new(
                    "NS8021",
                    format!(
                        "name '{name}' collides with a reserved Java runtime name or the module class"
                    ),
                ));
            }
        }
        if let ItemKind::ScopedItems(scoped) = &item.kind {
            check_reserved_names(&scoped.items, class_name, rejects);
        }
    }
}

struct Emitter<'a> {
    module: &'a JavaModule,
    annotations: HashMap<(usize, usize), Sem>,
    type_names: BTreeSet<String>,
    /// Enums with payload variants map to `Object` so plain enum constants and
    /// payload instances share one Java type.
    payload_enums: BTreeSet<String>,
    /// `Enum.Variant` -> generated payload class name.
    payload_classes: BTreeMap<String, String>,
    /// Payload class name -> field names in constructor order.
    payload_fields: BTreeMap<String, Vec<String>>,
    /// Struct name -> field names in constructor order.
    struct_fields: BTreeMap<String, Vec<String>>,
    /// Type parameter counts for generated generic classes.
    generic_counts: BTreeMap<String, usize>,
    type_aliases: BTreeMap<String, String>,
    foreign_modules: BTreeSet<String>,
    foreign_functions: BTreeSet<String>,
    helpers: Vec<String>,
    rejects: Vec<BackendError>,
    temporaries: usize,
    in_result_fn: bool,
    current_return: String,
    bindings: Vec<HashMap<String, String>>,
    /// Visible local variables (already rendered to Java names) with their
    /// declared Java types. Helper methods pass these in as parameters.
    locals: Vec<HashMap<String, String>>,
    class_name: String,
}

impl<'a> Emitter<'a> {
    fn new(module: &'a JavaModule) -> Self {
        let mut annotations = HashMap::new();
        for annotation in &module.annotations {
            annotations.insert(
                (annotation.span.start, annotation.span.end),
                annotation.ty.clone(),
            );
        }
        let mut type_names = BTreeSet::new();
        let mut payload_enums = BTreeSet::new();
        let mut payload_classes = BTreeMap::new();
        let mut payload_fields = BTreeMap::new();
        let mut struct_fields = BTreeMap::new();
        let mut generic_counts = BTreeMap::new();
        let mut type_aliases = BTreeMap::new();
        let mut foreign_modules = BTreeSet::new();
        let mut foreign_functions = BTreeSet::new();
        let mut rejects = Vec::new();
        let class_name = module_stem(&module.name);
        check_reserved_names(&module.ast.items, &class_name, &mut rejects);
        for item in &module.ast.items {
            match &item.kind {
                ItemKind::Struct(decl) => {
                    type_names.insert(decl.name.clone());
                    generic_counts.insert(decl.name.clone(), decl.type_parameters.len());
                    let fields = match &decl.fields {
                        StructFields::Named(fields) => {
                            fields.iter().map(|field| field.name.clone()).collect()
                        }
                        StructFields::Tuple(fields) => {
                            (0..fields.len()).map(|index| format!("_{index}")).collect()
                        }
                    };
                    struct_fields.insert(decl.name.clone(), fields);
                }
                ItemKind::Enum(decl) => {
                    type_names.insert(decl.name.clone());
                    generic_counts.insert(decl.name.clone(), decl.type_parameters.len());
                    for variant in &decl.variants {
                        if let Some(fields) = &variant.fields {
                            if !fields.is_empty() {
                                let class_name =
                                    format!("{}_{}", ident(&decl.name), ident(&variant.name));
                                let qualified = format!("{}.{}", ident(&decl.name), class_name);
                                payload_enums.insert(decl.name.clone());
                                payload_classes.insert(
                                    format!("{}.{}", decl.name, variant.name),
                                    qualified.clone(),
                                );
                                payload_fields.insert(
                                    qualified,
                                    fields
                                        .iter()
                                        .enumerate()
                                        .map(|(index, field)| {
                                            field
                                                .name
                                                .clone()
                                                .unwrap_or_else(|| format!("_{index}"))
                                        })
                                        .collect(),
                                );
                            }
                        }
                    }
                }
                ItemKind::TypeAlias(decl) => {
                    type_names.insert(decl.name.clone());
                    if decl.type_parameters.is_empty() {
                        // Rendered later, once the other type names are known.
                        type_aliases.insert(decl.name.clone(), String::new());
                    }
                }
                ItemKind::ForeignModule(decl) => {
                    foreign_modules.insert(decl.name.clone());
                    for function in &decl.functions {
                        foreign_functions.insert(function.name.clone());
                    }
                }
                _ => {}
            }
        }
        Self {
            module,
            annotations,
            type_names,
            payload_enums,
            payload_classes,
            payload_fields,
            struct_fields,
            generic_counts,
            type_aliases,
            foreign_modules,
            foreign_functions,
            helpers: Vec::new(),
            rejects,
            temporaries: 0,
            in_result_fn: false,
            current_return: "void".to_owned(),
            bindings: Vec::new(),
            locals: vec![HashMap::new()],
            class_name,
        }
    }

    fn reject(&mut self, code: &'static str, message: impl Into<String>) -> String {
        self.rejects.push(BackendError::new(code, message.into()));
        "null".to_owned()
    }

    fn fresh(&mut self) -> String {
        self.temporaries += 1;
        format!("__astra_tmp_{}", self.temporaries)
    }

    fn type_of(&self, expression: &Expr) -> Option<Sem> {
        self.annotations
            .get(&(expression.span.start, expression.span.end))
            .cloned()
    }

    fn java_type(&mut self, ty: &Type) -> String {
        match &ty.kind {
            TypeKind::Path(path) => self.path_type(path),
            TypeKind::Array(inner) | TypeKind::FixedArray(inner, _) => {
                format!("AstraList<{}>", self.java_type(inner))
            }
            TypeKind::Map(key, value) => format!(
                "AstraMap<{}, {}>",
                self.java_type(key),
                self.java_type(value)
            ),
            TypeKind::Tuple(elements) => {
                let parts: Vec<String> = elements.iter().map(|t| self.java_type(t)).collect();
                match tuple_type(&parts) {
                    Ok(value) => value,
                    Err(error) => self.reject("NS8021", error.message),
                }
            }
            TypeKind::Function { .. } => self.reject(
                "NS8021",
                "function types are not supported by the Java backend first slice",
            ),
            TypeKind::Unit => "Void".to_owned(),
        }
    }

    fn path_type(&mut self, path: &TypePath) -> String {
        let name = path.segments.last().map(String::as_str).unwrap_or("");
        if matches!(name, "Task" | "Channel" | "Ptr" | "Region") {
            return self.reject(
                "NS8021",
                format!("type '{name}' is not supported by the Java backend first slice"),
            );
        }
        if path.arguments.is_empty() {
            if let Some(primitive) = primitive_java(name) {
                return primitive.to_owned();
            }
            match name {
                "str" => return "String".to_owned(),
                "bytes" => return "byte[]".to_owned(),
                _ => {}
            }
            if let Some(alias) = self.type_aliases.get(name).cloned() {
                if !alias.is_empty() {
                    return alias;
                }
            }
        }
        match name {
            "Option" if path.arguments.len() == 1 => {
                format!("AstraOption<{}>", self.java_type(&path.arguments[0]))
            }
            "Result" if path.arguments.len() == 2 => format!(
                "AstraResult<{}, {}>",
                self.java_type(&path.arguments[0]),
                self.java_type(&path.arguments[1])
            ),
            _ => {
                if let Some(error) = builtin_error(name) {
                    return error.to_owned();
                }
                let base = ident(name);
                if self.payload_enums.contains(name) {
                    return "Object".to_owned();
                }
                if path.arguments.is_empty() {
                    base
                } else {
                    let args: Vec<String> =
                        path.arguments.iter().map(|t| self.java_type(t)).collect();
                    if self.generic_counts.get(name).copied().unwrap_or(0) == 0 {
                        base
                    } else {
                        format!("{base}<{}>", args.join(", "))
                    }
                }
            }
        }
    }

    fn semantic_type(&mut self, ty: &Sem) -> String {
        match ty {
            Sem::I8 => "Byte".into(),
            Sem::I16 => "Short".into(),
            Sem::I32 => "Integer".into(),
            Sem::I64 => "Long".into(),
            Sem::U8 => "Integer".into(),
            Sem::U16 => "Integer".into(),
            Sem::U32 => "Long".into(),
            Sem::U64 => "Long".into(),
            Sem::Usize | Sem::Isize => "Long".into(),
            Sem::F32 => "Float".into(),
            Sem::F64 => "Double".into(),
            Sem::Bool => "Boolean".into(),
            Sem::Char => "Character".into(),
            Sem::Str => "String".into(),
            Sem::Bytes => "byte[]".into(),
            Sem::Unit | Sem::Never => "Void".into(),
            Sem::Option(inner) => format!("AstraOption<{}>", self.semantic_type(inner)),
            Sem::Result(ok, error) => format!(
                "AstraResult<{}, {}>",
                self.semantic_type(ok),
                self.semantic_type(error)
            ),
            Sem::Array(inner) | Sem::Slice(inner) => {
                format!("AstraList<{}>", self.semantic_type(inner))
            }
            Sem::FixedArray(inner, _) => format!("AstraList<{}>", self.semantic_type(inner)),
            Sem::Range(_) => "AstraRange".into(),
            Sem::Map(key, value) => format!(
                "AstraMap<{}, {}>",
                self.semantic_type(key),
                self.semantic_type(value)
            ),
            Sem::Tuple(elements) => {
                let parts: Vec<String> = elements.iter().map(|t| self.semantic_type(t)).collect();
                match tuple_type(&parts) {
                    Ok(value) => value,
                    Err(error) => self.reject("NS8021", error.message),
                }
            }
            Sem::Named(name, args) => {
                if let Some(error) = builtin_error(name) {
                    return error.to_owned();
                }
                if matches!(name.as_str(), "Task" | "Channel" | "Ptr" | "Region") {
                    return self.reject(
                        "NS8021",
                        format!("type '{name}' is not supported by the Java backend first slice"),
                    );
                }
                if self.payload_enums.contains(name) {
                    return "Object".to_owned();
                }
                let base = ident(name);
                if args.is_empty() {
                    base
                } else {
                    let parts: Vec<String> = args.iter().map(|t| self.semantic_type(t)).collect();
                    format!("{base}<{}>", parts.join(", "))
                }
            }
            Sem::Generic(name) => ident(name),
            Sem::Function(_) | Sem::Error | Sem::Unknown => "Object".to_owned(),
        }
    }

    fn function_return(&mut self, return_type: &Option<Type>, error_set: &[TypePath]) -> String {
        let base = return_type
            .as_ref()
            .map(|ty| self.java_type(ty))
            .unwrap_or_else(|| "void".to_owned());
        match error_set.len() {
            0 => base,
            1 => {
                let ok = if base == "void" {
                    "Void".to_owned()
                } else {
                    base
                };
                format!("AstraResult<{}, {}>", ok, self.path_type(&error_set[0]))
            }
            _ => self.reject(
                "NS8001",
                "multiple error effects are not supported by the Java backend first slice",
            ),
        }
    }

    /// Emits a numeric literal with the width and signedness recorded by the
    /// checker (falling back to the textual suffix). Out-of-range literals are
    /// rejected instead of silently changing value.
    fn numeric_literal(&mut self, text: &str, semantic: Option<&Sem>, floating: bool) -> String {
        let (body, suffix) = split_numeric_suffix(text);
        let ty = semantic
            .filter(|ty| ty.is_numeric())
            .cloned()
            .or_else(|| suffix.and_then(suffix_semantic))
            .unwrap_or(if floating { Sem::F64 } else { Sem::I32 });
        let raw = body.replace('_', "");
        if floating || ty.is_float() {
            return match raw.parse::<f64>() {
                Ok(value)
                    if value.is_finite() && (ty != Sem::F32 || value.abs() <= f32::MAX as f64) =>
                {
                    if ty == Sem::F32 {
                        format!("{raw}f")
                    } else {
                        raw
                    }
                }
                _ => self.reject(
                    "NS8021",
                    format!("numeric literal '{text}' is out of range for {ty:?}"),
                ),
            };
        }
        let (radix, digits) =
            if let Some(hex) = raw.strip_prefix("0x").or_else(|| raw.strip_prefix("0X")) {
                (16u32, hex)
            } else if let Some(binary) = raw.strip_prefix("0b").or_else(|| raw.strip_prefix("0B")) {
                (2u32, binary)
            } else {
                (10u32, raw.as_str())
            };
        let Ok(value) = u128::from_str_radix(digits, radix) else {
            return self.reject(
                "NS8021",
                format!("numeric literal '{text}' could not be parsed"),
            );
        };
        let max = match ty {
            Sem::I8 => i8::MAX as u128,
            Sem::I16 => i16::MAX as u128,
            Sem::I32 => i32::MAX as u128,
            Sem::I64 => i64::MAX as u128,
            Sem::U8 => u8::MAX as u128,
            Sem::U16 => u16::MAX as u128,
            Sem::U32 => u32::MAX as u128,
            Sem::U64 => u64::MAX as u128,
            Sem::Usize => u64::MAX as u128,
            Sem::Isize => i64::MAX as u128,
            _ => u128::MAX,
        };
        if value > max {
            return self.reject(
                "NS8021",
                format!("numeric literal '{text}' is out of range for {ty:?}"),
            );
        }
        // `u32`, `u64`, and signed 64-bit values map to Java `long`. Values
        // above Long.MAX_VALUE must use Java's hex-long form.
        let wide = matches!(ty, Sem::U32 | Sem::I64 | Sem::U64 | Sem::Usize | Sem::Isize);
        if value > i64::MAX as u128 {
            return format!("0x{value:X}L");
        }
        if wide {
            return match radix {
                16 => format!("0x{digits}L"),
                2 => format!("0b{digits}L"),
                _ => format!("{value}L"),
            };
        }
        let rendered = match radix {
            16 => format!("0x{digits}"),
            2 => format!("0b{digits}"),
            _ => value.to_string(),
        };
        // Java needs an explicit narrowing cast to box a numeric literal into
        // `Byte`/`Short`; source literals for `i8`/`i16` are checked as such.
        match ty {
            Sem::I8 => format!("((byte) ({rendered}))"),
            Sem::I16 => format!("((short) ({rendered}))"),
            _ => rendered,
        }
    }

    fn literal(&mut self, literal: &Literal, semantic: Option<&Sem>) -> String {
        match literal {
            Literal::Integer(text) => self.numeric_literal(text, semantic, false),
            Literal::Float(text) => self.numeric_literal(text, semantic, true),
            Literal::String(text) => string_literal(text),
            Literal::Bytes(values) => format!(
                "bytes({})",
                values
                    .iter()
                    .map(|byte| byte.to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Literal::Character(ch) => char_literal(*ch),
            Literal::Bool(value) => value.to_string(),
            Literal::Unit => "null".to_owned(),
        }
    }

    fn bound(&self, name: &str) -> Option<String> {
        self.bindings
            .iter()
            .rev()
            .find_map(|scope| scope.get(name).cloned())
    }

    fn expression(&mut self, expression: &Expr) -> String {
        // Pattern bindings from match arms shadow ordinary identifiers.
        if let ExprKind::Identifier(name) = &expression.kind {
            if let Some(value) = self.bound(name) {
                return format!("({value})");
            }
        }
        match &expression.kind {
            ExprKind::Literal(literal) => {
                let ty = self.type_of(expression);
                self.literal(literal, ty.as_ref())
            }
            ExprKind::Identifier(name) if name == "None" => "none()".to_owned(),
            ExprKind::Identifier(name) => ident(name),
            ExprKind::Unary { operator, operand } => {
                match operator {
                    UnaryOp::Not => {
                        let operand = self.expression(operand);
                        return format!("(!({operand}))");
                    }
                    UnaryOp::Negate => {}
                }
                // Signed integer minimums cannot be represented as positive
                // literals followed by negation (the magnitude overflows), so
                // emit the minimum directly.
                if let ExprKind::Literal(Literal::Integer(text)) = &operand.kind {
                    let ty = self
                        .type_of(expression)
                        .or_else(|| split_numeric_suffix(text).1.and_then(suffix_semantic))
                        .unwrap_or(Sem::I32);
                    let (body, _) = split_numeric_suffix(text);
                    let raw = body.replace('_', "");
                    let (radix, digits) = if let Some(hex) =
                        raw.strip_prefix("0x").or_else(|| raw.strip_prefix("0X"))
                    {
                        (16u32, hex)
                    } else if let Some(binary) =
                        raw.strip_prefix("0b").or_else(|| raw.strip_prefix("0B"))
                    {
                        (2u32, binary)
                    } else {
                        (10u32, raw.as_str())
                    };
                    if let Ok(value) = u128::from_str_radix(digits, radix) {
                        match ty {
                            Sem::I8 if value == 128 => return "((byte) (-128))".to_owned(),
                            Sem::I16 if value == 32768 => return "((short) (-32768))".to_owned(),
                            Sem::I32 if value == 2147483648 => return "-2147483648".to_owned(),
                            Sem::I64 | Sem::Isize if value == 9223372036854775808 => {
                                return "-9223372036854775808L".to_owned();
                            }
                            _ => {}
                        }
                    }
                }
                let operand = self.expression(operand);
                let result = format!("(-({operand}))");
                match self.type_of(expression) {
                    Some(Sem::I8) => format!("((byte) ({result}))"),
                    Some(Sem::I16) => format!("((short) ({result}))"),
                    _ => result,
                }
            }
            ExprKind::Binary {
                operator,
                left,
                right,
            } => {
                let lhs = self.expression(left);
                let rhs = self.expression(right);
                let symbol = match operator {
                    BinaryOp::Add | BinaryOp::AddWrap => "+",
                    BinaryOp::Subtract | BinaryOp::SubtractWrap => "-",
                    BinaryOp::Multiply | BinaryOp::MultiplyWrap => "*",
                    BinaryOp::Divide | BinaryOp::DivideWrap => "/",
                    BinaryOp::Remainder => "%",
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
                    BinaryOp::Equal => {
                        return format!("java.util.Objects.equals(({lhs}), ({rhs}))");
                    }
                    BinaryOp::NotEqual => {
                        return format!("!java.util.Objects.equals(({lhs}), ({rhs}))");
                    }
                };
                let rendered = format!("(({lhs}) {symbol} ({rhs}))");
                // Arithmetic, bitwise, and shift operators promote `byte` and
                // `short` to `int` in Java. Cast the result back so it remains
                // assignable to the checker's narrow integer type.
                if matches!(
                    operator,
                    BinaryOp::Add
                        | BinaryOp::AddWrap
                        | BinaryOp::Subtract
                        | BinaryOp::SubtractWrap
                        | BinaryOp::Multiply
                        | BinaryOp::MultiplyWrap
                        | BinaryOp::Divide
                        | BinaryOp::DivideWrap
                        | BinaryOp::Remainder
                        | BinaryOp::BitAnd
                        | BinaryOp::BitOr
                        | BinaryOp::BitXor
                        | BinaryOp::Shl
                        | BinaryOp::Shr
                ) {
                    match self.type_of(expression) {
                        Some(Sem::I8) => return format!("((byte) ({rendered}))"),
                        Some(Sem::I16) => return format!("((short) ({rendered}))"),
                        _ => {}
                    }
                }
                rendered
            }
            ExprKind::Assign { target, value } => {
                let rhs = self.expression(value);
                self.assignment(target, &rhs)
            }
            ExprKind::Call { callee, arguments } => self.call(callee, arguments),
            ExprKind::Index { target, index } => {
                let target = self.expression(target);
                let index = self.expression(index);
                format!("index(({target}), ({index}))")
            }
            ExprKind::Member { target, member } => self.member(target, member),
            ExprKind::TypeArguments { target, arguments } => {
                if arguments.is_empty() {
                    self.expression(target)
                } else {
                    self.reject(
                        "NS8021",
                        "explicit type arguments are not supported by the Java backend",
                    )
                }
            }
            ExprKind::Range {
                start,
                end,
                inclusive,
            } => {
                let start = self.expression(start);
                let end = self.expression(end);
                format!(
                    "range(({start}), ({end}), {})",
                    if *inclusive { "true" } else { "false" }
                )
            }
            ExprKind::Propagate(inner) => {
                let inner = self.expression(inner);
                format!("propagate(({inner}))")
            }
            ExprKind::Array(elements) => {
                let values: Vec<String> = elements.iter().map(|e| self.expression(e)).collect();
                format!("list({})", values.join(", "))
            }
            ExprKind::Map(entries) => self.map_literal(entries, expression),
            ExprKind::Tuple(elements) => {
                let types: Vec<String> = elements
                    .iter()
                    .map(|e| {
                        self.type_of(e)
                            .map(|ty| self.semantic_type(&ty))
                            .unwrap_or_else(|| "Object".to_owned())
                    })
                    .collect();
                let values: Vec<String> = elements.iter().map(|e| self.expression(e)).collect();
                let constructor = match tuple_ctor(&types) {
                    Ok(value) => value,
                    Err(error) => self.reject("NS8021", error.message),
                };
                format!("{constructor}({})", values.join(", "))
            }
            ExprKind::StructInit { path, fields } => {
                let name = path.segments.last().map(String::as_str).unwrap_or("");
                self.struct_init(name, fields)
            }
            ExprKind::Block(block) => self.block_helper(block, expression),
            ExprKind::If {
                condition,
                then_branch,
                else_branch,
            } => self.if_expression(condition, then_branch, else_branch.as_ref(), expression),
            ExprKind::Match { value, arms } => self.match_expression(value, arms, expression),
            ExprKind::Spawn { .. } => self.reject(
                "NS8021",
                "spawn is not supported by the Java backend first slice",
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
                        .map(|field| {
                            format!("{}: {}", ident(&field.name), self.expression(&field.value))
                        })
                        .collect::<Vec<_>>()
                        .join(", "),
                };
                self.reject(
                    "NS8021",
                    format!("fail({rendered}) is not supported by the Java backend first slice"),
                )
            }
            ExprKind::Panic { message } => {
                let message = self.expression(message);
                format!("panic(({message}))")
            }
            ExprKind::Abort { message } => {
                let message = self.expression(message);
                format!("abort(({message}))")
            }
        }
    }

    fn assignment(&mut self, target: &Expr, value: &str) -> String {
        match &target.kind {
            ExprKind::Index { target, index } => {
                let base = self.expression(target);
                let index = self.expression(index);
                format!("setIndex(({base}), ({index}), ({value}))")
            }
            ExprKind::Member { target, member } => {
                format!("{}.{} = ({value})", self.expression(target), ident(member))
            }
            _ => format!("{} = ({value})", self.expression(target)),
        }
    }

    fn member(&mut self, target: &Expr, member: &str) -> String {
        if let ExprKind::Identifier(name) = &target.kind {
            if self.type_names.contains(name) {
                return format!("{}.{}", ident(name), ident(member));
            }
            if let Some(class_name) = self.payload_classes.get(&format!("{name}.{member}")) {
                return format!("new {class_name}()");
            }
        }
        let target = self.expression(target);
        if member.chars().all(|ch| ch.is_ascii_digit()) && !member.is_empty() {
            return format!("({target})._{member}");
        }
        format!("({target}).{}", ident(member))
    }

    fn struct_init(&mut self, name: &str, fields: &[FieldInit]) -> String {
        let ordered = self.struct_fields.get(name).cloned().unwrap_or_default();
        // Generic arguments come from the checker's annotations on each field
        // expression, never from guessing at the rendered source text.
        let mut by_name: BTreeMap<String, (String, String)> = BTreeMap::new();
        for field in fields {
            let value = self.expression(&field.value);
            let ty = self
                .type_of(&field.value)
                .map(|ty| self.semantic_type(&ty))
                .unwrap_or_else(|| "Object".to_owned());
            by_name.insert(field.name.clone(), (value, ty));
        }
        let ordered_values: Vec<(String, String)> = ordered
            .iter()
            .filter_map(|field| by_name.get(field).cloned())
            .collect();
        let rendered = if ordered_values.len() == fields.len() {
            ordered_values
        } else {
            by_name.values().cloned().collect()
        };
        let values: Vec<String> = rendered.iter().map(|(value, _)| value.clone()).collect();
        let parameter_count = self.generic_counts.get(name).copied().unwrap_or(0);
        let generics = if parameter_count == 0 {
            String::new()
        } else {
            let mut types: Vec<String> = rendered.iter().map(|(_, ty)| ty.clone()).collect();
            types.resize(parameter_count, "Object".to_owned());
            format!("<{}>", types.join(", "))
        };
        format!("new {}{}({})", ident(name), generics, values.join(", "))
    }

    fn helper_capture_names(&self) -> Vec<String> {
        let mut merged: BTreeMap<String, String> = BTreeMap::new();
        for scope in &self.locals {
            for (name, ty) in scope {
                merged.insert(name.clone(), ty.clone());
            }
        }
        merged.keys().cloned().collect()
    }

    /// Visible locals are passed into generated helpers so block, map, `if`,
    /// and `match` expressions can read enclosing bindings. Pattern bindings
    /// are inlined as expressions by `bound()`, so they need no parameter.
    fn helper_captures(&self) -> (String, String) {
        let mut merged: BTreeMap<String, String> = BTreeMap::new();
        for scope in &self.locals {
            for (name, ty) in scope {
                merged.insert(name.clone(), ty.clone());
            }
        }
        let params = merged
            .iter()
            .map(|(name, ty)| format!("{ty} {name}"))
            .collect::<Vec<_>>()
            .join(", ");
        let args = merged.keys().cloned().collect::<Vec<_>>().join(", ");
        (params, args)
    }

    fn begin_helper(&mut self, ret: &str) -> HelperContext {
        let context = HelperContext {
            index: self.fresh(),
            params: self.helper_captures().0,
            args: self.helper_captures().1,
            previous_result: self.in_result_fn,
            previous_return: self.current_return.clone(),
        };
        // Helper bodies are ordinary methods: a tail return must not be
        // wrapped in `ok()` just because the enclosing function has effects.
        self.in_result_fn = false;
        self.current_return = ret.to_owned();
        self.locals.push(HashMap::new());
        context
    }

    fn end_helper(&mut self, context: HelperContext, ret: &str, body: String) -> String {
        self.locals.pop();
        self.in_result_fn = context.previous_result;
        self.current_return = context.previous_return;
        self.helpers.push(format!(
            "    private static {ret} {}({}) {{\n{body}    }}\n",
            context.index, context.params
        ));
        format!("{}({})", context.index, context.args)
    }

    fn map_literal(&mut self, entries: &[MapEntry], expression: &Expr) -> String {
        let ret = self
            .type_of(expression)
            .map(|ty| self.semantic_type(&ty))
            .filter(|value| value.starts_with("AstraMap<"))
            .unwrap_or_else(|| "AstraMap<Object, Object>".to_owned());
        let context = self.begin_helper(&ret);
        let mut body = format!("    {ret} map = new {ret}();\n");
        for entry in entries {
            let key = self.expression(&entry.key);
            let value = self.expression(&entry.value);
            body.push_str(&format!("    map.insert(({key}), ({value}));\n"));
        }
        body.push_str("    return map;\n");
        self.end_helper(context, &ret, body)
    }

    /// Unit-typed helper expressions emit statements rather than `return`ing
    /// a Java `void` value.
    fn helper_return_kind(&mut self, expression: &Expr) -> String {
        if matches!(self.type_of(expression), Some(Sem::Unit | Sem::Never)) {
            "void".to_owned()
        } else {
            self.helper_return_type(expression)
        }
    }

    fn block_helper(&mut self, block: &astra_core::ast::Block, expression: &Expr) -> String {
        let ret = self.helper_return_kind(expression);
        let context = self.begin_helper(&ret);
        let mut body = String::new();
        let last = block.statements.len().saturating_sub(1);
        for (position, statement) in block.statements.iter().enumerate() {
            body.push_str(&self.statement(statement, 2, position == last, ret != "void"));
        }
        if ret != "void" && !returns_value(block) {
            body.push_str(&pad(2));
            body.push_str("return null;\n");
        }
        self.end_helper(context, &ret, body)
    }

    fn helper_return_type(&mut self, expression: &Expr) -> String {
        self.type_of(expression)
            .map(|ty| self.semantic_type(&ty))
            .filter(|value| value != "Void")
            .unwrap_or_else(|| "Object".to_owned())
    }

    /// Java does not allow a bare conditional expression as a statement, so
    /// `if` used in statement position is emitted as a real `if` statement.
    fn if_statement(
        &mut self,
        condition: &Expr,
        then_branch: &astra_core::ast::Block,
        else_branch: Option<&ElseBranch>,
        indent: usize,
    ) -> String {
        let condition = self.expression(condition);
        let mut out = format!(
            "{}if ({condition}) {}",
            pad(indent),
            self.block(then_branch, indent, false)
        );
        match else_branch {
            Some(ElseBranch::Block(block)) => {
                out.push_str(&format!(
                    "{}else {}",
                    pad(indent),
                    self.block(block, indent, false)
                ));
            }
            Some(ElseBranch::If(expression)) => {
                if let ExprKind::If {
                    condition,
                    then_branch,
                    else_branch,
                } = &expression.kind
                {
                    let nested =
                        self.if_statement(condition, then_branch, else_branch.as_ref(), indent);
                    let nested = nested
                        .strip_prefix(&pad(indent))
                        .unwrap_or(&nested)
                        .to_owned();
                    out.push_str(&format!("{}else {}", pad(indent), nested));
                } else {
                    let value = self.expression(expression);
                    out.push_str(&format!(
                        "{}else {{\n{}{}{}    }}\n",
                        pad(indent),
                        pad(indent + 1),
                        value,
                        ";"
                    ));
                }
            }
            None => {}
        }
        out
    }

    fn if_expression(
        &mut self,
        condition: &Expr,
        then_branch: &astra_core::ast::Block,
        else_branch: Option<&ElseBranch>,
        expression: &Expr,
    ) -> String {
        let then_expr = single_expression(then_branch);
        let else_expr = match else_branch {
            Some(ElseBranch::Block(block)) => single_expression(block),
            _ => None,
        };
        if let (Some(then_expr), Some(else_expr)) = (then_expr, else_expr) {
            let condition = self.expression(condition);
            let then_value = self.expression(then_expr);
            let else_value = self.expression(else_expr);
            return format!("(({condition}) ? ({then_value}) : ({else_value}))");
        }
        let ret = self.helper_return_kind(expression);
        let context = self.begin_helper(&ret);
        let condition = self.expression(condition);
        let mut body = format!("    if ({condition}) {{\n");
        let last = then_branch.statements.len().saturating_sub(1);
        for (position, statement) in then_branch.statements.iter().enumerate() {
            body.push_str(&self.statement(statement, 2, position == last, ret != "void"));
        }
        body.push_str("    } else {\n");
        match else_branch {
            Some(ElseBranch::Block(block)) => {
                let last = block.statements.len().saturating_sub(1);
                for (position, statement) in block.statements.iter().enumerate() {
                    body.push_str(&self.statement(statement, 2, position == last, ret != "void"));
                }
            }
            Some(ElseBranch::If(nested)) => {
                let nested = self.expression(nested);
                body.push_str(&format!("        return ({nested});\n"));
            }
            None => {}
        }
        let else_returns = match else_branch {
            Some(ElseBranch::Block(block)) => returns_value(block),
            Some(ElseBranch::If(_)) => true,
            None => false,
        };
        if ret != "void" && !(returns_value(then_branch) && else_returns) {
            body.push_str("        return null;\n");
        }
        body.push_str("    }\n");
        self.end_helper(context, &ret, body)
    }

    /// Emits a Java switch expression when every arm is a constant pattern,
    /// otherwise a nested ternary chain with `instanceof` tests.
    fn match_expression(
        &mut self,
        value: &Expr,
        arms: &[astra_core::ast::MatchArm],
        expression: &Expr,
    ) -> String {
        let scrutinee = self.expression(value);
        let scrutinee_sem = self.type_of(value);
        let scrutinee_type = scrutinee_sem.as_ref().map(|ty| self.semantic_type(ty));
        let mut tests: Vec<MatchTest> = Vec::new();
        let mut seen_catch_all = false;
        for arm in arms {
            let test = self.match_test(
                &arm.pattern,
                &scrutinee,
                scrutinee_type.as_deref(),
                scrutinee_sem.as_ref(),
            );
            if test.catch_all {
                if seen_catch_all {
                    self.reject("NS8021", "duplicate catch-all arm in match");
                }
                seen_catch_all = true;
            } else if seen_catch_all {
                self.reject("NS8021", "unreachable arm after catch-all in match");
            }
            tests.push(test);
        }
        // Java switch selectors only accept int-like, String, char, and plain
        // enum values. Booleans, floats, 64-bit integers, and payload enums
        // (mapped to Object) use the instanceof/`Objects.equals` chain below.
        let switchable = match scrutinee_sem.as_ref() {
            Some(Sem::I8 | Sem::I16 | Sem::I32 | Sem::U8 | Sem::U16 | Sem::Char | Sem::Str) => true,
            Some(Sem::Named(name, _)) => {
                self.type_names.contains(name) && !self.payload_enums.contains(name)
            }
            _ => false,
        };
        let all_constant = switchable
            && !tests.is_empty()
            && tests
                .iter()
                .all(|test| test.switch_label.is_some() || test.catch_all);
        if all_constant {
            let mut body = format!("switch ({scrutinee}) {{\n");
            for (index, test) in tests.iter().enumerate() {
                if test.catch_all {
                    body.push_str("    default -> ");
                } else {
                    body.push_str(&format!(
                        "    case {} -> ",
                        test.switch_label.as_deref().unwrap_or("null")
                    ));
                }
                self.bindings.push(test.bindings.clone());
                let rendered = self.arm_body(&arms[index].body);
                self.bindings.pop();
                body.push_str(&rendered);
                body.push_str(";\n");
            }
            if !tests.iter().any(|test| test.catch_all) {
                body.push_str(
                    "    default -> throw new AssertionError(\"non-exhaustive match\");\n",
                );
            }
            body.push('}');
            return format!("({body})");
        }
        // Use a real helper so non-exhaustive chains can throw with a stable
        // error instead of leaking an Object-typed `panic(...)` expression.
        // A match used as a statement has unit type and emits plain statements.
        let ret = self.helper_return_kind(expression);
        let context = self.begin_helper(&ret);
        let mut body = String::new();
        let mut has_catch_all = false;
        for (index, test) in tests.iter().enumerate() {
            self.bindings.push(test.bindings.clone());
            let rendered = self.arm_body(&arms[index].body);
            self.bindings.pop();
            let rendered = if ret == "void" {
                format!("        {rendered};\n")
            } else {
                format!("        return ({rendered});\n")
            };
            if test.catch_all {
                has_catch_all = true;
                if index == 0 {
                    body.push_str(&rendered);
                } else {
                    body.push_str("    else {\n");
                    body.push_str(&rendered);
                    body.push_str("    }\n");
                }
                break;
            }
            if index == 0 {
                body.push_str(&format!("    if ({}) {{\n", test.condition));
            } else {
                body.push_str(&format!("    else if ({}) {{\n", test.condition));
            }
            body.push_str(&rendered);
            body.push_str("    }\n");
        }
        if !has_catch_all {
            body.push_str("    throw new AssertionError(\"non-exhaustive match\");\n");
        }
        self.end_helper(context, &ret, body)
    }

    fn arm_body(&mut self, body: &MatchArmBody) -> String {
        match body {
            MatchArmBody::Expr(expression) => self.expression(expression),
            MatchArmBody::Block(block) => match single_expression(block) {
                Some(expression) => self.expression(expression),
                None => self.reject(
                    "NS8021",
                    "multi-statement match arm blocks are not supported by the Java backend",
                ),
            },
        }
    }

    fn match_test(
        &mut self,
        pattern: &Pattern,
        scrutinee: &str,
        scrutinee_type: Option<&str>,
        scrutinee_sem: Option<&Sem>,
    ) -> MatchTest {
        let cast = scrutinee_type.unwrap_or("Object");
        match &pattern.kind {
            PatternKind::Wildcard => MatchTest {
                condition: "true".to_owned(),
                bindings: HashMap::new(),
                switch_label: None,
                catch_all: true,
            },
            PatternKind::Identifier(name) => {
                let mut bindings = HashMap::new();
                bindings.insert(name.clone(), scrutinee.to_owned());
                MatchTest {
                    condition: "true".to_owned(),
                    bindings,
                    switch_label: None,
                    catch_all: true,
                }
            }
            PatternKind::Literal(literal) => {
                let value = self.literal(literal, scrutinee_sem);
                MatchTest {
                    condition: format!("java.util.Objects.equals(({scrutinee}), ({value}))"),
                    bindings: HashMap::new(),
                    switch_label: Some(value),
                    catch_all: false,
                }
            }
            PatternKind::Tuple(patterns) => {
                let mut bindings = HashMap::new();
                let parts = vec!["Object".to_owned(); patterns.len()];
                let tuple_class = match tuple_type(&parts) {
                    Ok(value) => value,
                    Err(error) => self.reject("NS8021", error.message),
                };
                let mut condition = format!("({scrutinee}) instanceof {tuple_class}");
                for (index, inner) in patterns.iter().enumerate() {
                    let field = format!("(({}) ({scrutinee}))._{index}", cast);
                    if let PatternKind::Identifier(name) = &inner.kind {
                        bindings.insert(name.clone(), field);
                    } else {
                        let nested = self.match_test(inner, &field, None, None);
                        condition.push_str(&format!(" && ({})", nested.condition));
                        bindings.extend(nested.bindings);
                    }
                }
                MatchTest {
                    condition,
                    bindings,
                    switch_label: None,
                    catch_all: false,
                }
            }
            PatternKind::Constructor { path, arguments } => {
                let name = path.segments.last().map(String::as_str).unwrap_or("");
                // The checker may annotate an effectful call with its inner
                // type even though Java carries an AstraResult value, so use
                // the runtime class whenever the rendered type is not already
                // the right Option/Result shape.
                let cast = match name {
                    "Some" if !cast.starts_with("AstraOption") => "AstraOption".to_owned(),
                    "Ok" | "Err" if !cast.starts_with("AstraResult") => "AstraResult".to_owned(),
                    _ => cast.to_owned(),
                };
                let (condition, bindings) = match name {
                    "Some" => (
                        format!("(({scrutinee}) instanceof AstraOption && (({cast}) ({scrutinee})).present)"),
                        bind_first(&arguments[..], &format!("(({cast}) ({scrutinee})).unwrap()")),
                    ),
                    "Ok" => (
                        format!("(({scrutinee}) instanceof AstraResult && (({cast}) ({scrutinee})).ok)"),
                        bind_first(&arguments[..], &format!("(({cast}) ({scrutinee})).unwrap()")),
                    ),
                    "Err" => (
                        format!("(({scrutinee}) instanceof AstraResult && !(({cast}) ({scrutinee})).ok)"),
                        bind_first(&arguments[..], &format!("(({cast}) ({scrutinee})).errorValue()")),
                    ),
                    _ => (
                        format!("({scrutinee}) instanceof {}", ident(name)),
                        bind_first(&arguments[..], &format!("(({}) ({scrutinee}))", ident(name))),
                    ),
                };
                MatchTest {
                    condition,
                    bindings,
                    switch_label: None,
                    catch_all: false,
                }
            }
            PatternKind::Variant {
                path,
                variant,
                arguments,
            } => {
                let enum_name = path.segments.last().map(String::as_str).unwrap_or("");
                let key = format!("{enum_name}.{variant}");
                if let Some(class_name) = self.payload_classes.get(&key).cloned() {
                    let fields = self
                        .payload_fields
                        .get(&class_name)
                        .cloned()
                        .unwrap_or_default();
                    let mut bindings = HashMap::new();
                    let mut index = 0;
                    if let Some(patterns) = arguments {
                        for pattern in patterns {
                            if let PatternKind::Identifier(name) = &pattern.kind {
                                if let Some(field) = fields.get(index) {
                                    bindings.insert(
                                        name.clone(),
                                        format!("(({class_name}) ({scrutinee})).{field}"),
                                    );
                                }
                            }
                            index += 1;
                        }
                    }
                    MatchTest {
                        condition: format!("({scrutinee}) instanceof {class_name}"),
                        bindings,
                        switch_label: None,
                        catch_all: false,
                    }
                } else {
                    // When the selector is `Object` (a payload enum), an
                    // unqualified enum constant would not resolve as a label.
                    let label = if cast == "Object" {
                        format!("{}.{}", ident(enum_name), ident(variant))
                    } else {
                        ident(variant)
                    };
                    MatchTest {
                        condition: format!("java.util.Objects.equals(({scrutinee}), {label})"),
                        bindings: HashMap::new(),
                        switch_label: Some(label),
                        catch_all: false,
                    }
                }
            }
        }
    }

    fn call(&mut self, callee: &Expr, arguments: &[Expr]) -> String {
        let callee = match &callee.kind {
            ExprKind::TypeArguments { target, arguments } => {
                if !arguments.is_empty() {
                    self.reject(
                        "NS8021",
                        "explicit type arguments are not supported by the Java backend",
                    );
                }
                target.as_ref()
            }
            _ => callee,
        };
        let rendered: Vec<String> = arguments.iter().map(|e| self.expression(e)).collect();
        if let ExprKind::Identifier(name) = &callee.kind {
            match name.as_str() {
                "Some" => return format!("some({})", rendered.join(", ")),
                "Ok" => return format!("ok({})", rendered.join(", ")),
                "Err" => return format!("err({})", rendered.join(", ")),
                "print" | "println" => {
                    if rendered.len() != 1 {
                        return self.reject(
                            "NS8021",
                            format!("{name} expects exactly one argument in the Java backend"),
                        );
                    }
                    return format!("{name}(({}) )", rendered[0]);
                }
                "assert" => {
                    if rendered.is_empty() {
                        return self.reject("NS8021", "assert expects a condition");
                    }
                    let message = rendered
                        .get(1)
                        .cloned()
                        .unwrap_or_else(|| string_literal("assertion failed"));
                    return format!("assertCond(({}), ({message}))", rendered[0]);
                }
                "panic" | "abort" => {
                    return format!("{name}({})", rendered.first().cloned().unwrap_or_default());
                }
                "dbg" => {
                    return self.reject(
                        "NS8021",
                        "dbg is not supported by the Java backend first slice",
                    );
                }
                _ => {}
            }
            if self.type_names.contains(name) {
                return format!("new {}({})", ident(name), rendered.join(", "));
            }
            if self.foreign_functions.contains(name) {
                return format!("{}({})", ident(name), rendered.join(", "));
            }
            return format!("{}({})", ident(name), rendered.join(", "));
        }
        if let ExprKind::Member { target, member } = &callee.kind {
            if let ExprKind::Identifier(name) = &target.kind {
                if let Some(class_name) = self
                    .payload_classes
                    .get(&format!("{name}.{member}"))
                    .cloned()
                {
                    return format!("new {class_name}({})", rendered.join(", "));
                }
                if self.type_names.contains(name) {
                    return format!("{}.{}({})", ident(name), ident(member), rendered.join(", "));
                }
                if self.foreign_modules.contains(name) {
                    return format!("{}.{}({})", ident(name), ident(member), rendered.join(", "));
                }
                if name == "bytes" && member == "new" {
                    if rendered.len() != 1 {
                        return self.reject("NS8021", "bytes.new expects one length argument");
                    }
                    return format!("bytesNew({})", rendered[0]);
                }
            }
            return self.method_call(target, member, &rendered);
        }
        let target = self.expression(callee);
        format!("(({target})).apply({})", rendered.join(", "))
    }

    fn method_call(&mut self, target: &Expr, member: &str, args: &[String]) -> String {
        let target_sem = self.type_of(target);
        let target = self.expression(target);
        let first = args.first().cloned().unwrap_or_default();
        let second = args.get(1).cloned().unwrap_or_default();
        match member {
            "len" => format!("len(({target}))"),
            "char_count" => format!("charCount(({target}))"),
            "slice" => {
                if args.len() != 2 {
                    return self.reject("NS8021", "slice expects two bounds");
                }
                format!("slice(({target}), ({first}), ({second}))")
            }
            "chars" => format!("chars(({target}))"),
            "bytes" => format!("bytes(({target}))"),
            "is_empty" => match target_sem.as_ref() {
                Some(Sem::Str) | Some(Sem::Bytes) => format!("isEmpty(({target}))"),
                Some(Sem::Array(_))
                | Some(Sem::Slice(_))
                | Some(Sem::FixedArray(_, _))
                | Some(Sem::Map(_, _)) => format!("({target}).isEmpty()"),
                _ => self.reject(
                    "NS8021",
                    "is_empty requires a string, bytes, array, or map receiver",
                ),
            },
            "byte_at" => {
                if args.len() != 1 {
                    return self.reject("NS8021", "byte_at expects one index");
                }
                format!("byteAt(({target}), ({first}))")
            }
            "char_at" => {
                if args.len() != 1 {
                    return self.reject("NS8021", "char_at expects one index");
                }
                format!("charAt(({target}), ({first}))")
            }
            "to_int" => format!("parseInt(({target}))"),
            "is_some" => format!("({target}).isSome()"),
            "is_none" => format!("({target}).isNone()"),
            "unwrap" => format!("({target}).unwrap()"),
            "unwrap_or" => {
                if args.len() != 1 {
                    return self.reject("NS8021", "unwrap_or expects one fallback");
                }
                format!("({target}).unwrapOr(({first}))")
            }
            "is_ok" => format!("({target}).isOk()"),
            "is_err" => format!("({target}).isErr()"),
            "error" => format!("({target}).errorValue()"),
            "checked_add" | "checked_sub" | "checked_mul" | "checked_div" => {
                if args.len() != 1 {
                    return self.reject("NS8021", "checked integer methods expect one operand");
                }
                let helper = match member {
                    "checked_add" => "checkedAdd",
                    "checked_sub" => "checkedSub",
                    "checked_mul" => "checkedMul",
                    _ => "checkedDiv",
                };
                format!("{helper}(({target}), ({first}))")
            }
            "wrapping_add" | "wrapping_sub" | "wrapping_mul" | "wrapping_div" => {
                if args.len() != 1 {
                    return self.reject("NS8021", "wrapping integer methods expect one operand");
                }
                let helper = match member {
                    "wrapping_add" => "wrappingAdd",
                    "wrapping_sub" => "wrappingSub",
                    "wrapping_mul" => "wrappingMul",
                    _ => "wrappingDiv",
                };
                format!("{helper}(({target}), ({first}))")
            }
            "push" => format!("({target}).push(({first}))"),
            "pop" => format!("({target}).pop()"),
            "insert" => format!("({target}).insert(({first}), ({second}))"),
            "get" => {
                if args.len() != 1 {
                    return self.reject("NS8021", "get expects one key or index");
                }
                match target_sem.as_ref() {
                    Some(Sem::Array(_)) | Some(Sem::Slice(_)) | Some(Sem::FixedArray(_, _)) => {
                        format!("({target}).optionGet(({first}))")
                    }
                    Some(Sem::Map(_, _)) => format!("({target}).get(({first}))"),
                    _ => self.reject("NS8021", "get requires an array or map receiver"),
                }
            }
            "remove" => format!("({target}).remove(({first}))"),
            "clear" => format!("({target}).clear()"),
            "contains" | "contains_key" => {
                if args.len() != 1 {
                    return self.reject("NS8021", "contains expects one key");
                }
                if matches!(target_sem.as_ref(), Some(Sem::Map(_, _))) {
                    format!("({target}).containsKey(({first}))")
                } else {
                    self.reject("NS8021", "contains requires a map receiver")
                }
            }
            _ => self.reject(
                "NS8021",
                format!("builtin method '{member}' is not supported by the Java backend"),
            ),
        }
    }

    fn statement(
        &mut self,
        statement: &Stmt,
        indent: usize,
        tail: bool,
        value_context: bool,
    ) -> String {
        let prefix = pad(indent);
        match &statement.kind {
            StmtKind::Let {
                name, ty, value, ..
            } => {
                let name = ident(name);
                let rendered = self.expression(value);
                let declared = ty
                    .as_ref()
                    .map(|ty| self.java_type(ty))
                    .or_else(|| self.type_of(value).map(|ty| self.semantic_type(&ty)))
                    .filter(|ty| ty != "Void" && ty != "void")
                    .unwrap_or_else(|| "var".to_owned());
                if self.locals.iter().any(|scope| scope.contains_key(&name)) {
                    self.reject(
                        "NS8021",
                        "a local shadows a variable captured by a generated helper",
                    );
                    return String::new();
                }
                if let Some(scope) = self.locals.last_mut() {
                    let captured = if declared == "var" {
                        "Object".to_owned()
                    } else {
                        declared.clone()
                    };
                    scope.insert(name.clone(), captured);
                }
                format!("{prefix}{declared} {name} = ({rendered});\n")
            }
            StmtKind::Return { value } => match value {
                Some(value) => {
                    let rendered = self.expression(value);
                    if rendered == "null" {
                        format!("{prefix}return null;\n")
                    } else if self.in_result_fn {
                        format!("{prefix}return ok(({rendered}));\n")
                    } else if self.current_return == "void" {
                        format!("{prefix}({rendered});\n{prefix}return;\n")
                    } else {
                        format!("{prefix}return ({rendered});\n")
                    }
                }
                None if self.in_result_fn => format!("{prefix}return ok(null);\n"),
                // `-> ()` maps to boxed `Void`, so a bare return needs a value.
                None if self.current_return == "Void" => format!("{prefix}return null;\n"),
                None => format!("{prefix}return;\n"),
            },
            StmtKind::Break => format!("{prefix}break;\n"),
            StmtKind::Continue => format!("{prefix}continue;\n"),
            StmtKind::Defer(_) => {
                self.reject(
                    "NS8021",
                    "defer is not supported by the Java backend first slice",
                );
                String::new()
            }
            StmtKind::While { condition, body } => {
                let condition = self.expression(condition);
                format!(
                    "{prefix}while ({condition}) {}",
                    self.block(body, indent, false)
                )
            }
            StmtKind::For {
                binding,
                iterable,
                body,
            } => {
                let binding = ident(binding);
                let binding_type = match self.type_of(iterable).as_ref() {
                    Some(Sem::Range(inner)) => self.semantic_type(inner),
                    Some(Sem::Array(inner))
                    | Some(Sem::Slice(inner))
                    | Some(Sem::FixedArray(inner, _)) => self.semantic_type(inner),
                    _ => "Object".to_owned(),
                };
                self.locals.push(HashMap::new());
                self.locals
                    .last_mut()
                    .expect("scope just pushed")
                    .insert(binding.clone(), binding_type);
                let rendered = match &iterable.kind {
                    ExprKind::Range {
                        start,
                        end,
                        inclusive,
                    } => {
                        let start = self.expression(start);
                        let end = self.expression(end);
                        let index = self.fresh();
                        let step = if *inclusive { "<=" } else { "<" };
                        let mut inner = format!("{prefix}    var {binding} = {index};\n");
                        let last = body.statements.len().saturating_sub(1);
                        for (position, statement) in body.statements.iter().enumerate() {
                            inner.push_str(&self.statement(
                                statement,
                                indent + 2,
                                position == last,
                                false,
                            ));
                        }
                        format!(
                            "{prefix}for (var {index} = ({start}); ({index}) {step} ({end}); {index} = ({index}) + 1) {{\n{inner}{prefix}}}\n"
                        )
                    }
                    _ => {
                        let iterable = self.expression(iterable);
                        let mut inner = String::new();
                        let last = body.statements.len().saturating_sub(1);
                        for (position, statement) in body.statements.iter().enumerate() {
                            inner.push_str(&self.statement(
                                statement,
                                indent + 1,
                                position == last,
                                false,
                            ));
                        }
                        format!(
                            "{prefix}for (var {binding} : ({iterable})) {{\n{inner}{prefix}}}\n"
                        )
                    }
                };
                self.locals.pop();
                rendered
            }
            StmtKind::Expr(expression) => {
                if !tail || !value_context {
                    if let ExprKind::If {
                        condition,
                        then_branch,
                        else_branch,
                    } = &expression.kind
                    {
                        return self.if_statement(
                            condition,
                            then_branch,
                            else_branch.as_ref(),
                            indent,
                        );
                    }
                }
                let rendered = self.expression(expression);
                if rendered == "null" {
                    return format!("{prefix};\n");
                }
                if tail && value_context {
                    if self.in_result_fn {
                        format!("{prefix}return ok(({rendered}));\n")
                    } else if self.current_return != "void" {
                        format!("{prefix}return ({rendered});\n")
                    } else {
                        format!("{prefix}{rendered};\n")
                    }
                } else {
                    format!("{prefix}{rendered};\n")
                }
            }
            StmtKind::Scoped(scoped) => {
                if scoped.annotation.value == "manual" {
                    return self.reject(
                        "NS8001",
                        "@memory(manual) is not supported by the Java backend",
                    );
                }
                let mut out = String::new();
                let last = scoped.statements.len().saturating_sub(1);
                for (position, statement) in scoped.statements.iter().enumerate() {
                    out.push_str(&self.statement(
                        statement,
                        indent,
                        tail && position == last,
                        value_context,
                    ));
                }
                out
            }
        }
    }

    fn block(
        &mut self,
        block: &astra_core::ast::Block,
        indent: usize,
        value_context: bool,
    ) -> String {
        let mut out = String::from("{\n");
        let last = block.statements.len().saturating_sub(1);
        for (position, statement) in block.statements.iter().enumerate() {
            out.push_str(&self.statement(statement, indent + 1, position == last, value_context));
        }
        out.push_str(&pad(indent));
        out.push_str("}\n");
        out
    }

    fn script(&mut self, script: &ScriptBlock) -> String {
        self.reject(
            "NS8021",
            format!(
                "@script:{} is not supported by the Java backend first slice",
                script.language
            ),
        )
    }

    fn item(&mut self, item: &Item) -> String {
        match &item.kind {
            ItemKind::Import(_) => self.reject(
                "NS8021",
                "cross-module imports are not supported by the Java backend first slice",
            ),
            ItemKind::Export(export) => match &export.form {
                astra_core::ast::ExportForm::DefaultFunction(function) => {
                    self.function(function, function.name == "main")
                }
                _ => self.reject(
                    "NS8021",
                    "export lists, re-exports, and default values are not supported by the Java backend",
                ),
            },
            ItemKind::Function(function) => self.function(function, function.name == "main"),
            ItemKind::Struct(declaration) => {
                let name = ident(&declaration.name);
                let generics = generic_parameters(&declaration.type_parameters);
                match &declaration.fields {
                    StructFields::Named(fields) => {
                        let rendered: Vec<String> = fields
                            .iter()
                            .map(|field| {
                                format!(
                                    "    public {} {};",
                                    self.java_type(&field.ty),
                                    ident(&field.name)
                                )
                            })
                            .collect();
                        let constructor: Vec<String> = fields
                            .iter()
                            .map(|field| format!("        this.{0} = {0};", ident(&field.name)))
                            .collect();
                        let params: Vec<String> = fields
                            .iter()
                            .map(|field| {
                                format!("{} {}", self.java_type(&field.ty), ident(&field.name))
                            })
                            .collect();
                        format!(
                            "    public static final class {name}{generics} {{\n{}\n    public {name}({}) {{\n{}\n    }}\n    }}\n",
                            rendered.join("\n"),
                            params.join(", "),
                            constructor.join("\n")
                        )
                    }
                    StructFields::Tuple(fields) => {
                        let rendered: Vec<String> = fields
                            .iter()
                            .enumerate()
                            .map(|(index, ty)| {
                                format!("    public final {} _{index};", self.java_type(ty))
                            })
                            .collect();
                        let params: Vec<String> = fields
                            .iter()
                            .enumerate()
                            .map(|(index, ty)| format!("{} _{index}", self.java_type(ty)))
                            .collect();
                        let assigns: Vec<String> = (0..fields.len())
                            .map(|index| format!("        this._{0} = _{0};", index))
                            .collect();
                        format!(
                            "    public static final class {name}{generics} {{\n{}\n    public {name}({}) {{\n{}\n    }}\n    }}\n",
                            rendered.join("\n"),
                            params.join(", "),
                            assigns.join("\n")
                        )
                    }
                }
            }
            ItemKind::Enum(declaration) => {
                let name = ident(&declaration.name);
                let generics = generic_parameters(&declaration.type_parameters);
                let mut constants: Vec<String> = declaration
                    .variants
                    .iter()
                    .map(|variant| ident(&variant.name))
                    .collect();
                if constants.is_empty() {
                    constants.push("__ASTRA_EMPTY".to_owned());
                }
                let mut payloads = String::new();
                for variant in &declaration.variants {
                    if let Some(fields) = &variant.fields {
                        if fields.is_empty() {
                            continue;
                        }
                        let class_name =
                            format!("{}_{}", ident(&declaration.name), ident(&variant.name));
                        let declarations: Vec<String> = fields
                            .iter()
                            .enumerate()
                            .map(|(index, field)| {
                                format!(
                                    "        public final {} {};",
                                    self.java_type(&field.ty),
                                    ident(field.name.as_deref().unwrap_or(&format!("_{index}")))
                                )
                            })
                            .collect();
                        let params: Vec<String> = fields
                            .iter()
                            .enumerate()
                            .map(|(index, field)| {
                                format!(
                                    "{} {}",
                                    self.java_type(&field.ty),
                                    ident(field.name.as_deref().unwrap_or(&format!("_{index}")))
                                )
                            })
                            .collect();
                        let assigns: Vec<String> = fields
                            .iter()
                            .enumerate()
                            .map(|(index, field)| {
                                let field_name =
                                    ident(field.name.as_deref().unwrap_or(&format!("_{index}")));
                                format!("            this.{field_name} = {field_name};")
                            })
                            .collect();
                        payloads.push_str(&format!(
                            "        public static final class {class_name} {{\n            public final {name} tag = {name}.{};\n{}\n            public {class_name}({}) {{\n{}\n            }}\n        }}\n",
                            ident(&variant.name),
                            declarations.join("\n"),
                            params.join(", "),
                            assigns.join("\n")
                        ));
                    }
                }
                format!(
                    "    public enum {name}{generics} {{\n        {}{}\n{}\n    }}\n",
                    constants.join(",\n        "),
                    if payloads.is_empty() { "" } else { ";" },
                    payloads
                )
            }
            ItemKind::Constant(declaration) => {
                let name = ident(&declaration.name);
                let ty = self.java_type(&declaration.ty);
                let value = self.expression(&declaration.value);
                format!("    public static final {ty} {name} = ({value});\n")
            }
            ItemKind::TypeAlias(_) => String::new(),
            ItemKind::ForeignModule(declaration) => {
                let module = ident(&declaration.name);
                let mut functions = Vec::new();
                for function in &declaration.functions {
                    let name = ident(&function.name);
                    let params: Vec<String> = function
                        .parameters
                        .iter()
                        .map(|parameter| {
                            format!(
                                "{} {}",
                                self.java_type(&parameter.ty),
                                ident(&parameter.name)
                            )
                        })
                        .collect();
                    let return_type =
                        self.function_return(&function.return_type, &function.error_set);
                    functions.push(format!(
                        "        public static native {return_type} {name}({});",
                        params.join(", ")
                    ));
                }
                format!(
                    "    public static final class {module} {{\n{}\n    }}\n",
                    functions.join("\n")
                )
            }
            ItemKind::ScriptBlock(script) => self.script(script),
            ItemKind::ScopedItems(scoped) => {
                if scoped.annotation.value == "manual" {
                    return self.reject(
                        "NS8001",
                        "@memory(manual) is not supported by the Java backend",
                    );
                }
                let mut out = String::new();
                for item in &scoped.items {
                    out.push_str(&self.item(item));
                }
                out
            }
        }
    }

    fn function(&mut self, function: &astra_core::ast::FunctionDecl, is_main: bool) -> String {
        if is_main {
            self.validate_main(function);
        }
        let name = if is_main {
            "astra_main".to_owned()
        } else {
            ident(&function.name)
        };
        let generics = generic_parameters(&function.type_parameters);
        let params: Vec<String> = function
            .parameters
            .iter()
            .map(|parameter| {
                format!(
                    "{} {}",
                    self.java_type(&parameter.ty),
                    ident(&parameter.name)
                )
            })
            .collect();
        let return_type = self.function_return(&function.return_type, &function.error_set);
        let previous_return = self.current_return.clone();
        let previous_result = self.in_result_fn;
        self.current_return = return_type.clone();
        self.in_result_fn = !function.error_set.is_empty();
        self.locals.push(HashMap::new());
        for parameter in &function.parameters {
            let ty = self.java_type(&parameter.ty);
            self.locals
                .last_mut()
                .expect("scope just pushed")
                .insert(ident(&parameter.name), ty);
        }
        let mut body = self.block(&function.body, 1, return_type != "void");

        let fallback = if self.in_result_fn {
            "        return ok(null);\n"
        } else if return_type != "void" {
            "        return null;\n"
        } else {
            ""
        };
        if !function_returns(&function.body) && !fallback.is_empty() {
            body.insert_str(body.len() - 2, fallback);
        }

        let body = if self.in_result_fn {
            let mut wrapped = String::from("    try {\n");
            for line in body.lines() {
                wrapped.push_str("    ");
                wrapped.push_str(line);
                wrapped.push('\n');
            }
            wrapped.push_str(&format!(
                "    }} catch (AstraPropagate __astra_error) {{\n        return err(({}) __astra_error.error);\n    }}\n",
                self.path_type(&function.error_set[0])
            ));
            wrapped
        } else {
            body
        };
        self.locals.pop();
        self.current_return = previous_return;
        self.in_result_fn = previous_result;
        format!(
            "    public static {return_type} {name}{generics}({}) {{\n{body}    }}\n",
            params.join(", ")
        )
    }

    fn validate_main(&mut self, function: &astra_core::ast::FunctionDecl) {
        if !function.parameters.is_empty() {
            self.reject("NS8021", "main must not take parameters");
        }
        if !function.error_set.is_empty() {
            self.reject("NS8021", "main must not have error effects");
        }
        let returns_i32 = matches!(
            function.return_type.as_ref(),
            Some(ty) if matches!(&ty.kind, TypeKind::Path(path)
                if path.segments.last().map(String::as_str) == Some("i32") && path.arguments.is_empty())
        );
        if !returns_i32 {
            self.reject("NS8021", "main must return i32");
        }
    }

    fn emit(mut self) -> Result<GeneratedJava, BackendError> {
        // Resolve aliases after all type names are known.
        let alias_names: Vec<String> = self.type_aliases.keys().cloned().collect();
        let mut aliases = Vec::new();
        for name in alias_names {
            let ty = self
                .module
                .ast
                .items
                .iter()
                .find_map(|item| match &item.kind {
                    ItemKind::TypeAlias(decl) if decl.name == name => Some(decl.ty.clone()),
                    _ => None,
                })
                .map(|ty| self.java_type(&ty))
                .unwrap_or_else(|| "Object".to_owned());
            aliases.push((name, ty));
        }
        for (name, ty) in aliases {
            self.type_aliases.insert(name, ty);
        }

        let mut body = String::new();
        for item in &self.module.ast.items {
            body.push_str(&self.item(item));
        }

        let mains = main_functions(&self.module.ast.items);
        if mains.len() > 1 {
            self.reject("NS8021", "only one main function may be emitted");
        }
        for function in &mains {
            self.validate_main(function);
        }
        let main_wrapper = if !mains.is_empty() {
            format!(
                "    public static void main(String[] args) {{\n        {}.astra_main();\n    }}\n",
                self.class_name
            )
        } else {
            String::new()
        };

        if let Some(error) = self.rejects.first() {
            return Err(error.clone());
        }

        let helpers = self.helpers.join("");
        let source = format!(
            "// Generated by astra-codegen-java. Do not edit.\n// module: {}\n\n@SuppressWarnings({{\"unchecked\", \"rawtypes\"}})\npublic final class {} {{\n{}{}{}{}}}\n",
            self.module.name,
            self.class_name,
            PRELUDE,
            helpers,
            body,
            main_wrapper
        );
        let manifest = format!(
            "{{\n  \"target\": \"{}\",\n  \"module\": \"{}\",\n  \"source\": \"{}.java\",\n  \"class\": \"{}\",\n  \"runtime\": \"embedded\"\n}}\n",
            TARGET, self.module.name, self.class_name, self.class_name
        );
        Ok(GeneratedJava {
            source,
            manifest,
            target: TARGET.to_owned(),
        })
    }
}

struct HelperContext {
    index: String,
    params: String,
    args: String,
    previous_result: bool,
    previous_return: String,
}

struct MatchTest {
    condition: String,
    bindings: HashMap<String, String>,
    switch_label: Option<String>,
    catch_all: bool,
}

fn bind_first(patterns: &[Pattern], value: &str) -> HashMap<String, String> {
    let mut bindings = HashMap::new();
    if let Some(pattern) = patterns.first() {
        if let PatternKind::Identifier(name) = &pattern.kind {
            bindings.insert(name.clone(), value.to_owned());
        }
    }
    bindings
}

fn single_expression(block: &astra_core::ast::Block) -> Option<&Expr> {
    if block.statements.len() == 1 {
        if let StmtKind::Expr(expression) = &block.statements[0].kind {
            return Some(expression);
        }
    }
    None
}

fn returns_value(block: &astra_core::ast::Block) -> bool {
    block.statements.last().is_some_and(|statement| {
        matches!(
            statement.kind,
            StmtKind::Return { .. } | StmtKind::Expr(_) | StmtKind::Scoped(_)
        )
    })
}

fn function_returns(block: &astra_core::ast::Block) -> bool {
    block.statements.last().is_some_and(|statement| {
        matches!(
            statement.kind,
            StmtKind::Return { .. } | StmtKind::Expr(_) | StmtKind::Scoped(_)
        )
    })
}

fn generic_parameters(parameters: &[String]) -> String {
    if parameters.is_empty() {
        String::new()
    } else {
        format!(
            "<{}>",
            parameters
                .iter()
                .map(|name| ident(name))
                .collect::<Vec<_>>()
                .join(", ")
        )
    }
}

fn module_stem(name: &str) -> String {
    let last = name.rsplit('.').next().unwrap_or("astra_module");
    if last.chars().all(|ch| ch.is_ascii_alphanumeric()) && !last.is_empty() {
        let mut out = last.to_owned();
        if out.as_bytes()[0].is_ascii_digit() {
            out.insert(0, 'A');
        }
        if is_java_keyword(&out) || is_java_keyword(&out.to_lowercase()) {
            out.push('_');
        }
        return out;
    }
    // Non-ASCII or punctuated module names must not collapse onto one another.
    let mut out: String = last
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '_' })
        .collect();
    if out.is_empty() || out.as_bytes()[0].is_ascii_digit() {
        out.insert(0, 'A');
    }
    if is_java_keyword(&out) || is_java_keyword(&out.to_lowercase()) {
        out.push('_');
    }
    format!("{out}_{:016x}", ident_hash(last))
}

pub fn emit(module: &JavaModule) -> Result<GeneratedJava, BackendError> {
    Emitter::new(module).emit()
}
