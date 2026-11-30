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

fn ident(name: &str) -> String {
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
    if is_java_keyword(&out) {
        out.insert(0, '_');
    }
    out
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

/// Java has no integer literal suffixes; strip Astra's type suffix.
fn numeric_literal(text: &str) -> String {
    const SUFFIXES: &[&str] = &[
        "usize", "isize", "i128", "u128", "i64", "u64", "i32", "u32", "i16", "u16", "i8", "u8",
        "f64", "f32",
    ];
    let mut out = text.trim().to_owned();
    for suffix in SUFFIXES {
        if out.len() > suffix.len() && out.ends_with(suffix) {
            let prefix = &out[..out.len() - suffix.len()];
            if prefix.chars().all(|c| {
                c.is_ascii_digit()
                    || c == '_'
                    || c == '.'
                    || c == 'x'
                    || c == 'X'
                    || c == 'e'
                    || c == 'E'
                    || c == '+'
                    || c == '-'
                    || c == 'a'
                    || c == 'b'
                    || c == 'c'
                    || c == 'd'
                    || c == 'f'
                    || c == 'A'
                    || c == 'B'
                    || c == 'C'
                    || c == 'D'
                    || c == 'F'
            }) {
                out = prefix.to_owned();
                break;
            }
        }
    }
    if out.contains('.') || out.contains('e') || out.contains('E') {
        if let Some(index) = out.find('f') {
            out.insert(index + 1, 'f');
        } else if !out.contains('f')
            && !out.contains('F')
            && !out.contains('d')
            && !out.contains('D')
        {
            // A plain decimal literal is already a Java double.
        }
    }
    out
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

fn tuple_ctor(parts: &[String]) -> String {
    match parts.len() {
        0 => "AstraUnit.INSTANCE".to_owned(),
        1 => format!("new AstraTuple1<{}>", parts[0]),
        2 => format!("new AstraTuple2<{}, {}>", parts[0], parts[1]),
        3 => format!("new AstraTuple3<{}, {}, {}>", parts[0], parts[1], parts[2]),
        _ => format!(
            "new AstraTuple4<{}, {}, {}, {}>",
            parts[0], parts[1], parts[2], parts[3]
        ),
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
                                let class_name = format!("{}_{}", decl.name, variant.name);
                                let qualified = format!("{}.{}", decl.name, class_name);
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
            rejects: Vec::new(),
            temporaries: 0,
            in_result_fn: false,
            current_return: "void".to_owned(),
            bindings: Vec::new(),
            class_name: module_stem(&module.name),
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
                tuple_type(&parts).unwrap_or_else(|_| "Object".to_owned())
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

    fn literal(&mut self, literal: &Literal) -> String {
        match literal {
            Literal::Integer(text) => numeric_literal(text),
            Literal::Float(text) => numeric_literal(text),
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
            ExprKind::Literal(literal) => self.literal(literal),
            ExprKind::Identifier(name) => ident(name),
            ExprKind::Unary { operator, operand } => {
                let operand = self.expression(operand);
                match operator {
                    UnaryOp::Negate => format!("(-({operand}))"),
                    UnaryOp::Not => format!("(!({operand}))"),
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
                format!("(({lhs}) {symbol} ({rhs}))")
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
            ExprKind::TypeArguments { target, .. } => self.expression(target),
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
                format!("{}({})", tuple_ctor(&types), values.join(", "))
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
            ExprKind::Match { value, arms } => self.match_expression(value, arms),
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
        let rendered: Vec<String> = fields
            .iter()
            .map(|field| self.expression(&field.value))
            .collect();
        let mut by_name = BTreeMap::new();
        for (field, value) in fields.iter().zip(rendered.iter()) {
            by_name.insert(field.name.clone(), value.clone());
        }
        let values: Vec<String> = ordered
            .iter()
            .filter_map(|field| by_name.get(field).cloned())
            .collect();
        let values = if values.len() == rendered.len() {
            values
        } else {
            rendered
        };
        let parameter_count = self.generic_counts.get(name).copied().unwrap_or(0);
        let generics = if parameter_count == 0 {
            String::new()
        } else {
            let mut types: Vec<String> = values
                .iter()
                .map(|value| match self.infer_expr_type(value) {
                    Some(ty) => ty,
                    None => "Object".to_owned(),
                })
                .collect();
            types.resize(parameter_count, "Object".to_owned());
            format!("<{}>", types.join(", "))
        };
        format!("new {}{}({})", ident(name), generics, values.join(", "))
    }

    /// Best-effort type used to instantiate generic constructors. Most structs
    /// in the first slice are non-generic, so `Object` is a safe fallback.
    fn infer_expr_type(&mut self, rendered: &str) -> Option<String> {
        if rendered.chars().all(|ch| ch.is_ascii_digit()) {
            return Some("Integer".to_owned());
        }
        if rendered == "true" || rendered == "false" {
            return Some("Boolean".to_owned());
        }
        if rendered.starts_with('"') {
            return Some("String".to_owned());
        }
        None
    }

    fn map_literal(&mut self, entries: &[MapEntry], expression: &Expr) -> String {
        let ret = self
            .type_of(expression)
            .map(|ty| self.semantic_type(&ty))
            .filter(|value| value.starts_with("AstraMap<"))
            .unwrap_or_else(|| "AstraMap<Object, Object>".to_owned());
        let index = self.fresh();
        let mut body = format!("    {ret} map = new {ret}();\n");
        for entry in entries {
            let key = self.expression(&entry.key);
            let value = self.expression(&entry.value);
            body.push_str(&format!("    map.insert(({key}), ({value}));\n"));
        }
        body.push_str("    return map;\n");
        self.helpers.push(format!(
            "    private static {ret} {index}() {{\n{body}    }}\n"
        ));
        format!("{index}()")
    }

    fn block_helper(&mut self, block: &astra_core::ast::Block, expression: &Expr) -> String {
        let ret = self.helper_return_type(expression);
        let index = self.fresh();
        let mut body = String::new();
        let last = block.statements.len().saturating_sub(1);
        for (position, statement) in block.statements.iter().enumerate() {
            body.push_str(&self.statement(statement, 2, position == last, ret != "void"));
        }
        if ret != "void" && !returns_value(block) {
            body.push_str(&pad(2));
            body.push_str("return null;\n");
        }
        self.helpers.push(format!(
            "    private static {ret} {index}() {{\n{body}    }}\n"
        ));
        format!("{index}()")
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
        let ret = self.helper_return_type(expression);
        let index = self.fresh();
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
        if ret != "void" {
            body.push_str("        return null;\n");
        }
        body.push_str("    }\n");
        self.helpers.push(format!(
            "    private static {ret} {index}() {{\n{body}    }}\n"
        ));
        format!("{index}()")
    }

    /// Emits a Java switch expression when every arm is a constant pattern,
    /// otherwise a nested ternary chain with `instanceof` tests.
    fn match_expression(&mut self, value: &Expr, arms: &[astra_core::ast::MatchArm]) -> String {
        let scrutinee = self.expression(value);
        let scrutinee_type = self.type_of(value).map(|ty| self.semantic_type(&ty));
        let mut tests: Vec<MatchTest> = Vec::new();
        for arm in arms {
            tests.push(self.match_test(&arm.pattern, &scrutinee, scrutinee_type.as_deref()));
        }
        let all_constant = !tests.is_empty()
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
                body.push_str("    default -> panic(\"non-exhaustive match\") ;\n");
            }
            body.push('}');
            return format!("({body})");
        }
        let mut out = String::new();
        let mut opened = 0usize;
        let mut has_catch_all = false;
        for (index, test) in tests.iter().enumerate() {
            self.bindings.push(test.bindings.clone());
            let rendered = self.arm_body(&arms[index].body);
            self.bindings.pop();
            if test.catch_all {
                out.push_str(&rendered);
                has_catch_all = true;
                break;
            }
            out.push_str(&format!("(({}) ? ({}) : ", test.condition, rendered));
            opened += 1;
        }
        if !has_catch_all {
            out.push_str("panic(\"non-exhaustive match\")");
        }
        for _ in 0..opened {
            out.push(')');
        }
        format!("({out})")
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
                let value = self.literal(literal);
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
                let tuple_class = tuple_type(&parts).unwrap_or_else(|_| "AstraUnit".to_owned());
                let mut condition = format!("({scrutinee}) instanceof {tuple_class}");
                for (index, inner) in patterns.iter().enumerate() {
                    let field = format!("(({}) ({scrutinee}))._{index}", cast);
                    if let PatternKind::Identifier(name) = &inner.kind {
                        bindings.insert(name.clone(), field);
                    } else {
                        let nested = self.match_test(inner, &field, None);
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
                let cast = if cast == "Object" {
                    match name {
                        "Some" => "AstraOption<Object>".to_owned(),
                        "Ok" | "Err" => "AstraResult<Object, Object>".to_owned(),
                        _ => cast.to_owned(),
                    }
                } else {
                    cast.to_owned()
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
                    MatchTest {
                        condition: format!(
                            "java.util.Objects.equals(({scrutinee}), {}.{})",
                            ident(enum_name),
                            ident(variant)
                        ),
                        bindings: HashMap::new(),
                        switch_label: Some(ident(variant)),
                        catch_all: false,
                    }
                }
            }
        }
    }

    fn call(&mut self, callee: &Expr, arguments: &[Expr]) -> String {
        let callee = match &callee.kind {
            ExprKind::TypeArguments { target, .. } => target.as_ref(),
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
        let target = self.expression(target);
        let first = args.first().cloned().unwrap_or_default();
        let second = args.get(1).cloned().unwrap_or_default();
        match member {
            "len" => format!("len(({target}))"),
            "slice" => {
                if args.len() != 2 {
                    return self.reject("NS8021", "slice expects two bounds");
                }
                format!("slice(({target}), ({first}), ({second}))")
            }
            "chars" => format!("chars(({target}))"),
            "char_count" => format!("charCount(({target}))"),
            "bytes" => format!("bytes(({target}))"),
            "byte_at" => format!("byteAt(({target}), ({first}))"),
            "char_at" => format!("charAt(({target}), ({first}))"),
            "to_int" => format!("parseInt(({target}))"),
            "checked_add" => format!("checkedAdd(({target}), ({first}))"),
            "checked_sub" => format!("checkedSub(({target}), ({first}))"),
            "wrapping_add" => format!("(({target}) + ({first}))"),
            "wrapping_sub" => format!("(({target}) - ({first}))"),
            "push" => format!("({target}).push(({first}))"),
            "pop" => format!("({target}).pop()"),
            "insert" => format!("({target}).insert(({first}), ({second}))"),
            "get" => format!("({target}).get(({first}))"),
            "remove" => format!("({target}).remove(({first}))"),
            "clear" => format!("({target}).clear()"),
            "contains_key" => format!("({target}).containsKey(({first}))"),
            _ => format!("({target}).{}({})", ident(member), args.join(", ")),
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
                format!("{prefix}{declared} {name} = ({rendered});\n")
            }
            StmtKind::Return { value } => match value {
                Some(value) => {
                    let rendered = self.expression(value);
                    if self.in_result_fn {
                        format!("{prefix}return ok(({rendered}));\n")
                    } else if self.current_return == "void" {
                        format!("{prefix}({rendered});\n{prefix}return;\n")
                    } else {
                        format!("{prefix}return ({rendered});\n")
                    }
                }
                None if self.in_result_fn => format!("{prefix}return ok(null);\n"),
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
                match &iterable.kind {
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
                }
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
                    self.function(function, false)
                }
                _ => String::new(),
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
                        let class_name = format!("{}_{}", declaration.name, variant.name);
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
                    if constants.len() == 1 { "" } else { ";" },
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
        self.current_return = previous_return;
        self.in_result_fn = previous_result;
        format!(
            "    public static {return_type} {name}{generics}({}) {{\n{body}    }}\n",
            params.join(", ")
        )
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

        let has_main = self.module.ast.items.iter().any(
            |item| matches!(&item.kind, ItemKind::Function(function) if function.name == "main"),
        );
        let main_wrapper = if has_main {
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
    out
}

pub fn emit(module: &JavaModule) -> Result<GeneratedJava, BackendError> {
    Emitter::new(module).emit()
}
