//! Rust source emitter for the checked typed-IR boundary.

use std::collections::{BTreeSet, HashMap};

use astra_core::ast::{
    BinaryOp, ElseBranch, Expr, ExprKind, FailArguments, FieldInit, Item, ItemKind, Literal,
    MapEntry, MatchArmBody, Pattern, PatternKind, ScriptBlock, Stmt, StmtKind, StructFields, Type,
    TypeKind, TypePath, UnaryOp,
};

use crate::runtime::PRELUDE;
use crate::{BackendError, GeneratedRust, RustModule, TARGET};

/// Rust keywords that cannot be used as plain identifiers.
fn is_rust_keyword(name: &str) -> bool {
    matches!(
        name,
        "as" | "break"
            | "const"
            | "continue"
            | "crate"
            | "else"
            | "enum"
            | "extern"
            | "false"
            | "fn"
            | "for"
            | "if"
            | "impl"
            | "in"
            | "let"
            | "loop"
            | "match"
            | "mod"
            | "move"
            | "mut"
            | "pub"
            | "ref"
            | "return"
            | "self"
            | "Self"
            | "static"
            | "struct"
            | "super"
            | "trait"
            | "true"
            | "type"
            | "unsafe"
            | "use"
            | "where"
            | "while"
            | "async"
            | "await"
            | "dyn"
            | "abstract"
            | "become"
            | "box"
            | "do"
            | "final"
            | "macro"
            | "override"
            | "priv"
            | "typeof"
            | "unsized"
            | "virtual"
            | "yield"
            | "try"
            | "union"
            | "gen"
    )
}

fn ident(name: &str) -> String {
    let mut out = String::with_capacity(name.len() + 1);
    for ch in name.chars() {
        // Rust accepts Unicode XID identifiers; preserve them so distinct
        // source names cannot collapse into the same Rust binding.
        if ch.is_alphanumeric() || ch == '_' {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    if out.is_empty() {
        out.push('_');
    }
    if out.as_bytes()[0].is_ascii_digit() {
        out.insert(0, '_');
    }
    if is_rust_keyword(&out) {
        out.push('_');
    }
    out
}

/// Escapes a checked string literal for Rust source.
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
            c if c.is_control() => {
                out.push_str(&format!("\\u{{{:x}}}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn rust_keyword_type(name: &str) -> Option<&'static str> {
    Some(match name {
        "i8" => "i8",
        "i16" => "i16",
        "i32" => "i32",
        "i64" => "i64",
        "u8" => "u8",
        "u16" => "u16",
        "u32" => "u32",
        "u64" => "u64",
        "usize" => "usize",
        "isize" => "isize",
        "f32" => "f32",
        "f64" => "f64",
        "bool" => "bool",
        "char" => "char",
        _ => return None,
    })
}

fn builtin_error(name: &str) -> Option<&'static str> {
    Some(match name {
        "ParseIntError" => "astra_rt::ParseIntError",
        "OverflowError" => "astra_rt::OverflowError",
        "SliceError" => "astra_rt::SliceError",
        "ChannelError" => "astra_rt::ChannelError",
        "TaskError" => "astra_rt::TaskError",
        _ => return None,
    })
}

fn pad(indent: usize) -> String {
    "    ".repeat(indent)
}

struct Emitter<'a> {
    module: &'a RustModule,
    /// Expression span to checked semantic type, used to annotate `let`
    /// bindings so generated Rust does not depend on ambiguous inference.
    annotations: HashMap<(usize, usize), astra_core::types::Type>,
    type_names: BTreeSet<String>,
    foreign_modules: BTreeSet<String>,
    foreign_functions: BTreeSet<String>,
    rejects: Vec<BackendError>,
    main_return: Option<String>,
    in_result_fn: bool,
    temporaries: usize,
}

impl<'a> Emitter<'a> {
    fn new(module: &'a RustModule) -> Self {
        let mut annotations = HashMap::new();
        for annotation in &module.annotations {
            annotations.insert(
                (annotation.span.start, annotation.span.end),
                annotation.ty.clone(),
            );
        }
        let mut type_names = BTreeSet::new();
        let mut foreign_modules = BTreeSet::new();
        let mut foreign_functions = BTreeSet::new();
        for item in &module.ast.items {
            match &item.kind {
                ItemKind::Struct(decl) => {
                    type_names.insert(decl.name.clone());
                }
                ItemKind::Enum(decl) => {
                    type_names.insert(decl.name.clone());
                }
                ItemKind::TypeAlias(decl) => {
                    type_names.insert(decl.name.clone());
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
            foreign_modules,
            foreign_functions,
            rejects: Vec::new(),
            main_return: None,
            in_result_fn: false,
            temporaries: 0,
        }
    }

    fn reject(&mut self, code: &'static str, message: impl Into<String>) -> String {
        self.rejects
            .push(BackendError::new(code, message.into()));
        "()".to_owned()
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

    /// Maps a source AST type to Rust.
    fn rust_type(&mut self, ty: &Type) -> String {
        match &ty.kind {
            TypeKind::Path(path) => self.path_type(path),
            TypeKind::Array(inner) => format!("Vec<{}>", self.rust_type(inner)),
            TypeKind::FixedArray(inner, length) => {
                format!("[{}; {}]", self.rust_type(inner), length)
            }
            TypeKind::Map(key, value) => format!(
                "astra_rt::OrderedMap<{}, {}>",
                self.rust_type(key),
                self.rust_type(value)
            ),
            TypeKind::Tuple(elements) => {
                let parts: Vec<String> = elements.iter().map(|t| self.rust_type(t)).collect();
                tuple_type(parts)
            }
            TypeKind::Function { .. } => self.reject(
                "NS8001",
                "function types are not supported by the Rust backend first slice",
            ),
            TypeKind::Unit => "()".to_owned(),
        }
    }

    fn path_type(&mut self, path: &TypePath) -> String {
        let name = path.segments.last().map(String::as_str).unwrap_or("");
        if path.arguments.is_empty() {
            if let Some(primitive) = rust_keyword_type(name) {
                return primitive.to_owned();
            }
            match name {
                "str" => return "String".to_owned(),
                "bytes" => return "Vec<u8>".to_owned(),
                "Task" | "Channel" | "Ptr" | "Region" => {
                    return self.reject(
                        "NS8001",
                        format!("type '{name}' is not supported by the Rust backend first slice"),
                    );
                }
                _ => {}
            }
        }
        match name {
            "Option" if path.arguments.len() == 1 => {
                format!("Option<{}>", self.rust_type(&path.arguments[0]))
            }
            "Result" if path.arguments.len() == 2 => format!(
                "Result<{}, {}>",
                self.rust_type(&path.arguments[0]),
                self.rust_type(&path.arguments[1])
            ),
            _ => {
                if let Some(error) = builtin_error(name) {
                    return error.to_owned();
                }
                let base = ident(name);
                if path.arguments.is_empty() {
                    base
                } else {
                    let args: Vec<String> = path
                        .arguments
                        .iter()
                        .map(|t| self.rust_type(t))
                        .collect();
                    format!("{base}<{}>", args.join(", "))
                }
            }
        }
    }

    /// Maps a checked semantic type (from annotations) to Rust.
    fn semantic_type(&mut self, ty: &astra_core::types::Type) -> String {
        use astra_core::types::Type as Sem;
        match ty {
            Sem::I8 => "i8".into(),
            Sem::I16 => "i16".into(),
            Sem::I32 => "i32".into(),
            Sem::I64 => "i64".into(),
            Sem::U8 => "u8".into(),
            Sem::U16 => "u16".into(),
            Sem::U32 => "u32".into(),
            Sem::U64 => "u64".into(),
            Sem::Usize => "usize".into(),
            Sem::Isize => "isize".into(),
            Sem::F32 => "f32".into(),
            Sem::F64 => "f64".into(),
            Sem::Bool => "bool".into(),
            Sem::Char => "char".into(),
            Sem::Str => "String".into(),
            Sem::Bytes => "Vec<u8>".into(),
            Sem::Unit => "()".into(),
            Sem::Never => "!".into(),
            Sem::Option(inner) => format!("Option<{}>", self.semantic_type(inner)),
            Sem::Result(ok, error) => format!(
                "Result<{}, {}>",
                self.semantic_type(ok),
                self.semantic_type(error)
            ),
            Sem::Array(inner) | Sem::Slice(inner) => {
                format!("Vec<{}>", self.semantic_type(inner))
            }
            Sem::FixedArray(inner, length) => {
                format!("[{}; {length}]", self.semantic_type(inner))
            }
            Sem::Range(inner) => {
                let inner = self.semantic_type(inner);
                format!("({inner}, {inner})")
            }
            Sem::Map(key, value) => format!(
                "astra_rt::OrderedMap<{}, {}>",
                self.semantic_type(key),
                self.semantic_type(value)
            ),
            Sem::Tuple(elements) => tuple_type(
                elements
                    .iter()
                    .map(|t| self.semantic_type(t))
                    .collect(),
            ),
            Sem::Named(name, args) => {
                if let Some(error) = builtin_error(name) {
                    return error.to_owned();
                }
                let base = ident(name);
                if args.is_empty() {
                    base
                } else {
                    let rendered: Vec<String> = args.iter().map(|t| self.semantic_type(t)).collect();
                    format!("{base}<{}>", rendered.join(", "))
                }
            }
            Sem::Generic(name) => ident(name),
            Sem::Function(_) | Sem::Error | Sem::Unknown => self.reject(
                "NS8001",
                "this inferred type is not supported by the Rust backend first slice",
            ),
        }
    }

    /// Wraps a declared return type in `Result` when the function declares an
    /// error effect. The first slice supports one error type per effect.
    fn function_return(&mut self, return_type: &Option<Type>, error_set: &[TypePath]) -> String {
        let base = return_type
            .as_ref()
            .map(|ty| self.rust_type(ty))
            .unwrap_or_else(|| "()".to_owned());
        match error_set.len() {
            0 => base,
            1 => format!("Result<{}, {}>", base, self.path_type(&error_set[0])),
            _ => self.reject(
                "NS8001",
                "multiple error effects are not supported by the Rust backend first slice",
            ),
        }
    }

    fn literal(&self, literal: &Literal) -> String {
        match literal {
            Literal::Integer(text) => text.clone(),
            Literal::Float(text) => {
                let parsed = text.parse::<f64>().unwrap_or(f64::INFINITY);
                if parsed.is_infinite() {
                    "f64::INFINITY".to_owned()
                } else {
                    text.clone()
                }
            }
            Literal::String(text) => format!("String::from({})", string_literal(text)),
            Literal::Bytes(bytes) => format!(
                "vec![{}]",
                bytes
                    .iter()
                    .map(|byte| byte.to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Literal::Character(ch) => format!("'{}'", escape_char(*ch)),
            Literal::Bool(value) => value.to_string(),
            Literal::Unit => "()".to_owned(),
        }
    }

    fn pattern(&mut self, pattern: &Pattern) -> String {
        match &pattern.kind {
            PatternKind::Wildcard => "_".to_owned(),
            PatternKind::Identifier(name) => ident(name),
            PatternKind::Literal(literal) => self.literal(literal),
            PatternKind::Tuple(patterns) => format!(
                "({})",
                patterns
                    .iter()
                    .map(|p| self.pattern(p))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            PatternKind::Constructor { path, arguments } => {
                let name = path.segments.last().map(String::as_str).unwrap_or("");
                let args: Vec<String> = arguments.iter().map(|p| self.pattern(p)).collect();
                format!("{}({})", ident(name), args.join(", "))
            }
            PatternKind::Variant {
                path,
                variant,
                arguments,
            } => {
                let prefix = path.segments.last().map(String::as_str).unwrap_or("");
                let target = if self.type_names.contains(prefix) {
                    format!("{}::{}", ident(prefix), ident(variant))
                } else {
                    ident(variant)
                };
                match arguments {
                    None => target,
                    Some(arguments) => format!(
                        "{}({})",
                        target,
                        arguments
                            .iter()
                            .map(|p| self.pattern(p))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                }
            }
        }
    }

    fn expression(&mut self, expression: &Expr) -> String {
        match &expression.kind {
            ExprKind::Literal(literal) => self.literal(literal),
            ExprKind::Identifier(name) => ident(name),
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
                let symbol = match operator {
                    BinaryOp::AddWrap => return format!("({lhs}).wrapping_add({rhs})"),
                    BinaryOp::SubtractWrap => return format!("({lhs}).wrapping_sub({rhs})"),
                    BinaryOp::MultiplyWrap => return format!("({lhs}).wrapping_mul({rhs})"),
                    BinaryOp::DivideWrap => return format!("({lhs}).wrapping_div({rhs})"),
                    BinaryOp::Add => "+",
                    BinaryOp::Subtract => "-",
                    BinaryOp::Multiply => "*",
                    BinaryOp::Divide => "/",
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
                let lhs = self.assignment_target(target);
                let rhs = self.expression(value);
                format!("{lhs} = {rhs}")
            }
            ExprKind::Call { callee, arguments } => self.call(callee, arguments),
            ExprKind::Index { target, index } => {
                let target = self.expression(target);
                let index = self.expression(index);
                format!("({target})[({index}) as usize]")
            }
            ExprKind::Member { target, member } => {
                if let ExprKind::Identifier(name) = &target.kind
                    && self.type_names.contains(name)
                {
                    return format!("{}::{}", ident(name), ident(member));
                }
                format!("{}.{}", self.expression(target), ident(member))
            }
            ExprKind::TypeArguments { target, .. } => self.expression(target),
            ExprKind::Range { start, end, inclusive } => {
                let start = self.expression(start);
                let end = self.expression(end);
                if *inclusive {
                    format!("({start})..=({end})")
                } else {
                    format!("({start})..({end})")
                }
            }
            ExprKind::Propagate(inner) => {
                let inner = self.expression(inner);
                format!("({inner})?")
            }
            ExprKind::Array(elements) => format!(
                "vec![{}]",
                elements
                    .iter()
                    .map(|e| self.expression(e))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            ExprKind::Map(entries) => self.map_literal(entries),
            ExprKind::Tuple(elements) => format!(
                "({})",
                elements
                    .iter()
                    .map(|e| self.expression(e))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            ExprKind::StructInit { path, fields } => {
                let name = path.segments.last().map(String::as_str).unwrap_or("");
                let parts: Vec<String> = fields
                    .iter()
                    .map(|field| format!("{}: {}", ident(&field.name), self.expression(&field.value)))
                    .collect();
                format!("{} {{ {} }}", ident(name), parts.join(", "))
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
                    Some(ElseBranch::If(expression)) => {
                        format!("if {condition} {then_block} else {}", self.expression(expression))
                    }
                }
            }
            ExprKind::Match { value, arms } => {
                let value = self.expression(value);
                let rendered: Vec<String> = arms
                    .iter()
                    .map(|arm| {
                        let pattern = self.pattern(&arm.pattern);
                        let body = match &arm.body {
                            MatchArmBody::Expr(expression) => self.expression(expression),
                            MatchArmBody::Block(block) => self.block(block, 0),
                        };
                        format!("{pattern} => {body},")
                    })
                    .collect();
                format!("match {value} {{\n{}}}", rendered.join("\n"))
            }
            ExprKind::Spawn { .. } => self.reject(
                "NS8021",
                "spawn is not supported by the Rust backend first slice",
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
                            format!("{}: {}", ident(&field.name), self.expression(&field.value))
                        })
                        .collect::<Vec<_>>()
                        .join(", "),
                };
                self.reject(
                    "NS8021",
                    format!("fail({rendered}) is not supported by the Rust backend first slice"),
                )
            }
            ExprKind::Panic { message } => {
                let message = self.expression(message);
                format!("panic!(\"{{}}\", {message})")
            }
            ExprKind::Abort { message } => {
                let message = self.expression(message);
                format!("{{ astra_rt::println(&{message}); std::process::abort() }}")
            }
        }
    }

    fn assignment_target(&mut self, target: &Expr) -> String {
        match &target.kind {
            ExprKind::Index { target, index } => {
                let base = self.expression(target);
                let index = self.expression(index);
                format!("({base})[({index}) as usize]")
            }
            ExprKind::Member { .. } => self.expression(target),
            _ => self.expression(target),
        }
    }

    fn map_literal(&mut self, entries: &[MapEntry]) -> String {
        let name = self.fresh();
        let mut lines = vec![format!(
            "let mut {name} = astra_rt::OrderedMap::new();"
        )];
        for entry in entries {
            let key = self.expression(&entry.key);
            let value = self.expression(&entry.value);
            lines.push(format!("{name}.insert({key}, {value});"));
        }
        lines.push(name);
        format!("{{\n{}}}\n", lines.join("\n"))
    }

    #[allow(clippy::too_many_lines)]
    fn call(&mut self, callee: &Expr, arguments: &[Expr]) -> String {
        let callee = if let ExprKind::TypeArguments { target, .. } = &callee.kind {
            target.as_ref()
        } else {
            callee
        };
        if let ExprKind::Identifier(name) = &callee.kind {
            match name.as_str() {
                "Some" | "Ok" | "Err" => {
                    let args: Vec<String> = arguments.iter().map(|e| self.expression(e)).collect();
                    return format!("{name}({})", args.join(", "));
                }
                "print" | "println" => {
                    if arguments.len() != 1 {
                        return self.reject(
                            "NS8021",
                            format!("{name} expects exactly one argument in the Rust backend"),
                        );
                    }
                    let value = self.expression(&arguments[0]);
                    return format!("astra_rt::{name}(&({value}))");
                }
                "assert" => {
                    if arguments.is_empty() {
                        return self.reject("NS8021", "assert expects a condition");
                    }
                    let condition = self.expression(&arguments[0]);
                    let message = arguments
                        .get(1)
                        .map(|e| self.expression(e))
                        .unwrap_or_else(|| "String::from(\"assertion failed\")".to_owned());
                    return format!("astra_rt::assert_cond({condition}, &({message}))");
                }
                "dbg" => {
                    return self.reject(
                        "NS8021",
                        "dbg is not supported by the Rust backend first slice",
                    );
                }
                _ => {}
            }
            if self.type_names.contains(name) {
                let args: Vec<String> = arguments.iter().map(|e| self.expression(e)).collect();
                return format!("{}({})", ident(name), args.join(", "));
            }
            if self.foreign_functions.contains(name) {
                let args: Vec<String> = arguments.iter().map(|e| self.expression(e)).collect();
                return format!("unsafe {{ {}({}) }}", ident(name), args.join(", "));
            }
            let args: Vec<String> = arguments.iter().map(|e| self.expression(e)).collect();
            return format!("{}({})", ident(name), args.join(", "));
        }
        if let ExprKind::Member { target, member } = &callee.kind {
            if let ExprKind::Identifier(name) = &target.kind
                && self.type_names.contains(name)
            {
                let args: Vec<String> = arguments.iter().map(|e| self.expression(e)).collect();
                return format!("{}::{}({})", ident(name), ident(member), args.join(", "));
            }
            return self.method_call(target, member, arguments);
        }
        let target = self.expression(callee);
        let args: Vec<String> = arguments.iter().map(|e| self.expression(e)).collect();
        format!("({target})({})", args.join(", "))
    }

    fn method_call(&mut self, target: &Expr, member: &str, arguments: &[Expr]) -> String {
        if let ExprKind::Identifier(name) = &target.kind
            && name == "bytes"
            && member == "new"
        {
            if arguments.len() != 1 {
                return self.reject("NS8021", "bytes.new expects one length argument");
            }
            let length = self.expression(&arguments[0]);
            return format!("astra_rt::bytes_new({length})");
        }
        if let ExprKind::Identifier(module) = &target.kind
            && self.foreign_modules.contains(module)
        {
            let args: Vec<String> = arguments.iter().map(|e| self.expression(e)).collect();
            return format!(
                "unsafe {{ {}::{}({}) }}",
                ident(module),
                ident(member),
                args.join(", ")
            );
        }
        let target = self.expression(target);
        let name = self.fresh();
        let mutable = matches!(
            member,
            "push" | "insert" | "remove" | "pop" | "clear" | "push_str"
        );
        let binding = if mutable {
            format!("let {name} = &mut ({target});")
        } else {
            format!("let {name} = &({target});")
        };
        let args: Vec<String> = arguments.iter().map(|e| self.expression(e)).collect();
        let tail = match member {
            "slice" => {
                if args.len() != 2 {
                    return self.reject("NS8021", "slice expects two bounds");
                }
                format!(
                    "astra_rt::AstraSlice::astra_slice({name}, {}, {})",
                    args[0], args[1]
                )
            }
            "char_count" => format!("astra_rt::str_char_count({name})"),
            "byte_at" => format!("astra_rt::str_byte_at({name}, {})", args.first().cloned().unwrap_or_default()),
            "char_at" => format!("astra_rt::str_char_at({name}, {})", args.first().cloned().unwrap_or_default()),
            "bytes" => format!("astra_rt::str_bytes({name})"),
            "chars" => format!("astra_rt::str_chars({name})"),
            "to_int" => format!("astra_rt::parse_int({name})"),
            "checked_add" => format!(
                "({name}).checked_add({}).ok_or(astra_rt::OverflowError)",
                args.first().cloned().unwrap_or_default()
            ),
            "checked_sub" => format!(
                "({name}).checked_sub({}).ok_or(astra_rt::OverflowError)",
                args.first().cloned().unwrap_or_default()
            ),
            "wrapping_add" => format!("({name}).wrapping_add({})", args.first().cloned().unwrap_or_default()),
            "wrapping_sub" => format!("({name}).wrapping_sub({})", args.first().cloned().unwrap_or_default()),
            "get" | "get_mut" | "contains_key" | "remove" => format!(
                "({name}).{member}(&{})",
                args.first().cloned().unwrap_or_default()
            ),
            "insert" => format!(
                "({name}).insert({}, {})",
                args.first().cloned().unwrap_or_default(),
                args.get(1).cloned().unwrap_or_default()
            ),
            _ => format!("({name}).{}({})", ident(member), args.join(", ")),
        };
        format!("{{\n{binding}\n{tail}\n}}")
    }

    fn statement(&mut self, statement: &Stmt, indent: usize, tail: bool) -> String {
        let prefix = pad(indent);
        match &statement.kind {
            StmtKind::Let {
                mutable,
                name,
                ty,
                value,
            } => {
                let name = ident(name);
                let rendered = self.expression(value);
                let rendered_type = ty
                    .as_ref()
                    .map(|t| self.rust_type(t))
                    .or_else(|| self.type_of(value).map(|t| self.semantic_type(&t)))
                    .unwrap_or_default();
                let mutable = if *mutable { "mut " } else { "" };
                if rendered_type.is_empty() {
                    format!("{prefix}let {mutable}{name} = {rendered};\n")
                } else {
                    format!("{prefix}let {mutable}{name}: {rendered_type} = {rendered};\n")
                }
            }
            StmtKind::Return { value } => match value {
                Some(value) => {
                    let value = self.expression(value);
                    let value = if self.in_result_fn {
                        format!("Ok({value})")
                    } else {
                        value
                    };
                    format!("{prefix}return {value};\n")
                }
                None => format!("{prefix}return;\n"),
            },
            StmtKind::Break => format!("{prefix}break;\n"),
            StmtKind::Continue => format!("{prefix}continue;\n"),
            StmtKind::Defer(_) => {
                self.reject(
                    "NS8021",
                    "defer is not supported by the Rust backend first slice",
                );
                String::new()
            }
            StmtKind::While { condition, body } => {
                let condition = self.expression(condition);
                format!(
                    "{prefix}while {condition} {}\n",
                    self.block(body, indent)
                )
            }
            StmtKind::For {
                binding,
                iterable,
                body,
            } => {
                let binding = ident(binding);
                let iterable = match &iterable.kind {
                    ExprKind::Range { start, end, inclusive } => {
                        let start = self.expression(start);
                        let end = self.expression(end);
                        if *inclusive {
                            format!("({start})..=({end})")
                        } else {
                            format!("({start})..({end})")
                        }
                    }
                    _ => self.expression(iterable),
                };
                format!(
                    "{prefix}for {binding} in {iterable} {}\n",
                    self.block(body, indent)
                )
            }
            StmtKind::Expr(expression) => {
                let rendered = self.expression(expression);
                if tail {
                    format!("{prefix}{rendered}\n")
                } else {
                    format!("{prefix}{rendered};\n")
                }
            }
            StmtKind::Scoped(scoped) => {
                if scoped.annotation.value == "manual" {
                    self.reject(
                        "NS8001",
                        "@memory(manual) is not supported by the Rust backend",
                    );
                    return String::new();
                }
                // A scope creates a child environment in the interpreter; emit
                // a Rust block so shadowed bindings do not leak to the parent.
                let mut out = format!("{prefix}{{\n");
                for statement in &scoped.statements {
                    out.push_str(&self.statement(statement, indent + 1, false));
                }
                out.push_str(&pad(indent));
                out.push_str("}\n");
                out
            }
        }
    }

    fn block(&mut self, block: &astra_core::ast::Block, indent: usize) -> String {
        let mut out = String::from("{\n");
        let last = block.statements.len().saturating_sub(1);
        for (index, statement) in block.statements.iter().enumerate() {
            out.push_str(&self.statement(statement, indent + 1, index == last));
        }
        out.push_str(&pad(indent));
        out.push('}');
        out
    }

    fn script(&mut self, script: &ScriptBlock) -> String {
        self.reject(
            "NS8021",
            format!(
                "@script:{} is not supported by the Rust backend first slice",
                script.language
            ),
        )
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
                "cross-module imports are not supported by the Rust backend first slice",
            ),
            ItemKind::Export(_) => String::new(),
            ItemKind::Function(function) => {
                let name = if function.name == "main" {
                    if !function.parameters.is_empty()
                        || function
                            .return_type
                            .as_ref()
                            .is_some_and(|ty| !matches!(&ty.kind, TypeKind::Unit))
                            && function.return_type.as_ref().is_some_and(|ty| {
                                !matches!(&ty.kind, TypeKind::Path(path)
                                    if path.segments.last().map(String::as_str) == Some("i32"))
                            })
                    {
                        self.reject(
                            "NS8001",
                            "main must take no parameters and return i32 or unit",
                        );
                    }
                    let return_type = self.function_return(&function.return_type, &function.error_set);
                    self.main_return = Some(return_type);
                    "astra_main".to_owned()
                } else if function.name == "astra_main" {
                    self.reject(
                        "NS8001",
                        "astra_main is reserved by the Rust backend",
                    );
                    ident(&function.name)
                } else {
                    ident(&function.name)
                };
                let generics = if function.type_parameters.is_empty() {
                    String::new()
                } else {
                    format!(
                        "<{}>",
                        function
                            .type_parameters
                            .iter()
                            .map(|name| ident(name))
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                };
                let parameters: Vec<String> = function
                    .parameters
                    .iter()
                    .map(|parameter| {
                        format!(
                            "{}: {}",
                            ident(&parameter.name),
                            self.rust_type(&parameter.ty)
                        )
                    })
                    .collect();
                let return_type = self.function_return(&function.return_type, &function.error_set);
                let previous = self.in_result_fn;
                self.in_result_fn = !function.error_set.is_empty();
                let body = self.block(&function.body, 0);
                self.in_result_fn = previous;
                format!(
                    "{header}pub fn {name}{generics}({}) -> {return_type} {body}\n",
                    parameters.join(", ")
                )
            }
            ItemKind::Struct(declaration) => {
                let name = ident(&declaration.name);
                let generics = if declaration.type_parameters.is_empty() {
                    String::new()
                } else {
                    format!(
                        "<{}>",
                        declaration
                            .type_parameters
                            .iter()
                            .map(|name| ident(name))
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                };
                match &declaration.fields {
                    StructFields::Named(fields) => {
                        let rendered: Vec<String> = fields
                            .iter()
                            .map(|field| {
                                format!(
                                    "    pub {}: {}",
                                    ident(&field.name),
                                    self.rust_type(&field.ty)
                                )
                            })
                            .collect();
                        format!("{header}pub struct {name}{generics} {{\n{}\n}}\n", rendered.join(",\n"))
                    }
                    StructFields::Tuple(fields) => {
                        let rendered: Vec<String> =
                            fields.iter().map(|t| self.rust_type(t)).collect();
                        format!(
                            "{header}pub struct {name}{generics}({});\n",
                            rendered.join(", ")
                        )
                    }
                }
            }
            ItemKind::Enum(declaration) => {
                let name = ident(&declaration.name);
                let variants: Vec<String> = declaration
                    .variants
                    .iter()
                    .map(|variant| match &variant.fields {
                        None => ident(&variant.name),
                        Some(fields) => {
                            let rendered: Vec<String> =
                                fields.iter().map(|field| self.rust_type(&field.ty)).collect();
                            format!("{}({})", ident(&variant.name), rendered.join(", "))
                        }
                    })
                    .collect();
                format!("{header}pub enum {name} {{\n    {}\n}}\n", variants.join(",\n    "))
            }
            ItemKind::Constant(declaration) => {
                let name = ident(&declaration.name);
                let ty = self.rust_type(&declaration.ty);
                let value = self.expression(&declaration.value);
                format!("{header}pub const {name}: {ty} = {value};\n")
            }
            ItemKind::TypeAlias(declaration) => {
                let name = ident(&declaration.name);
                let ty = self.rust_type(&declaration.ty);
                format!("{header}pub type {name} = {ty};\n")
            }
            ItemKind::ForeignModule(declaration) => {
                if declaration.name == "io" {
                    let mut wrappers = Vec::new();
                    for function in &declaration.functions {
                        if !function.parameters.is_empty() {
                            self.reject(
                                "NS8021",
                                format!(
                                    "io.{} does not take parameters in the Rust backend",
                                    function.name
                                ),
                            );
                            continue;
                        }
                        let name = ident(&function.name);
                        match function.name.as_str() {
                            "read_line" => wrappers.push(format!(
                                "    pub fn {name}() -> String {{ astra_rt::read_line() }}"
                            )),
                            "read_int" => wrappers.push(format!(
                                "    pub fn {name}() -> Result<i32, astra_rt::ParseIntError> {{ astra_rt::read_int() }}"
                            )),
                            other => {
                                self.reject(
                                    "NS8021",
                                    format!(
                                        "io.{other} is not a supported Rust backend host function"
                                    ),
                                );
                            }
                        }
                    }
                    return format!(
                        "{header}pub mod io {{\n    use crate::astra_rt;\n{}\n}}\n",
                        wrappers.join("\n")
                    );
                }
                for function in &declaration.functions {
                    if !function.error_set.is_empty() {
                        self.reject(
                            "NS8001",
                            format!(
                                "foreign function {}.{} declares an error effect, which is not FFI-safe",
                                declaration.name, function.name
                            ),
                        );
                    }
                    let mut types = Vec::new();
                    for parameter in &function.parameters {
                        types.push(self.rust_type(&parameter.ty));
                    }
                    if let Some(ty) = &function.return_type {
                        types.push(self.rust_type(ty));
                    }
                    if types.iter().any(|ty| {
                        ty.contains("String")
                            || ty.contains("Vec<")
                            || ty.contains("OrderedMap")
                            || ty.contains("Result<")
                    }) {
                        self.reject(
                            "NS8001",
                            format!(
                                "foreign function {}.{} uses a non-FFI-safe type",
                                declaration.name, function.name
                            ),
                        );
                    }
                }
                let module = ident(&declaration.name);
                let functions: Vec<String> = declaration
                    .functions
                    .iter()
                    .map(|function| {
                        let name = ident(&function.name);
                        let parameters: Vec<String> = function
                            .parameters
                            .iter()
                            .map(|parameter| {
                                format!(
                                    "{}: {}",
                                    ident(&parameter.name),
                                    self.rust_type(&parameter.ty)
                                )
                            })
                            .collect();
                        let return_type =
                            self.function_return(&function.return_type, &function.error_set);
                        format!("    pub fn {name}({}) -> {return_type};", parameters.join(", "))
                    })
                    .collect();
                format!(
                    "{header}pub mod {module} {{\n    unsafe extern \"C\" {{\n{}\n    }}\n}}\n",
                    functions.join("\n")
                )
            }
            ItemKind::ScriptBlock(script) => self.script(script),
            ItemKind::ScopedItems(scoped) => {
                if scoped.annotation.value == "manual" {
                    self.reject(
                        "NS8001",
                        "@memory(manual) is not supported by the Rust backend",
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

    fn emit(mut self) -> Result<GeneratedRust, BackendError> {
        let mut body = String::new();
        for item in &self.module.ast.items {
            body.push_str(&self.item(item));
        }
        if let Some(return_type) = self.main_return.clone() {
            if return_type == "()" {
                body.push_str("fn main() {\n    astra_main();\n    std::process::exit(0);\n}\n");
            } else {
                body.push_str(
                    "fn main() {\n    let code: i32 = astra_main() as i32;\n    std::process::exit(code);\n}\n",
                );
            }
        } else {
            body.push_str("fn main() {}\n");
        }
        if let Some(error) = self.rejects.first() {
            return Err(error.clone());
        }
        let name = module_stem(&self.module.name);
        let source = format!(
            "// Generated by astra-codegen-rust. Do not edit.\n// module: {}\n{}\n{}",
            self.module.name,
            PRELUDE,
            body
        );
        let manifest = format!(
            "[package]\nname = \"{}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\n",
            name
        );
        Ok(GeneratedRust {
            source,
            manifest,
            target: TARGET.to_owned(),
        })
    }
}

fn tuple_type(mut parts: Vec<String>) -> String {
    if parts.len() == 1 {
        format!("({},)", parts.remove(0))
    } else {
        format!("({})", parts.join(", "))
    }
}

fn escape_char(ch: char) -> String {
    match ch {
        '\\' => "\\\\".to_owned(),
        '\'' => "\\'".to_owned(),
        '\n' => "\\n".to_owned(),
        '\r' => "\\r".to_owned(),
        '\t' => "\\t".to_owned(),
        other => other.to_string(),
    }
}

fn module_stem(name: &str) -> String {
    let last = name.rsplit('.').next().unwrap_or("astra_module");
    let mut out: String = last
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '_' })
        .collect();
    if out.is_empty() || out.as_bytes()[0].is_ascii_digit() {
        out.insert(0, '_');
    }
    out
}

pub fn emit(module: &RustModule) -> Result<GeneratedRust, BackendError> {
    Emitter::new(module).emit()
}
