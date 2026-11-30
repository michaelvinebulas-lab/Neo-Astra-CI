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
    Err   error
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

func astraErr[T any](err error) astraResult[T] { return astraResult[T]{Err: err} }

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
fn local(name: &str) -> String {
    let out = sanitize(name);
    if is_go_keyword(&out) {
        format!("{out}_")
    } else {
        out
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

/// C spelling of an Astra type, used in cgo foreign declarations.
fn c_type(ty: &Type) -> String {
    match &ty.kind {
        TypeKind::Path(path) => {
            let name = path.segments.last().map(String::as_str).unwrap_or("");
            match name {
                "i8" => "int8_t".into(),
                "i16" => "int16_t".into(),
                "i32" => "int32_t".into(),
                "i64" => "int64_t".into(),
                "u8" => "uint8_t".into(),
                "u16" => "uint16_t".into(),
                "u32" => "uint32_t".into(),
                "u64" => "uint64_t".into(),
                "usize" | "isize" => "intptr_t".into(),
                "f32" => "float".into(),
                "f64" => "double".into(),
                "bool" => "bool".into(),
                "char" => "int32_t".into(),
                "str" => "const char*".into(),
                "bytes" => "const uint8_t*".into(),
                "Unit" | "unit" => "void".into(),
                _ => exported(name),
            }
        }
        TypeKind::Array(_) | TypeKind::FixedArray(_, _) => "void*".into(),
        TypeKind::Map(_, _) | TypeKind::Tuple(_) | TypeKind::Function { .. } => "void*".into(),
        TypeKind::Unit => "void".into(),
    }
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

fn module_stem(name: &str) -> String {
    let last = name.rsplit('.').next().unwrap_or("astra_module");
    let mut out = sanitize(last);
    if out == "_" {
        out = "astra_module".to_owned();
    }
    out
}

struct Emitter<'a> {
    module: &'a GoModule,
    /// Expression span to checked semantic type.
    annotations: HashMap<(usize, usize), astra_core::types::Type>,
    type_names: BTreeSet<String>,
    enum_names: BTreeSet<String>,
    foreign_modules: BTreeSet<String>,
    foreign_functions: BTreeSet<String>,
    function_names: BTreeSet<String>,
    /// Sorted cgo declarations; a `BTreeSet` keeps emission deterministic.
    cgo_declarations: BTreeSet<String>,
    rejects: Vec<BackendError>,
    main_return: Option<String>,
    in_error_fn: bool,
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
        let mut function_names = BTreeSet::new();
        for item in &module.ast.items {
            match &item.kind {
                ItemKind::Struct(decl) => {
                    type_names.insert(decl.name.clone());
                }
                ItemKind::Enum(decl) => {
                    type_names.insert(decl.name.clone());
                    enum_names.insert(decl.name.clone());
                }
                ItemKind::TypeAlias(decl) => {
                    type_names.insert(decl.name.clone());
                }
                ItemKind::Function(decl) => {
                    function_names.insert(decl.name.clone());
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
            enum_names,
            foreign_modules,
            foreign_functions,
            function_names,
            cgo_declarations: BTreeSet::new(),
            rejects: Vec::new(),
            main_return: None,
            in_error_fn: false,
            temporaries: 0,
        }
    }

    fn reject(&mut self, code: &'static str, message: impl Into<String>) -> String {
        self.rejects.push(BackendError::new(code, message.into()));
        "nil".to_owned()
    }

    fn fresh(&mut self) -> String {
        self.temporaries += 1;
        format!("__astra_tmp_{}", self.temporaries)
    }

    fn type_of(&self, expression: &Expr) -> Option<astra_core::types::Type> {
        self.annotations
            .get(&(expression.span.start, expression.span.end))
            .cloned()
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
            Sem::Usize | Sem::Isize => "int".into(),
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
            Sem::Function(_) | Sem::Error | Sem::Unknown => "interface{}".into(),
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

    /// A pattern rendered as a Go `switch` label.
    fn pattern_label(&mut self, pattern: &Pattern) -> String {
        match &pattern.kind {
            PatternKind::Wildcard => "default".to_owned(),
            PatternKind::Identifier(name) => local(name),
            PatternKind::Literal(literal) => self.literal(literal),
            PatternKind::Tuple(patterns) => {
                let parts: Vec<String> = patterns
                    .iter()
                    .map(|pattern| self.pattern_label(pattern))
                    .collect();
                format!("astraTuple{}({})", parts.len(), parts.join(", "))
            }
            PatternKind::Constructor { path, arguments: _ } => {
                let name = path.segments.last().map(String::as_str).unwrap_or("");
                format!("astraTag{}", exported(name))
            }
            PatternKind::Variant { path, variant, .. } => {
                let name = path.segments.last().map(String::as_str).unwrap_or("");
                format!("{}Tag{}", exported(name), exported(variant))
            }
        }
    }

    /// Binds names introduced by a variant/constructor pattern.
    fn pattern_bindings(&mut self, patterns: &[Pattern], subject: &str, indent: usize) -> String {
        let mut out = String::new();
        for (index, pattern) in patterns.iter().enumerate() {
            match &pattern.kind {
                PatternKind::Identifier(name) => {
                    let field = if patterns.len() == 1 {
                        format!("{subject}.Value")
                    } else {
                        format!("{subject}.Value.F{index}")
                    };
                    out.push_str(&format!("{}{} := {}\n", pad(indent), local(name), field));
                }
                PatternKind::Tuple(nested) => {
                    out.push_str(&self.pattern_bindings(
                        nested,
                        &format!("{subject}.F{index}"),
                        indent,
                    ));
                }
                _ => {}
            }
        }
        out
    }

    fn match_expr(&mut self, value: &Expr, arms: &[MatchArm], whole: &Expr) -> String {
        if arms.iter().any(|arm| {
            !matches!(arm.pattern.kind, PatternKind::Wildcard | PatternKind::Literal(_))
        }) {
            return self.reject(
                "NS8021",
                "pattern matching beyond literals and wildcards is not supported by the Go backend first slice",
            );
        }
        let return_type = self
            .type_of(whole)
            .map(|ty| self.semantic_type(&ty))
            .unwrap_or_else(|| "interface{}".to_owned());
        let fallback = zero_value(&return_type);
        let subject = self.fresh();
        let rendered_value = self.expression(value);
        let tagged = arms.iter().any(|arm| {
            matches!(
                arm.pattern.kind,
                PatternKind::Variant { .. } | PatternKind::Constructor { .. }
            )
        });
        let mut lines = vec![
            format!("func() {return_type} {{"),
            format!("    {subject} := {rendered_value}"),
            format!(
                "    switch {}{} {{",
                subject,
                if tagged { ".Tag" } else { "" }
            ),
        ];
        let mut has_default = false;
        for arm in arms {
            let label = self.pattern_label(&arm.pattern);
            if label == "default" {
                has_default = true;
                lines.push("    default:".to_owned());
            } else {
                lines.push(format!("    case {label}:"));
            }
            let bindings = match &arm.pattern.kind {
                PatternKind::Variant {
                    arguments: Some(args),
                    ..
                }
                | PatternKind::Constructor {
                    arguments: args, ..
                } => self.pattern_bindings(args, &subject, 2),
                _ => String::new(),
            };
            if !bindings.is_empty() {
                lines.push(bindings.trim_end_matches('\n').to_owned());
            }
            let body = match &arm.body {
                MatchArmBody::Expr(expression) => {
                    let rendered = self.expression(expression);
                    format!("        return {rendered}")
                }
                MatchArmBody::Block(block) => self.block_value(block, 2),
            };
            lines.push(body);
        }
        if !has_default {
            lines.push("    default:".to_owned());
        }
        lines.push(format!("        return {fallback}"));
        lines.push("    }".to_owned());
        lines.push("}()".to_owned());
        lines.join("\n")
    }

    fn expression(&mut self, expression: &Expr) -> String {
        match &expression.kind {
            ExprKind::Literal(literal) => self.literal(literal),
            ExprKind::Identifier(name) => match name.as_str() {
                "None" => "astraNone[interface{}]()".to_owned(),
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
                let lhs = self.expression(target);
                let rhs = self.expression(value);
                format!("{lhs} = {rhs}")
            }
            ExprKind::Call { callee, arguments } => self.call(callee, arguments),
            ExprKind::Index { target, index } => {
                let target = self.expression(target);
                let index = self.expression(index);
                format!("({target})[{index}]")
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
            ExprKind::Propagate(_) => self.reject(
                "NS8021",
                "the propagate operator is not supported by the Go backend first slice",
            ),
            ExprKind::Array(elements) => {
                let go_type = self
                    .type_of(expression)
                    .map(|ty| self.semantic_type(&ty))
                    .filter(|ty| ty.starts_with('['))
                    .unwrap_or_else(|| "[]interface{}".to_owned());
                let parts: Vec<String> = elements.iter().map(|e| self.expression(e)).collect();
                format!("{go_type}{{{}}}", parts.join(", "))
            }
            ExprKind::Map(entries) => self.map_literal(entries, expression),
            ExprKind::Tuple(elements) => {
                let args: Vec<String> = elements.iter().map(|e| self.expression(e)).collect();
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
            ExprKind::Block(block) => self.block(block, 0),
            ExprKind::If {
                condition,
                then_branch,
                else_branch,
            } => {
                let condition = self.expression(condition);
                let then_block = self.block(then_branch, 0);
                match else_branch {
                    None => format!("if {condition} {then_block}"),
                    Some(ElseBranch::Block(block)) => {
                        format!("if {condition} {then_block} else {}", self.block(block, 0))
                    }
                    Some(ElseBranch::If(nested)) => {
                        format!(
                            "if {condition} {then_block} else {}",
                            self.expression(nested)
                        )
                    }
                }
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

    fn map_literal(&mut self, entries: &[MapEntry], whole: &Expr) -> String {
        let go_type = self
            .type_of(whole)
            .map(|ty| self.semantic_type(&ty))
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

    fn call(&mut self, callee: &Expr, arguments: &[Expr]) -> String {
        let callee = match &callee.kind {
            ExprKind::TypeArguments { target, .. } => target.as_ref(),
            _ => callee,
        };
        if let ExprKind::Identifier(name) = &callee.kind {
            match name.as_str() {
                "Some" => {
                    return if arguments.len() == 1 {
                        format!("astraSome({})", self.expression(&arguments[0]))
                    } else {
                        self.reject("NS8021", "Some expects exactly one argument")
                    };
                }
                "Ok" => {
                    return if arguments.len() == 1 {
                        format!("astraOk({})", self.expression(&arguments[0]))
                    } else {
                        self.reject("NS8021", "Ok expects exactly one argument")
                    };
                }
                "Err" => {
                    return if arguments.len() == 1 {
                        format!(
                            "astraErr[interface{{}}]({})",
                            self.expression(&arguments[0])
                        )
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
            if self.type_names.contains(name) {
                let args: Vec<String> = arguments.iter().map(|e| self.expression(e)).collect();
                return format!("{}({})", exported(name), args.join(", "));
            }
            if self.function_names.contains(name) {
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
                _ => format!("astraTuple{}({})", args.len(), args.join(", ")),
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
                if module == "io" {
                    return match member.as_str() {
                        "read_line" => "astraReadLine()".to_owned(),
                        _ => self.reject(
                            "NS8021",
                            format!("io.{member} is not supported by the Go backend first slice"),
                        ),
                    };
                }
                return format!("C.{}({})", exported(member), args.join(", "));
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
        let rendered_target = self.expression(target);
        let args: Vec<String> = arguments.iter().map(|e| self.expression(e)).collect();
        let first = || args.first().cloned().unwrap_or_default();
        match member {
            "len" => format!("len({rendered_target})"),
            "char_count" => format!("len([]rune({rendered_target}))"),
            "push" => format!("astraPush({rendered_target}, {})", first()),
            "insert" => format!(
                "astraInsert({rendered_target}, {}, {})",
                first(),
                args.get(1).cloned().unwrap_or_default()
            ),
            "get" => format!("({rendered_target})[{}]", first()),
            "contains_key" => format!("astraContains({rendered_target}, {})", first()),
            "remove" => format!("delete({rendered_target}, {})", first()),
            "slice" if args.len() == 2 => {
                format!("({rendered_target})[{}:{}]", args[0], args[1])
            }
            "bytes" => format!("[]byte({rendered_target})"),
            "chars" => format!("[]rune({rendered_target})"),
            "to_int" => format!("astraParseInt({rendered_target})"),
            "checked_add" => format!("({rendered_target}) + {}", first()),
            "checked_sub" => format!("({rendered_target}) - {}", first()),
            "wrapping_add" => format!("({rendered_target}) + {}", first()),
            "wrapping_sub" => format!("({rendered_target}) - {}", first()),
            _ => format!(
                "{}.{}({})",
                rendered_target,
                exported(member),
                args.join(", ")
            ),
        }
    }

    /// Some Astra method calls must become Go statements to preserve mutation.
    fn statement_expr(&mut self, expression: &Expr, indent: usize) -> Option<String> {
        if let ExprKind::Propagate(_) = &expression.kind {
            self.reject(
                "NS8021",
                "the propagate operator is not supported by the Go backend first slice",
            );
            return Some(String::new());
        }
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
                    .or_else(|| self.type_of(value).map(|t| self.semantic_type(&t)));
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
                        let start = self.expression(start);
                        let end = self.expression(end);
                        let op = if *inclusive { "<=" } else { "<" };
                        format!(
                            "{prefix}for {binding_name} := {start}; {binding_name} {op} {end}; {binding_name}++ {}\n",
                            self.block(body, indent)
                        )
                    }
                    _ => {
                        let iterable = self.expression(iterable);
                        format!(
                            "{prefix}for _, {binding_name} := range {iterable} {}\n",
                            self.block(body, indent)
                        )
                    }
                }
            }
            StmtKind::Expr(expression) => match self.statement_expr(expression, indent) {
                Some(rendered) => rendered,
                None => {
                    let rendered = self.expression(expression);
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
            out.push_str(&self.statement(statement, indent + 1, index == last));
        }
        out.push_str(&pad(indent));
        out.push('}');
        out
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
            if function.error_set.len() > 1 {
                self.reject(
                    "NS8001",
                    "multiple error effects are not supported by the Go backend first slice",
                );
            }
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
            let parameters: Vec<String> = function
                .parameters
                .iter()
                .map(|parameter| format!("{} {}", c_type(&parameter.ty), local(&parameter.name)))
                .collect();
            let result = function
                .return_type
                .as_ref()
                .map(c_type)
                .unwrap_or_else(|| "void".to_owned());
            self.cgo_declarations.insert(format!(
                "extern {result} {}({});",
                exported(&function.name),
                parameters.join(", ")
            ));
        }
        String::new()
    }

    fn item(&mut self, item: &Item) -> String {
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
            ItemKind::Export(_) => String::new(),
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
                    {
                        self.reject(
                            "NS8001",
                            "main must take no parameters and return i32 or unit",
                        );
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
                self.in_error_fn = !function.error_set.is_empty();
                let body = self.block(&function.body, 0);
                self.in_error_fn = previous;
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
