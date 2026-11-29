//! Lua source emitter for the checked typed-IR boundary.
//!
//! The emitter follows the shape of `astra-codegen-rust`: it consumes the AST
//! directly, uses type annotations only for disambiguating map operations, and
//! records stable rejections instead of silently changing semantics. Every
//! expression is emitted as a single Lua expression; constructs with no
//! expression form in Lua (`match`, blocks, `if` expressions) become an
//! immediately-invoked function so they compose with `let`, `return`, and
//! nested expressions.

use std::collections::{BTreeSet, HashMap};

use astra_core::ast::{
    BinaryOp, Block, ElseBranch, Expr, ExprKind, FailArguments, FieldInit, Item, ItemKind, Literal,
    MapEntry, MatchArm, MatchArmBody, Pattern, PatternKind, ScriptBlock, Stmt, StmtKind,
    StructFields, Type, TypeKind, TypePath, UnaryOp,
};
use astra_core::literal::{float_suffix, integer_suffix};

use crate::runtime::PRELUDE;
use crate::{BackendError, GeneratedLua, LuaModule, TARGET};

/// Lua keywords (5.1 through 5.4) that cannot be plain identifiers.
fn is_lua_keyword(name: &str) -> bool {
    matches!(
        name,
        "and" | "break"
            | "do"
            | "else"
            | "elseif"
            | "end"
            | "false"
            | "for"
            | "function"
            | "goto"
            | "if"
            | "in"
            | "local"
            | "nil"
            | "not"
            | "or"
            | "repeat"
            | "return"
            | "then"
            | "true"
            | "until"
            | "while"
    )
}

/// Sanitizes an Astra identifier into a legal, deterministic Lua identifier.
fn ident(name: &str) -> String {
    let mut out = String::with_capacity(name.len() + 1);
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    if out.is_empty() || out.as_bytes()[0].is_ascii_digit() {
        out.insert(0, '_');
    }
    if is_lua_keyword(&out) {
        out.push('_');
    }
    out
}

/// Escapes a checked string literal for a Lua double-quoted string.
fn lua_string(value: &str) -> String {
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
                // Decimal escapes work in every Lua version.
                out.push_str(&format!("\\{:03}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Normalizes a checked integer token (drops Astra suffixes and separators).
fn integer_literal(text: &str) -> String {
    let (digits, _) = integer_suffix(text);
    let clean: String = digits.chars().filter(|c| *c != '_').collect();
    let lower = clean.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("0b") {
        if let Ok(value) = i128::from_str_radix(rest, 2) {
            return value.to_string();
        }
    }
    if let Some(rest) = lower.strip_prefix("0o") {
        if let Ok(value) = i128::from_str_radix(rest, 8) {
            return value.to_string();
        }
    }
    clean
}

/// Normalizes a checked float token.
fn float_literal(text: &str) -> String {
    let (digits, _) = float_suffix(text);
    let clean: String = digits.chars().filter(|c| *c != '_').collect();
    if clean.starts_with('.') {
        format!("0{clean}")
    } else {
        clean
    }
}

fn pad(indent: usize) -> String {
    "    ".repeat(indent)
}

fn module_stem(name: &str) -> String {
    let last = name.rsplit('.').next().unwrap_or("astra_module");
    ident(last)
}

fn toml_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

struct Emitter<'a> {
    module: &'a LuaModule,
    /// Expression span to checked semantic type, used only to disambiguate
    /// map operations from array operations.
    annotations: HashMap<(usize, usize), astra_core::types::Type>,
    type_names: BTreeSet<String>,
    foreign_modules: BTreeSet<String>,
    rejects: Vec<BackendError>,
    temporaries: usize,
    /// Labels for `continue`, innermost loop last.
    continue_labels: Vec<String>,
}

impl<'a> Emitter<'a> {
    fn new(module: &'a LuaModule) -> Self {
        let mut annotations = HashMap::new();
        for annotation in &module.annotations {
            annotations.insert(
                (annotation.span.start, annotation.span.end),
                annotation.ty.clone(),
            );
        }
        let mut type_names = BTreeSet::new();
        let mut foreign_modules = BTreeSet::new();
        for item in &module.ast.items {
            match &item.kind {
                ItemKind::Struct(declaration) => {
                    type_names.insert(declaration.name.clone());
                }
                ItemKind::Enum(declaration) => {
                    type_names.insert(declaration.name.clone());
                }
                ItemKind::TypeAlias(declaration) => {
                    type_names.insert(declaration.name.clone());
                }
                ItemKind::ForeignModule(declaration) => {
                    foreign_modules.insert(declaration.name.clone());
                }
                _ => {}
            }
        }
        Self {
            module,
            annotations,
            type_names,
            foreign_modules,
            rejects: Vec::new(),
            temporaries: 0,
            continue_labels: Vec::new(),
        }
    }

    fn reject(&mut self, code: &'static str, message: impl Into<String>) -> String {
        let error = BackendError::new(code, message.into());
        if !self.rejects.contains(&error) {
            self.rejects.push(error);
        }
        "nil".to_owned()
    }

    fn fresh(&mut self, prefix: &str) -> String {
        self.temporaries += 1;
        format!("{}{}", prefix, self.temporaries)
    }

    fn semantic_type_of(&self, expression: &Expr) -> Option<&astra_core::types::Type> {
        self.annotations
            .get(&(expression.span.start, expression.span.end))
    }

    fn is_map_expr(&self, expression: &Expr) -> bool {
        if matches!(expression.kind, ExprKind::Map(_)) {
            return true;
        }
        matches!(
            self.semantic_type_of(expression),
            Some(astra_core::types::Type::Map(_, _))
        )
    }

    fn literal(&self, literal: &Literal) -> String {
        match literal {
            Literal::Integer(text) => integer_literal(text),
            Literal::Float(text) => float_literal(text),
            Literal::String(text) => lua_string(text),
            Literal::Bytes(bytes) => format!(
                "{{ {} }}",
                bytes
                    .iter()
                    .map(|byte| byte.to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Literal::Character(ch) => lua_string(&ch.to_string()),
            Literal::Bool(value) => value.to_string(),
            Literal::Unit => "nil".to_owned(),
        }
    }

    fn path_name(path: &TypePath) -> &str {
        path.segments.last().map(String::as_str).unwrap_or("")
    }

    /// Maps an Astra type to a comment-only Lua description. Lua is untyped,
    /// but visiting the type still lets us reject unsupported surfaces.
    fn type_annotation(&mut self, ty: &Type) -> String {
        match &ty.kind {
            TypeKind::Path(path) => {
                let name = Self::path_name(path);
                if matches!(name, "Task" | "Channel" | "Ptr" | "Region") {
                    let code = if matches!(name, "Task" | "Channel") {
                        "NS8021"
                    } else {
                        "NS8001"
                    };
                    let _ = self.reject(
                        code,
                        format!("type '{name}' is not supported by the Lua backend first slice"),
                    );
                }
                if path.arguments.is_empty() {
                    name.to_owned()
                } else {
                    let arguments: Vec<String> = path
                        .arguments
                        .iter()
                        .map(|argument| self.type_annotation(argument))
                        .collect();
                    format!("{name}<{}>", arguments.join(", "))
                }
            }
            TypeKind::Array(inner) => format!("[{}]", self.type_annotation(inner)),
            TypeKind::FixedArray(inner, length) => {
                format!("[{}; {length}]", self.type_annotation(inner))
            }
            TypeKind::Map(key, value) => format!(
                "{{{}: {}}}",
                self.type_annotation(key),
                self.type_annotation(value)
            ),
            TypeKind::Tuple(elements) => {
                let parts: Vec<String> = elements
                    .iter()
                    .map(|element| self.type_annotation(element))
                    .collect();
                format!("({})", parts.join(", "))
            }
            TypeKind::Function { .. } => self.reject(
                "NS8001",
                "function types are not supported by the Lua backend first slice",
            ),
            TypeKind::Unit => "()".to_owned(),
        }
    }

    /// Renders the result-error set as a comment and rejects multiple errors.
    fn error_set(&mut self, error_set: &[TypePath]) -> String {
        match error_set.len() {
            0 => String::new(),
            1 => format!(" -- errors: {}", Self::path_name(&error_set[0])),
            _ => self.reject(
                "NS8001",
                "multiple error effects are not supported by the Lua backend first slice",
            ),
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
                    UnaryOp::Not => format!("not ({operand})"),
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
                    BinaryOp::Equal => "==",
                    BinaryOp::NotEqual => "~=",
                    BinaryOp::Less => "<",
                    BinaryOp::LessEqual => "<=",
                    BinaryOp::Greater => ">",
                    BinaryOp::GreaterEqual => ">=",
                    BinaryOp::And => "and",
                    BinaryOp::Or => "or",
                    BinaryOp::BitAnd => "&",
                    BinaryOp::BitOr => "|",
                    BinaryOp::BitXor => "~",
                    BinaryOp::Shl => "<<",
                    BinaryOp::Shr => ">>",
                };
                format!("({lhs} {symbol} {rhs})")
            }
            ExprKind::Assign { target, value } => {
                let assignment = self.assignment_statement(target, value, 1);
                let value = self.expression(value);
                format!("(function()\n{assignment}    return {value}\nend)()")
            }
            ExprKind::Call { callee, arguments } => self.call(callee, arguments),
            ExprKind::Index { target, index } => {
                let target = self.expression(target);
                let index = self.expression(index);
                format!("Astra.index({target}, {index})")
            }
            ExprKind::Member { target, member } => self.member(target, member),
            ExprKind::TypeArguments { target, .. } => self.expression(target),
            ExprKind::Range { start, end, inclusive } => {
                let start = self.expression(start);
                let end = self.expression(end);
                format!(
                    "{{ start = {start}, finish = {end}, inclusive = {} }}",
                    inclusive
                )
            }
            ExprKind::Propagate(inner) => {
                let inner = self.expression(inner);
                format!("Astra.try({inner})")
            }
            ExprKind::Array(elements) => {
                let parts: Vec<String> = elements
                    .iter()
                    .map(|element| self.expression(element))
                    .collect();
                format!("{{ {} }}", parts.join(", "))
            }
            ExprKind::Map(entries) => self.map_literal(entries),
            ExprKind::Tuple(elements) => {
                let parts: Vec<String> = elements
                    .iter()
                    .map(|element| self.expression(element))
                    .collect();
                format!("Astra.tuple({})", parts.join(", "))
            }
            ExprKind::StructInit { path, fields } => {
                let name = ident(Self::path_name(path));
                let parts = self.field_inits(fields);
                format!("Astra.struct_init({name}, {{ {parts} }})")
            }
            ExprKind::Block(block) => {
                let body = self.block(block, 1);
                format!("(function()\n{body}end)()")
            }
            ExprKind::If {
                condition,
                then_branch,
                else_branch,
            } => {
                let condition = self.expression(condition);
                let chain = self.if_chain(&condition, then_branch, else_branch.as_ref(), 1);
                format!("(function()\n{chain}end)()")
            }
            ExprKind::Match { value, arms } => self.match_expression(value, arms),
            ExprKind::Spawn { .. } => self.reject(
                "NS8021",
                "spawn is not supported by the Lua backend first slice",
            ),
            ExprKind::Fail { arguments, .. } => {
                let rendered = match arguments {
                    FailArguments::Tuple(values) => values
                        .iter()
                        .map(|value| self.expression(value))
                        .collect::<Vec<_>>()
                        .join(", "),
                    FailArguments::Struct(fields) => self.field_inits(fields),
                };
                self.reject(
                    "NS8021",
                    format!("fail({rendered}) is not supported by the Lua backend first slice"),
                )
            }
            ExprKind::Panic { message } => {
                let message = self.expression(message);
                format!("error(Astra.display({message}), 0)")
            }
            ExprKind::Abort { message } => {
                let message = self.expression(message);
                format!("error(Astra.display({message}), 0)")
            }
        }
    }

    fn field_inits(&mut self, fields: &[FieldInit]) -> String {
        fields
            .iter()
            .map(|field| {
                format!(
                    "{} = {}",
                    ident(&field.name),
                    self.expression(&field.value)
                )
            })
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn map_literal(&mut self, entries: &[MapEntry]) -> String {
        let parts: Vec<String> = entries
            .iter()
            .map(|entry| {
                format!(
                    "{{ {}, {} }}",
                    self.expression(&entry.key),
                    self.expression(&entry.value)
                )
            })
            .collect();
        format!("Astra.map_of({{ {} }})", parts.join(", "))
    }

    fn member(&mut self, target: &Expr, member: &str) -> String {
        if let ExprKind::Identifier(name) = &target.kind {
            if self.type_names.contains(name) {
                return format!("{}.{}", ident(name), ident(member));
            }
        }
        if let Ok(index) = member.parse::<usize>() {
            let target = self.expression(target);
            return format!("Astra.index({target}, {index})");
        }
        let target = self.expression(target);
        format!("({target}).{}", ident(member))
    }

    fn call(&mut self, callee: &Expr, arguments: &[Expr]) -> String {
        let callee = if let ExprKind::TypeArguments { target, .. } = &callee.kind {
            target.as_ref()
        } else {
            callee
        };
        if let ExprKind::Identifier(name) = &callee.kind {
            match name.as_str() {
                "Some" => {
                    return format!(
                        "Astra.some({})",
                        self.argument_list(arguments)
                    );
                }
                "None" => return "Astra.none()".to_owned(),
                "Ok" => {
                    return format!("Astra.ok({})", self.argument_list(arguments));
                }
                "Err" => {
                    return format!("Astra.err({})", self.argument_list(arguments));
                }
                "print" | "println" => {
                    if arguments.len() != 1 {
                        return self.reject(
                            "NS8021",
                            format!("{name} expects exactly one argument in the Lua backend"),
                        );
                    }
                    let value = self.expression(&arguments[0]);
                    return format!("Astra.{name}({value})");
                }
                "assert" => {
                    if arguments.is_empty() {
                        return self.reject("NS8021", "assert expects a condition");
                    }
                    let condition = self.expression(&arguments[0]);
                    let message = arguments
                        .get(1)
                        .map(|argument| self.expression(argument))
                        .unwrap_or_else(|| "\"assertion failed\"".to_owned());
                    return format!("Astra.assert({condition}, {message})");
                }
                "dbg" => {
                    return self.reject(
                        "NS8021",
                        "dbg is not supported by the Lua backend first slice",
                    );
                }
                _ => {}
            }
            return format!("{}({})", ident(name), self.argument_list(arguments));
        }
        if let ExprKind::Member { target, member } = &callee.kind {
            if let ExprKind::Identifier(module) = &target.kind {
                if self.foreign_modules.contains(module) {
                    return format!(
                        "{}.{}({})",
                        ident(module),
                        ident(member),
                        self.argument_list(arguments)
                    );
                }
            }
            if let ExprKind::Identifier(name) = &target.kind {
                if self.type_names.contains(name) {
                    return format!(
                        "{}.{}({})",
                        ident(name),
                        ident(member),
                        self.argument_list(arguments)
                    );
                }
            }
            return self.method_call(target, member, arguments);
        }
        let target = self.expression(callee);
        format!("({target})({})", self.argument_list(arguments))
    }

    fn argument_list(&mut self, arguments: &[Expr]) -> String {
        arguments
            .iter()
            .map(|argument| self.expression(argument))
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn method_call(&mut self, target: &Expr, member: &str, arguments: &[Expr]) -> String {
        if member == "new" {
            if let ExprKind::Identifier(name) = &target.kind {
                if name == "bytes" {
                    if arguments.len() != 1 {
                        return self.reject("NS8021", "bytes.new expects one length argument");
                    }
                    let length = self.expression(&arguments[0]);
                    return format!("Astra.bytes_new({length})");
                }
            }
        }
        let is_map = self.is_map_expr(target);
        let target = self.expression(target);
        let first = arguments.first().map(|argument| self.expression(argument));
        let second = arguments.get(1).map(|argument| self.expression(argument));
        match member {
            "len" => {
                if is_map {
                    format!("Astra.map_len({target})")
                } else {
                    format!("#({target})")
                }
            }
            "char_count" => format!("Astra.char_count({target})"),
            "slice" => {
                if arguments.len() != 2 {
                    return self.reject("NS8021", "slice expects two bounds");
                }
                format!("Astra.slice({target}, {}, {})", first.unwrap(), second.unwrap())
            }
            "byte_at" => format!(
                "Astra.byte_at({target}, {})",
                first.unwrap_or_else(|| "0".to_owned())
            ),
            "char_at" => format!(
                "Astra.char_at({target}, {})",
                first.unwrap_or_else(|| "0".to_owned())
            ),
            "bytes" => format!("Astra.bytes({target})"),
            "to_int" | "parse_int" => format!("Astra.parse_int({target})"),
            "push" => format!(
                "Astra.push({target}, {})",
                first.unwrap_or_else(|| "nil".to_owned())
            ),
            "insert" => format!(
                "Astra.map_insert({target}, {}, {})",
                first.clone().unwrap_or_else(|| "nil".to_owned()),
                second.unwrap_or_else(|| "nil".to_owned())
            ),
            "get" => format!(
                "Astra.map_get({target}, {})",
                first.unwrap_or_else(|| "nil".to_owned())
            ),
            "contains_key" | "has" | "has_key" => format!(
                "Astra.map_has({target}, {})",
                first.unwrap_or_else(|| "nil".to_owned())
            ),
            "remove" => format!(
                "Astra.map_remove({target}, {})",
                first.unwrap_or_else(|| "nil".to_owned())
            ),
            "keys" => format!("Astra.map_keys({target})"),
            "unwrap" => format!("Astra.unwrap({target})"),
            "unwrap_or" => format!(
                "Astra.unwrap_or({target}, {})",
                first.unwrap_or_else(|| "nil".to_owned())
            ),
            "is_some" => format!("Astra.is_some({target})"),
            "is_none" => format!("Astra.is_none({target})"),
            "is_ok" => format!("Astra.is_ok({target})"),
            "is_err" => format!("Astra.is_err({target})"),
            "checked_add" | "wrapping_add" => format!(
                "Astra.wrap_add({target}, {})",
                first.unwrap_or_else(|| "0".to_owned())
            ),
            "checked_sub" | "wrapping_sub" => format!(
                "Astra.wrap_sub({target}, {})",
                first.unwrap_or_else(|| "0".to_owned())
            ),
            "checked_mul" | "wrapping_mul" => format!(
                "Astra.wrap_mul({target}, {})",
                first.unwrap_or_else(|| "0".to_owned())
            ),
            other => {
                if let Ok(index) = other.parse::<usize>() {
                    self.reject(
                        "NS8021",
                        "calling a tuple field is not supported by the Lua backend first slice",
                    );
                    format!("Astra.index({target}, {index})")
                } else {
                    let args = self.argument_list(arguments);
                    format!("({target}).{}({})", ident(other), args)
                }
            }
        }
    }

    /// Recursively translates a match pattern into a condition plus locals that
    /// bind its names from the matched value expression.
    fn pattern(&mut self, pattern: &Pattern, value: &str) -> (Vec<String>, String) {
        match &pattern.kind {
            PatternKind::Wildcard => (Vec::new(), "true".to_owned()),
            PatternKind::Identifier(name) => {
                (vec![format!("local {} = {}", ident(name), value)], "true".to_owned())
            }
            PatternKind::Literal(literal) => {
                (Vec::new(), format!("{value} == {}", self.literal(literal)))
            }
            PatternKind::Tuple(patterns) => {
                let mut bindings = Vec::new();
                let mut conditions = Vec::new();
                for (index, inner) in patterns.iter().enumerate() {
                    let accessed = format!("Astra.index({value}, {index})");
                    let (inner_bindings, condition) = self.pattern(inner, &accessed);
                    bindings.extend(inner_bindings);
                    conditions.push(condition);
                }
                if conditions.is_empty() {
                    conditions.push(format!("type({value}) == \"table\""));
                }
                (bindings, format!("({})", conditions.join(" and ")))
            }
            PatternKind::Constructor { path, arguments } => {
                let name = Self::path_name(path);
                match name {
                    "None" => (Vec::new(), format!("Astra.is_none({value})")),
                    "Some" | "Ok" | "Err" => {
                        let accessor = format!("{value}.__astra_value");
                        let (mut bindings, _) = self.pattern_first(arguments, &accessor);
                        let helper = match name {
                            "Some" => "Astra.is_some",
                            "Ok" => "Astra.is_ok",
                            _ => "Astra.is_err",
                        };
                        if bindings.is_empty() {
                            bindings.push("do end".to_owned());
                        }
                        (bindings, format!("{helper}({value})"))
                    }
                    _ => {
                        let (bindings, inner) = self.pattern_first(arguments, value);
                        let mut conditions = vec![format!("Astra.tag({value}) == \"{name}\"")];
                        if !inner.is_empty() {
                            conditions.push(inner);
                        }
                        (bindings, format!("({})", conditions.join(" and ")))
                    }
                }
            }
            PatternKind::Variant {
                path: _,
                variant,
                arguments,
            } => {
                let name = variant.as_str();
                match name {
                    "None" => (Vec::new(), format!("Astra.is_none({value})")),
                    "Some" | "Ok" | "Err" => {
                        let accessor = format!("{value}.__astra_value");
                        let arguments = arguments.as_deref().unwrap_or_default();
                        let (mut bindings, _) = self.pattern_first(arguments, &accessor);
                        let helper = match name {
                            "Some" => "Astra.is_some",
                            "Ok" => "Astra.is_ok",
                            _ => "Astra.is_err",
                        };
                        if bindings.is_empty() {
                            bindings.push("do end".to_owned());
                        }
                        (bindings, format!("{helper}({value})"))
                    }
                    _ => {
                        let mut bindings = Vec::new();
                        let mut conditions =
                            vec![format!("({value}).__astra_variant == \"{name}\"")];
                        if let Some(arguments) = arguments {
                            for (index, inner) in arguments.iter().enumerate() {
                                let accessed = format!("Astra.index({value}, {index})");
                                let (inner_bindings, condition) =
                                    self.pattern(inner, &accessed);
                                bindings.extend(inner_bindings);
                                conditions.push(condition);
                            }
                        }
                        (bindings, format!("({})", conditions.join(" and ")))
                    }
                }
            }
        }
    }

    /// Binds the first nested pattern of a single-field constructor/variant.
    fn pattern_first(&mut self, arguments: &[Pattern], value: &str) -> (Vec<String>, String) {
        match arguments.first() {
            Some(pattern) => self.pattern(pattern, value),
            None => (Vec::new(), String::new()),
        }
    }

    fn if_chain(
        &mut self,
        condition: &str,
        then_branch: &Block,
        else_branch: Option<&ElseBranch>,
        indent: usize,
    ) -> String {
        let mut out = format!("{}if ({condition}) then\n", pad(indent));
        out.push_str(&self.expression_block(then_branch, indent + 1));
        match else_branch {
            None => {}
            Some(ElseBranch::Block(block)) => {
                out.push_str(&pad(indent));
                out.push_str("else\n");
                out.push_str(&self.expression_block(block, indent + 1));
            }
            Some(ElseBranch::If(expression)) => {
                out.push_str(&self.nested_if(expression, indent));
            }
        }
        out.push_str(&pad(indent));
        out.push_str("end\n");
        out
    }

    fn nested_if(&mut self, expression: &Expr, indent: usize) -> String {
        if let ExprKind::If {
            condition,
            then_branch,
            else_branch,
        } = &expression.kind
        {
            let condition = self.expression(condition);
            let mut out = format!("{}elseif ({condition}) then\n", pad(indent));
            out.push_str(&self.expression_block(then_branch, indent + 1));
            match else_branch {
                Some(ElseBranch::Block(block)) => {
                    out.push_str(&pad(indent));
                    out.push_str("else\n");
                    out.push_str(&self.expression_block(block, indent + 1));
                }
                Some(ElseBranch::If(expression)) => {
                    out.push_str(&self.nested_if(expression, indent));
                }
                None => {}
            }
            return out;
        }
        let rendered = self.expression(expression);
        format!(
            "{}else\n{}{}\n",
            pad(indent),
            pad(indent + 1),
            format!("return {rendered}")
        )
    }

    /// Renders a block used as an expression, ensuring it returns a value.
    fn expression_block(&mut self, block: &Block, indent: usize) -> String {
        let mut out = String::new();
        if block.statements.is_empty() {
            out.push_str(&pad(indent));
            out.push_str("return nil\n");
            return out;
        }
        let last = block.statements.len() - 1;
        for (index, statement) in block.statements.iter().enumerate() {
            if index == last {
                if let StmtKind::Expr(expression) = &statement.kind {
                    let rendered = self.expression(expression);
                    out.push_str(&pad(indent));
                    out.push_str("return ");
                    out.push_str(&rendered);
                    out.push('\n');
                } else {
                    out.push_str(&self.statement(statement, indent));
                    if !matches!(statement.kind, StmtKind::Return { .. }) {
                        out.push_str(&pad(indent));
                        out.push_str("return nil\n");
                    }
                }
            } else {
                out.push_str(&self.statement(statement, indent));
            }
        }
        out
    }

    fn match_expression(&mut self, value: &Expr, arms: &[MatchArm]) -> String {
        let temporary = self.fresh("__astra_match_");
        let matched = self.expression(value);
        let mut out = format!("    local {temporary} = {matched}\n");
        for (index, arm) in arms.iter().enumerate() {
            let (bindings, condition) = self.pattern(&arm.pattern, &temporary);
            out.push_str(&pad(1));
            if index == 0 {
                out.push_str("if ");
            } else {
                out.push_str("elseif ");
            }
            out.push_str(&condition);
            out.push_str(" then\n");
            for binding in bindings {
                out.push_str(&pad(2));
                out.push_str(&binding);
                out.push('\n');
            }
            match &arm.body {
                MatchArmBody::Expr(expression) => {
                    let rendered = self.expression(expression);
                    out.push_str(&pad(2));
                    out.push_str("return ");
                    out.push_str(&rendered);
                    out.push('\n');
                }
                MatchArmBody::Block(block) => out.push_str(&self.expression_block(block, 2)),
            }
        }
        out.push_str("    else\n        return nil\n    end\n");
        format!("(function()\n{out}end)()")
    }

    fn assignment_statement(&mut self, target: &Expr, value: &Expr, indent: usize) -> String {
        let rendered_value = self.expression(value);
        let prefix = pad(indent);
        match &target.kind {
            ExprKind::Index { target: base, index } => {
                let base = self.expression(base);
                let index = self.expression(index);
                format!("{prefix}Astra.set_index({base}, {index}, {rendered_value})\n")
            }
            ExprKind::Member { target: base, member } => {
                if let Ok(index) = member.parse::<usize>() {
                    let base = self.expression(base);
                    format!("{prefix}Astra.set_index({base}, {index}, {rendered_value})\n")
                } else {
                    let base = self.expression(base);
                    format!("{prefix}({base}).{} = {rendered_value}\n", ident(member))
                }
            }
            _ => {
                let target = self.expression(target);
                format!("{prefix}{target} = {rendered_value}\n")
            }
        }
    }

    fn statement(&mut self, statement: &Stmt, indent: usize) -> String {
        let prefix = pad(indent);
        match &statement.kind {
            StmtKind::Let { name, value, .. } => {
                let name = ident(name);
                let rendered = self.expression(value);
                format!("{prefix}local {name} = {rendered}\n")
            }
            StmtKind::Return { value } => match value {
                Some(value) => {
                    let value = self.expression(value);
                    format!("{prefix}return {value}\n")
                }
                None => format!("{prefix}return\n"),
            },
            StmtKind::Break => format!("{prefix}break\n"),
            StmtKind::Continue => match self.continue_labels.last().cloned() {
                Some(label) => format!("{prefix}goto {label}\n"),
                None => self.reject("NS8021", "continue outside a loop is not supported"),
            },
            StmtKind::Defer(_) => self.reject(
                "NS8021",
                "defer is not supported by the Lua backend first slice",
            ),
            StmtKind::While { condition, body } => {
                let condition = self.expression(condition);
                let label = self.fresh("__astra_continue_");
                self.continue_labels.push(label.clone());
                let rendered_body = self.block(body, indent + 1);
                self.continue_labels.pop();
                format!(
                    "{prefix}while ({condition}) do\n{rendered_body}{prefix}    ::{label}::\n{prefix}end\n"
                )
            }
            StmtKind::For {
                binding,
                iterable,
                body,
            } => {
                let binding = ident(binding);
                let label = self.fresh("__astra_continue_");
                self.continue_labels.push(label.clone());
                let rendered_body = self.block(body, indent + 1);
                self.continue_labels.pop();
                let header = match &iterable.kind {
                    ExprKind::Range { start, end, inclusive } => {
                        let start = self.expression(start);
                        let end = self.expression(end);
                        let finish = if *inclusive {
                            end
                        } else {
                            format!("({end} - 1)")
                        };
                        format!("{prefix}for {binding} = {start}, {finish}, 1 do\n")
                    }
                    _ => {
                        let is_map = self.is_map_expr(iterable);
                        let iterable = self.expression(iterable);
                        let iterator = if is_map { "pairs" } else { "ipairs" };
                        format!("{prefix}for _, {binding} in {iterator}({iterable}) do\n")
                    }
                };
                format!("{header}{rendered_body}{prefix}    ::{label}::\n{prefix}end\n")
            }
            StmtKind::Expr(expression) => {
                if let ExprKind::Assign { target, value } = &expression.kind {
                    self.assignment_statement(target, value, indent)
                } else {
                    let rendered = self.expression(expression);
                    format!("{prefix}{rendered}\n")
                }
            }
            StmtKind::Scoped(scoped) => {
                if scoped.annotation.value == "manual" {
                    self.reject("NS8001", "@memory(manual) is not supported by the Lua backend");
                    return String::new();
                }
                let mut out = String::new();
                for statement in &scoped.statements {
                    out.push_str(&self.statement(statement, indent));
                }
                out
            }
        }
    }

    fn block(&mut self, block: &Block, indent: usize) -> String {
        let mut out = String::new();
        for statement in &block.statements {
            out.push_str(&self.statement(statement, indent));
        }
        out
    }

    fn script(&mut self, script: &ScriptBlock) -> String {
        self.reject(
            "NS8021",
            format!(
                "@script:{} is not supported by the Lua backend first slice",
                script.language
            ),
        )
    }

    fn item(&mut self, item: &Item) -> String {
        let attributes: String = item
            .attributes
            .iter()
            .map(|attribute| format!("-- attribute @{}\n", attribute.name))
            .collect();
        match &item.kind {
            ItemKind::Import(_) => self.reject(
                "NS8021",
                "cross-module imports are not supported by the Lua backend first slice",
            ),
            ItemKind::Export(_) => String::new(),
            ItemKind::Function(function) => {
                let name = if function.name == "main" {
                    "main".to_owned()
                } else {
                    ident(&function.name)
                };
                let parameters: Vec<String> = function
                    .parameters
                    .iter()
                    .map(|parameter| {
                        self.type_annotation(&parameter.ty);
                        ident(&parameter.name)
                    })
                    .collect();
                if let Some(return_type) = &function.return_type {
                    self.type_annotation(return_type);
                }
                let errors = self.error_set(&function.error_set);
                let body = self.block(&function.body, 1);
                format!(
                    "{attributes}local function {name}({}){errors}\n{body}end\n",
                    parameters.join(", ")
                )
            }
            ItemKind::Struct(declaration) => {
                let name = ident(&declaration.name);
                let fields: Vec<String> = match &declaration.fields {
                    StructFields::Named(fields) => fields
                        .iter()
                        .map(|field| {
                            self.type_annotation(&field.ty);
                            lua_string(&field.name)
                        })
                        .collect(),
                    StructFields::Tuple(fields) => fields
                        .iter()
                        .enumerate()
                        .map(|(index, field)| {
                            self.type_annotation(field);
                            lua_string(&index.to_string())
                        })
                        .collect(),
                };
                format!(
                    "{attributes}local {name} = Astra.struct({}, {{ {} }})\n",
                    lua_string(&declaration.name),
                    fields.join(", ")
                )
            }
            ItemKind::Enum(declaration) => {
                let name = ident(&declaration.name);
                let variants: Vec<String> = declaration
                    .variants
                    .iter()
                    .map(|variant| {
                        let label = lua_string(&variant.name);
                        match &variant.fields {
                            None => format!(
                                "    {} = Astra.variant({}, {}),\n",
                                ident(&variant.name),
                                lua_string(&declaration.name),
                                label
                            ),
                            Some(fields) => {
                                let parameters: Vec<String> = fields
                                    .iter()
                                    .enumerate()
                                    .map(|(index, field)| {
                                        self.type_annotation(&field.ty);
                                        match &field.name {
                                            Some(name) => ident(name),
                                            None => format!("__{index}"),
                                        }
                                    })
                                    .collect();
                                let initializers: Vec<String> = fields
                                    .iter()
                                    .enumerate()
                                    .map(|(index, field)| {
                                        let parameter = match &field.name {
                                            Some(name) => ident(name),
                                            None => format!("__{index}"),
                                        };
                                        let positional = format!("[{}] = {parameter}", index + 1);
                                        match &field.name {
                                            Some(name) => {
                                                let name = ident(name);
                                                format!("{name} = {parameter}, {positional}")
                                            }
                                            None => positional,
                                        }
                                    })
                                    .collect();
                                format!(
                                    "    {} = function({}) return Astra.variant({}, {}, {{ {} }}) end,\n",
                                    ident(&variant.name),
                                    parameters.join(", "),
                                    lua_string(&declaration.name),
                                    label,
                                    initializers.join(", ")
                                )
                            }
                        }
                    })
                    .collect();
                format!(
                    "{attributes}local {name} = {{\n    __astra_enum = {},\n{}}}\n",
                    lua_string(&declaration.name),
                    variants.join("")
                )
            }
            ItemKind::Constant(declaration) => {
                self.type_annotation(&declaration.ty);
                let value = self.expression(&declaration.value);
                format!("{attributes}local {} = {value}\n", ident(&declaration.name))
            }
            ItemKind::TypeAlias(declaration) => {
                let description = self.type_annotation(&declaration.ty);
                format!(
                    "{attributes}-- type alias {} = {description}\n",
                    ident(&declaration.name)
                )
            }
            ItemKind::ForeignModule(declaration) => {
                let module = ident(&declaration.name);
                for function in &declaration.functions {
                    for parameter in &function.parameters {
                        self.type_annotation(&parameter.ty);
                    }
                    self.type_annotation_option(&function.return_type);
                    self.error_set(&function.error_set);
                }
                format!(
                    "{attributes}local {module} = require({})\n",
                    lua_string(&declaration.name)
                )
            }
            ItemKind::ScriptBlock(script) => self.script(script),
            ItemKind::ScopedItems(scoped) => {
                if scoped.annotation.value == "manual" {
                    self.reject("NS8001", "@memory(manual) is not supported by the Lua backend");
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

    fn type_annotation_option(&mut self, ty: &Option<Type>) {
        if let Some(ty) = ty {
            self.type_annotation(ty);
        }
    }

    fn emit(mut self) -> Result<GeneratedLua, BackendError> {
        let mut body = String::new();
        let mut has_main = false;
        for item in &self.module.ast.items {
            if matches!(&item.kind, ItemKind::Function(function) if function.name == "main") {
                has_main = true;
            }
            body.push_str(&self.item(item));
        }
        if has_main {
            body.push_str("main()\n");
        }
        if let Some(error) = self.rejects.first() {
            return Err(error.clone());
        }
        let name = module_stem(&self.module.name);
        let source = format!(
            "-- Generated by astra-codegen-lua. Do not edit.\n-- module: {}\n-- integer policy: wrapping\n{}\n{}",
            self.module.name, PRELUDE, body
        );
        let manifest = format!(
            "[module]\nname = {}\ntarget = \"lua\"\n\n[files]\nsource = \"main.lua\"\nruntime = \"embedded\"\n",
            toml_string(&name)
        );
        let _ = &self.module.hir;
        Ok(GeneratedLua {
            source,
            manifest,
            target: TARGET.to_owned(),
        })
    }
}

pub fn emit(module: &LuaModule) -> Result<GeneratedLua, BackendError> {
    Emitter::new(module).emit()
}
