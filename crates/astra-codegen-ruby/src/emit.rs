//! Deterministic Ruby source emitter for the checked AST boundary.
//!
//! The emitter mirrors the structure of `astra-codegen-rust::emit` but targets
//! Ruby idioms: `def`/`end`, `each` loops, `case`/`when`, native arrays and
//! ordered hashes, struct classes, enum modules, and the embedded `AstraRT`
//! prelude for Option/Result wrappers and host helpers.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use astra_core::ast::{
    BinaryOp, Block, ElseBranch, Expr, ExprKind, FailArguments, FieldInit, Item, ItemKind,
    Literal, MapEntry, MatchArmBody, Pattern, PatternKind, ScriptBlock, Stmt, StmtKind,
    StructFields, Type, TypeKind, TypePath, UnaryOp,
};

use crate::runtime::PRELUDE;
use crate::{BackendError, GeneratedRuby, RubyModule, TARGET};

/// Ruby reserved words that cannot be used as plain local names/methods.
fn is_ruby_keyword(name: &str) -> bool {
    matches!(
        name,
        "BEGIN"
            | "END"
            | "alias"
            | "and"
            | "begin"
            | "break"
            | "case"
            | "class"
            | "def"
            | "defined?"
            | "do"
            | "else"
            | "elsif"
            | "end"
            | "ensure"
            | "false"
            | "for"
            | "if"
            | "in"
            | "module"
            | "next"
            | "nil"
            | "not"
            | "or"
            | "redo"
            | "rescue"
            | "retry"
            | "return"
            | "self"
            | "super"
            | "then"
            | "true"
            | "undef"
            | "unless"
            | "until"
            | "when"
            | "while"
            | "yield"
            | "__FILE__"
            | "__LINE__"
            | "__ENCODING__"
    )
}

/// Sanitizes a source identifier into a legal Ruby local/method identifier.
fn ident(name: &str) -> String {
    let mut out = String::with_capacity(name.len() + 1);
    for ch in name.chars() {
        if ch.is_alphanumeric() || ch == '_' {
            out.push(ch);
        } else if ch.is_ascii() {
            out.push('_');
        } else {
            out.push_str(&format!("_u{:x}_", ch as u32));
        }
    }
    if out.is_empty() {
        out.push('_');
    }
    if out.as_bytes()[0].is_ascii_digit() {
        out.insert(0, '_');
    }
    if is_ruby_keyword(&out) {
        out.push('_');
    }
    out
}

/// Sanitizes a source name into a Ruby constant (uppercase) identifier.
fn const_name(name: &str) -> String {
    let mut out = ident(name);
    if let Some(first) = out.get_mut(0..1) {
        first.make_ascii_uppercase();
    }
    out
}

/// Escapes a checked string literal for a Ruby double-quoted string.
fn string_literal(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '#' => out.push_str("\\#"),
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

/// Escapes a character literal as a one-character Ruby string.
fn char_literal(ch: char) -> String {
    match ch {
        '\\' => "\"\\\\\"".to_owned(),
        '"' => "\"\\\"\"".to_owned(),
        '\n' => "\"\\n\"".to_owned(),
        '\r' => "\"\\r\"".to_owned(),
        '\t' => "\"\\t\"".to_owned(),
        c if c.is_control() => format!("\"\\u{{{:x}}}\"", c as u32),
        other => format!("\"{other}\""),
    }
}

fn pad(indent: usize) -> String {
    "    ".repeat(indent)
}

struct Emitter<'a> {
    module: &'a RubyModule,
    /// Expression span to checked semantic type (used for wrap bit widths).
    annotations: HashMap<(usize, usize), astra_core::types::Type>,
    /// Struct/enum/alias names, used to recognize constructors and statics.
    type_names: BTreeSet<String>,
    /// Struct name -> whether it declares tuple fields.
    tuple_structs: BTreeSet<String>,
    /// (enum, variant) -> ordered field names, for payload destructuring.
    enum_variant_fields: BTreeMap<(String, String), Vec<String>>,
    foreign_modules: BTreeSet<String>,
    foreign_functions: BTreeSet<String>,
    rejects: Vec<BackendError>,
    has_main: bool,
    temporaries: usize,
}

impl<'a> Emitter<'a> {
    fn new(module: &'a RubyModule) -> Self {
        let mut annotations = HashMap::new();
        for annotation in &module.annotations {
            annotations.insert(
                (annotation.span.start, annotation.span.end),
                annotation.ty.clone(),
            );
        }
        let mut type_names = BTreeSet::new();
        let mut tuple_structs = BTreeSet::new();
        let mut enum_variant_fields = BTreeMap::new();
        let mut foreign_modules = BTreeSet::new();
        let mut foreign_functions = BTreeSet::new();
        for item in &module.ast.items {
            match &item.kind {
                ItemKind::Struct(decl) => {
                    type_names.insert(decl.name.clone());
                    if matches!(decl.fields, StructFields::Tuple(_)) {
                        tuple_structs.insert(decl.name.clone());
                    }
                }
                ItemKind::Enum(decl) => {
                    type_names.insert(decl.name.clone());
                    for variant in &decl.variants {
                        let names = variant
                            .fields
                            .as_ref()
                            .map(|fields| {
                                fields
                                    .iter()
                                    .enumerate()
                                    .map(|(index, field)| {
                                        field
                                            .name
                                            .clone()
                                            .unwrap_or_else(|| format!("value{index}"))
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();
                        enum_variant_fields
                            .insert((decl.name.clone(), variant.name.clone()), names);
                    }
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
            tuple_structs,
            enum_variant_fields,
            foreign_modules,
            foreign_functions,
            rejects: Vec::new(),
            has_main: false,
            temporaries: 0,
        }
    }

    fn reject(&mut self, code: &'static str, message: impl Into<String>) -> String {
        self.rejects
            .push(BackendError::new(code, message.into()));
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

    fn wrap_bits(&self, expression: &Expr) -> usize {
        use astra_core::types::Type as Sem;
        match self.type_of(expression) {
            Some(Sem::I8 | Sem::U8) => 8,
            Some(Sem::I16 | Sem::U16) => 16,
            Some(Sem::I32 | Sem::U32) => 32,
            Some(Sem::I64 | Sem::U64) => 64,
            _ => 64,
        }
    }

    /// Validates a declared type, rejecting unsupported surfaces. The returned
    /// string is a Ruby-facing comment label (Ruby itself is dynamically typed).
    fn check_type(&mut self, ty: &Type) -> String {
        match &ty.kind {
            TypeKind::Path(path) => self.check_path(path),
            TypeKind::Array(inner) => format!("Array<{}>", self.check_type(inner)),
            TypeKind::FixedArray(inner, length) => {
                format!("Array<{}; {}>", self.check_type(inner), length)
            }
            TypeKind::Map(key, value) => format!(
                "Hash<{}, {}>",
                self.check_type(key),
                self.check_type(value)
            ),
            TypeKind::Tuple(elements) => {
                let parts: Vec<String> = elements.iter().map(|t| self.check_type(t)).collect();
                format!("({})", parts.join(", "))
            }
            TypeKind::Function { .. } => self.reject(
                "NS8001",
                "function types are not supported by the Ruby backend first slice",
            ),
            TypeKind::Unit => "nil".to_owned(),
        }
    }

    fn check_path(&mut self, path: &TypePath) -> String {
        let name = path.segments.last().map(String::as_str).unwrap_or("");
        match name {
            "Task" | "Channel" | "Ptr" | "Region" => {
                return self.reject(
                    "NS8001",
                    format!("type '{name}' is not supported by the Ruby backend first slice"),
                );
            }
            _ => {}
        }
        match name {
            "Option" if path.arguments.len() == 1 => {
                format!("Option<{}>", self.check_type(&path.arguments[0]))
            }
            "Result" if path.arguments.len() == 2 => format!(
                "Result<{}, {}>",
                self.check_type(&path.arguments[0]),
                self.check_type(&path.arguments[1])
            ),
            _ => {
                let args: Vec<String> = path.arguments.iter().map(|t| self.check_type(t)).collect();
                if args.is_empty() {
                    ident(name)
                } else {
                    format!("{}<{}>", ident(name), args.join(", "))
                }
            }
        }
    }

    fn strip_suffix(text: &str) -> String {
        let mut cleaned = text.replace('_', "");
        for suffix in [
            "i8", "i16", "i32", "i64", "u8", "u16", "u32", "u64", "usize", "isize", "f32", "f64",
        ] {
            if cleaned.ends_with(suffix) {
                cleaned.truncate(cleaned.len() - suffix.len());
                break;
            }
        }
        cleaned
    }

    fn literal(&self, literal: &Literal) -> String {
        match literal {
            Literal::Integer(text) => Self::strip_suffix(text),
            Literal::Float(text) => Self::strip_suffix(text),
            Literal::String(text) => string_literal(text),
            Literal::Bytes(bytes) => format!(
                "[{}]",
                bytes
                    .iter()
                    .map(|byte| byte.to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Literal::Character(ch) => char_literal(*ch),
            Literal::Bool(value) => value.to_string(),
            Literal::Unit => "nil".to_owned(),
        }
    }

    /// Compiles a pattern to a `when` guard. `None` marks a wildcard arm, which
    /// is rendered as Ruby's `else`. Identifier bindings are appended to
    /// `bindings` so the arm body can destructuring-assign them.
    fn pattern(
        &mut self,
        pattern: &Pattern,
        value: &str,
        bindings: &mut Vec<String>,
    ) -> Option<String> {
        match &pattern.kind {
            PatternKind::Wildcard => None,
            PatternKind::Identifier(name) if name == "None" => Some(
                "->(__astra_v) { __astra_v.is_a?(AstraRT::Option) && __astra_v.none? }".to_owned(),
            ),
            PatternKind::Identifier(name) => {
                bindings.push(format!("{} = {}", ident(name), value));
                Some("->(__astra_v) { true }".to_owned())
            }
            PatternKind::Literal(literal) => Some(self.literal(literal)),
            PatternKind::Tuple(patterns) => {
                let length = patterns.len();
                for (index, inner) in patterns.iter().enumerate() {
                    if let PatternKind::Identifier(name) = &inner.kind {
                        bindings.push(format!("{} = {}[{}]", ident(name), value, index));
                    }
                }
                Some(format!(
                    "->(__astra_v) {{ __astra_v.is_a?(Array) && __astra_v.length == {length} }}"
                ))
            }
            PatternKind::Constructor { path, arguments } => {
                let name = path.segments.last().map(String::as_str).unwrap_or("");
                let first_binding = arguments.iter().find_map(|inner| match &inner.kind {
                    PatternKind::Identifier(binding) => Some(ident(binding)),
                    _ => None,
                });
                match name {
                    "Some" => {
                        if let Some(binding) = first_binding {
                            bindings.push(format!("{binding} = {value}.value"));
                        }
                        Some(
                            "->(__astra_v) { __astra_v.is_a?(AstraRT::Option) && __astra_v.some? }"
                                .to_owned(),
                        )
                    }
                    "None" => Some(
                        "->(__astra_v) { __astra_v.is_a?(AstraRT::Option) && __astra_v.none? }"
                            .to_owned(),
                    ),
                    "Ok" => {
                        if let Some(binding) = first_binding {
                            bindings.push(format!("{binding} = {value}.value"));
                        }
                        Some(
                            "->(__astra_v) { __astra_v.is_a?(AstraRT::Result) && __astra_v.ok? }"
                                .to_owned(),
                        )
                    }
                    "Err" => {
                        if let Some(binding) = first_binding {
                            bindings.push(format!("{binding} = {value}.error"));
                        }
                        Some(
                            "->(__astra_v) { __astra_v.is_a?(AstraRT::Result) && __astra_v.err? }"
                                .to_owned(),
                        )
                    }
                    _ => {
                        for (index, inner) in arguments.iter().enumerate() {
                            if let PatternKind::Identifier(binding) = &inner.kind {
                                bindings.push(format!("{} = {}[{}]", ident(binding), value, index));
                            }
                        }
                        Some(ident(name))
                    }
                }
            }
            PatternKind::Variant {
                path,
                variant,
                arguments,
            } => {
                let prefix = path.segments.last().map(String::as_str).unwrap_or("");
                let target = if self.type_names.contains(prefix) {
                    format!("{}::{}", ident(prefix), const_name(variant))
                } else {
                    const_name(variant)
                };
                let names = self
                    .enum_variant_fields
                    .get(&(prefix.to_owned(), variant.clone()))
                    .cloned()
                    .unwrap_or_default();
                if let Some(arguments) = arguments {
                    for (index, inner) in arguments.iter().enumerate() {
                        if let PatternKind::Identifier(binding) = &inner.kind {
                            let field = names
                                .get(index)
                                .cloned()
                                .unwrap_or_else(|| format!("value{index}"));
                            bindings.push(format!("{} = {}.{}", ident(binding), value, ident(&field)));
                        }
                    }
                }
                Some(target)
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
                    BinaryOp::AddWrap => {
                        let bits = self.wrap_bits(left);
                        return format!("AstraRT.wrap_add({lhs}, {rhs}, {bits})");
                    }
                    BinaryOp::SubtractWrap => {
                        let bits = self.wrap_bits(left);
                        return format!("AstraRT.wrap_sub({lhs}, {rhs}, {bits})");
                    }
                    BinaryOp::MultiplyWrap => {
                        let bits = self.wrap_bits(left);
                        return format!("AstraRT.wrap_mul({lhs}, {rhs}, {bits})");
                    }
                    BinaryOp::DivideWrap => {
                        let bits = self.wrap_bits(left);
                        return format!("AstraRT.wrap_div({lhs}, {rhs}, {bits})");
                    }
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
                let lhs = self.expression(target);
                let rhs = self.expression(value);
                format!("{lhs} = {rhs}")
            }
            ExprKind::Call { callee, arguments } => self.call(callee, arguments),
            ExprKind::Index { target, index } => {
                let target = self.expression(target);
                let index = self.expression(index);
                format!("{target}[{index}]")
            }
            ExprKind::Member { target, member } => {
                if let ExprKind::Identifier(name) = &target.kind {
                    if self
                        .enum_variant_fields
                        .contains_key(&(name.clone(), member.clone()))
                    {
                        return format!("{}::{}.new", ident(name), const_name(member));
                    }
                    if self.foreign_modules.contains(name) {
                        return format!("{}.{}", const_name(name), ident(member));
                    }
                }
                format!("{}.{}", self.expression(target), ident(member))
            }
            ExprKind::TypeArguments { target, .. } => self.expression(target),
            ExprKind::Range { start, end, inclusive } => {
                let start = self.expression(start);
                let end = self.expression(end);
                if *inclusive {
                    format!("({start}..{end})")
                } else {
                    format!("({start}...{end})")
                }
            }
            ExprKind::Propagate(inner) => {
                let inner = self.expression(inner);
                format!("AstraRT.propagate({inner})")
            }
            ExprKind::Array(elements) => format!(
                "[{}]",
                elements
                    .iter()
                    .map(|e| self.expression(e))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            ExprKind::Map(entries) => self.map_literal(entries),
            ExprKind::Tuple(elements) => format!(
                "[{}]",
                elements
                    .iter()
                    .map(|e| self.expression(e))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            ExprKind::StructInit { path, fields } => {
                let name = path.segments.last().map(String::as_str).unwrap_or("");
                let base = ident(name);
                if self.tuple_structs.contains(name) {
                    let parts: Vec<String> = fields.iter().map(|f| self.expression(&f.value)).collect();
                    format!("{base}.new({})", parts.join(", "))
                } else {
                    let parts: Vec<String> = fields
                        .iter()
                        .map(|field| {
                            format!(
                                "{}: {}",
                                ident(&field.name),
                                self.expression(&field.value)
                            )
                        })
                        .collect();
                    format!("{base}.new({})", parts.join(", "))
                }
            }
            ExprKind::Block(block) => format!("begin\n{}end", self.block(block, 1)),
            ExprKind::If {
                condition,
                then_branch,
                else_branch,
            } => {
                // A `begin ... end` wrapper keeps a multi-line conditional a
                // single expression when it appears after `return` or `=`.
                let rendered = self.if_expr(condition, then_branch, else_branch, 1, "if");
                format!("begin\n{rendered}\nend")
            }
            ExprKind::Match { value, arms } => self.match_expr(value, arms),
            ExprKind::Spawn { .. } => self.reject(
                "NS8021",
                "spawn is not supported by the Ruby backend first slice",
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
                    format!("fail({rendered}) is not supported by the Ruby backend first slice"),
                )
            }
            ExprKind::Panic { message } => {
                let message = self.expression(message);
                format!("raise({message})")
            }
            ExprKind::Abort { message } => {
                let message = self.expression(message);
                format!("AstraRT.abort({message})")
            }
        }
    }

    fn map_literal(&mut self, entries: &[MapEntry]) -> String {
        let parts: Vec<String> = entries
            .iter()
            .map(|entry| {
                format!(
                    "{} => {}",
                    self.expression(&entry.key),
                    self.expression(&entry.value)
                )
            })
            .collect();
        format!("{{ {} }}", parts.join(", "))
    }

    fn if_expr(
        &mut self,
        condition: &Expr,
        then_branch: &Block,
        else_branch: &Option<ElseBranch>,
        indent: usize,
        head: &str,
    ) -> String {
        let pad0 = pad(indent);
        let has_elsif = matches!(else_branch, Some(ElseBranch::If(_)));
        let (keyword, rendered_condition) = if head == "elsif" {
            ("elsif", self.expression(condition))
        } else if let ExprKind::Unary {
            operator: UnaryOp::Not,
            operand,
        } = &condition.kind
        {
            if has_elsif {
                // Ruby does not allow `elsif` on an `unless`; keep a normal
                // `if` with an explicit negation for else-if chains.
                ("if", format!("!({})", self.expression(operand)))
            } else {
                ("unless", self.expression(operand))
            }
        } else {
            ("if", self.expression(condition))
        };
        let mut out = format!(
            "{pad0}{keyword} {rendered_condition}\n{}",
            self.block(then_branch, indent + 1)
        );
        match else_branch {
            None => out.push_str(&format!("{pad0}end")),
            Some(ElseBranch::Block(block)) => {
                out.push_str(&format!("{pad0}else\n{}", self.block(block, indent + 1)));
                out.push_str(&format!("{pad0}end"));
            }
            Some(ElseBranch::If(nested)) => {
                if let ExprKind::If {
                    condition,
                    then_branch,
                    else_branch,
                } = &nested.kind
                {
                    out.push_str(&self.if_expr(
                        condition,
                        then_branch,
                        else_branch,
                        indent,
                        "elsif",
                    ));
                } else {
                    let rendered = self.expression(nested);
                    out.push_str(&format!("{pad0}else\n{pad0}    {rendered}\n{pad0}end"));
                }
            }
        }
        out
    }

    fn match_expr(&mut self, value: &Expr, arms: &[astra_core::ast::MatchArm]) -> String {
        let scrutinee = self.fresh();
        let value = self.expression(value);
        // `begin ... end` keeps the whole match a single expression, even when
        // it follows `return` or `=` on the same source line.
        let mut out = format!("    {scrutinee} = {value}\n    case {scrutinee}\n");
        let mut fallback: Option<String> = None;
        for arm in arms {
            let mut bindings = Vec::new();
            let guard = self.pattern(&arm.pattern, &scrutinee, &mut bindings);
            let rendered = match &arm.body {
                MatchArmBody::Expr(expression) => {
                    format!("        {}\n", self.expression(expression))
                }
                MatchArmBody::Block(block) => self.block(block, 2),
            };
            let bind_lines: String = bindings
                .iter()
                .map(|line| format!("        {line}\n"))
                .collect();
            let body = format!("{bind_lines}{rendered}");
            match guard {
                None => fallback = Some(body),
                Some(guard) => out.push_str(&format!("    when {guard}\n{body}")),
            }
        }
        if let Some(body) = fallback {
            out.push_str(&format!("    else\n{body}"));
        }
        out.push_str("    end");
        format!("begin\n{out}\nend")
    }

    #[allow(clippy::too_many_lines)]
    fn call(&mut self, callee: &Expr, arguments: &[Expr]) -> String {
        let callee = if let ExprKind::TypeArguments { target, .. } = &callee.kind {
            target.as_ref()
        } else {
            callee
        };
        let args: Vec<String> = arguments.iter().map(|e| self.expression(e)).collect();
        if let ExprKind::Identifier(name) = &callee.kind {
            match name.as_str() {
                "Some" => return format!("AstraRT::Option.some({})", args.join(", ")),
                "Ok" => return format!("AstraRT::Result.ok({})", args.join(", ")),
                "Err" => return format!("AstraRT::Result.err({})", args.join(", ")),
                "print" => return format!("AstraRT.print({})", args.join(", ")),
                "println" | "puts" => return format!("AstraRT.puts({})", args.join(", ")),
                "assert" => {
                    if args.is_empty() {
                        return self.reject("NS8021", "assert expects a condition");
                    }
                    let condition = &args[0];
                    let message = args
                        .get(1)
                        .cloned()
                        .unwrap_or_else(|| string_literal("assertion failed"));
                    return format!("AstraRT.assert_cond({condition}, {message})");
                }
                "dbg" => {
                    return self.reject(
                        "NS8021",
                        "dbg is not supported by the Ruby backend first slice",
                    );
                }
                _ => {}
            }
            if self.type_names.contains(name) {
                return format!("{}.new({})", ident(name), args.join(", "));
            }
            if self.foreign_functions.contains(name) {
                return format!(
                    "AstraRT.foreign_call(\"foreign\", \"{}\", [{}])",
                    ident(name),
                    args.join(", ")
                );
            }
            return format!("{}({})", ident(name), args.join(", "));
        }
        if let ExprKind::Member { target, member } = &callee.kind {
            if let ExprKind::Identifier(name) = &target.kind {
                if name == "bytes" && member == "new" {
                    let length = arguments
                        .first()
                        .map(|e| self.expression(e))
                        .unwrap_or_else(|| "0".to_owned());
                    return format!("AstraRT.bytes_new({length})");
                }
                if self.foreign_modules.contains(name) {
                    return format!(
                        "{}.{}({})",
                        const_name(name),
                        ident(member),
                        args.join(", ")
                    );
                }
                if self
                    .enum_variant_fields
                    .contains_key(&(name.clone(), member.clone()))
                {
                    return format!(
                        "{}::{}.new({})",
                        ident(name),
                        const_name(member),
                        args.join(", ")
                    );
                }
                if self.type_names.contains(name) {
                    return format!("{}::{}({})", ident(name), ident(member), args.join(", "));
                }
            }
            return self.method_call(target, member, arguments);
        }
        let target = self.expression(callee);
        format!("{target}.call({})", args.join(", "))
    }

    fn method_call(&mut self, target: &Expr, member: &str, arguments: &[Expr]) -> String {
        let args: Vec<String> = arguments.iter().map(|e| self.expression(e)).collect();
        let first = || args.first().cloned().unwrap_or_else(|| "nil".to_owned());
        let second = || args.get(1).cloned().unwrap_or_else(|| "nil".to_owned());
        let value = self.expression(target);
        match member {
            "len" => format!("{value}.length"),
            "char_count" => format!("AstraRT.str_char_count({value})"),
            "slice" => {
                if args.len() != 2 {
                    return self.reject("NS8021", "slice expects two bounds");
                }
                format!("AstraRT.str_slice({value}, {}, {})", first(), second())
            }
            "push" => format!("{value}.push({})", first()),
            "insert" => format!("AstraRT.hash_insert({value}, {}, {})", first(), second()),
            "get" => format!("AstraRT.hash_get({value}, {})", first()),
            "contains_key" | "contains" => format!("{value}.key?({})", first()),
            "is_empty" => format!("{value}.empty?"),
            "is_some" => format!("{value}.some?"),
            "is_none" => format!("{value}.none?"),
            "is_ok" => format!("{value}.ok?"),
            "is_err" => format!("{value}.err?"),
            "unwrap" => format!("{value}.unwrap"),
            "unwrap_err" => format!("{value}.unwrap_err"),
            "unwrap_or" => format!("AstraRT.unwrap_or({value}, {})", first()),
            "error" => format!("{value}.error"),
            "remove" | "delete" => format!("{value}.delete({})", first()),
            "bytes" => format!("AstraRT.str_bytes({value})"),
            "chars" => format!("{value}.chars.to_a"),
            "to_int" => format!("AstraRT.parse_int({value})"),
            _ => return self.reject(
                "NS8021",
                format!("method '{member}' is not supported by the Ruby backend first slice"),
            ),
        }
    }

    fn statement(&mut self, statement: &Stmt, indent: usize, _tail: bool) -> String {
        let prefix = pad(indent);
        match &statement.kind {
            StmtKind::Let {
                name,
                ty,
                value,
                ..
            } => {
                if let Some(ty) = ty {
                    self.check_type(ty);
                }
                format!("{prefix}{} = {}\n", ident(name), self.expression(value))
            }
            StmtKind::Return { value } => match value {
                Some(value) => format!("{prefix}return {}\n", self.expression(value)),
                None => format!("{prefix}return\n"),
            },
            StmtKind::Break => format!("{prefix}break\n"),
            StmtKind::Continue => format!("{prefix}next\n"),
            StmtKind::Defer(_) => {
                self.reject(
                    "NS8021",
                    "defer is not supported by the Ruby backend first slice",
                );
                String::new()
            }
            StmtKind::While { condition, body } => format!(
                "{prefix}while {}\n{}{prefix}end\n",
                self.expression(condition),
                self.block(body, indent + 1)
            ),
            StmtKind::For {
                binding,
                iterable,
                body,
            } => {
                let iterable = match &iterable.kind {
                    ExprKind::Range { start, end, inclusive } => {
                        let start = self.expression(start);
                        let end = self.expression(end);
                        if *inclusive {
                            format!("({start}..{end})")
                        } else {
                            format!("({start}...{end})")
                        }
                    }
                    _ => self.expression(iterable),
                };
                format!(
                    "{prefix}{iterable}.each do |{}|\n{}{prefix}end\n",
                    ident(binding),
                    self.block(body, indent + 1)
                )
            }
            StmtKind::Expr(expression) => format!("{prefix}{}\n", self.expression(expression)),
            StmtKind::Scoped(scoped) => {
                if scoped.annotation.value == "manual" {
                    self.reject(
                        "NS8001",
                        "@memory(manual) is not supported by the Ruby backend",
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
        let mut out = String::new();
        for statement in &block.statements {
            out.push_str(&self.statement(statement, indent, false));
        }
        out
    }

    fn script(&mut self, script: &ScriptBlock) -> String {
        self.reject(
            "NS8021",
            format!(
                "@script:{} is not supported by the Ruby backend first slice",
                script.language
            ),
        )
    }

    fn item(&mut self, item: &Item) -> String {
        let header: String = item
            .attributes
            .iter()
            .filter(|attribute| attribute.name != "export_as")
            .map(|attribute| format!("# attribute @{}\n", attribute.name))
            .collect();
        match &item.kind {
            ItemKind::Import(_) => self.reject(
                "NS8021",
                "cross-module imports are not supported by the Ruby backend first slice",
            ),
            ItemKind::Export(_) => String::new(),
            ItemKind::Function(function) => {
                if function.error_set.len() > 1 {
                    self.reject(
                        "NS8001",
                        "multiple error effects are not supported by the Ruby backend first slice",
                    );
                }
                for error in &function.error_set {
                    self.check_path(error);
                }
                let label = self.check_type_opt(&function.return_type);
                let name = if function.name == "main" {
                    self.has_main = true;
                    "main".to_owned()
                } else {
                    ident(&function.name)
                };
                let parameters: Vec<String> = function
                    .parameters
                    .iter()
                    .map(|parameter| {
                        self.check_type(&parameter.ty);
                        ident(&parameter.name)
                    })
                    .collect();
                let body = self.block(&function.body, 1);
                let comment = if label.is_empty() {
                    String::new()
                } else {
                    format!("  # return: {label}\n")
                };
                format!(
                    "{header}def {name}({})\n{comment}{body}end\n",
                    parameters.join(", ")
                )
            }
            ItemKind::Struct(declaration) => {
                let name = ident(&declaration.name);
                match &declaration.fields {
                    StructFields::Named(fields) => {
                        let readers: Vec<String> =
                            fields.iter().map(|f| format!(":{}", ident(&f.name))).collect();
                        let params: Vec<String> = fields
                            .iter()
                            .map(|f| {
                                self.check_type(&f.ty);
                                format!("{}: nil", ident(&f.name))
                            })
                            .collect();
                        let assigns: String = fields
                            .iter()
                            .map(|f| format!("    @{} = {}\n", ident(&f.name), ident(&f.name)))
                            .collect();
                        format!(
                            "{header}class {name}\n  attr_accessor {}\n  def initialize({})\n{assigns}  end\nend\n",
                            readers.join(", "),
                            params.join(", ")
                        )
                    }
                    StructFields::Tuple(fields) => {
                        let readers: Vec<String> = (0..fields.len())
                            .map(|index| format!(":value{index}"))
                            .collect();
                        let params: Vec<String> = (0..fields.len())
                            .map(|index| format!("value{index}"))
                            .collect();
                        let assigns: String = (0..fields.len())
                            .map(|index| format!("    @value{index} = value{index}\n"))
                            .collect();
                        for field in fields {
                            self.check_type(field);
                        }
                        format!(
                            "{header}class {name}\n  attr_accessor {}\n  def initialize({})\n{assigns}  end\nend\n",
                            readers.join(", "),
                            params.join(", ")
                        )
                    }
                }
            }
            ItemKind::Enum(declaration) => {
                let module = ident(&declaration.name);
                let mut variants = String::new();
                let mut constants = Vec::new();
                for variant in &declaration.variants {
                    let variant_name = const_name(&variant.name);
                    constants.push(format!("{module}::{variant_name}"));
                    let names = self
                        .enum_variant_fields
                        .get(&(declaration.name.clone(), variant.name.clone()))
                        .cloned()
                        .unwrap_or_default();
                    match &variant.fields {
                        None => variants.push_str(&format!("  class {variant_name}\n  end\n")),
                        Some(fields) => {
                            for field in fields {
                                self.check_type(&field.ty);
                            }
                            let readers: Vec<String> = names
                                .iter()
                                .map(|name| format!(":{}", ident(name)))
                                .collect();
                            let params: Vec<String> =
                                names.iter().map(|name| ident(name)).collect();
                            let assigns: String = names
                                .iter()
                                .map(|name| format!("    @{} = {}\n", ident(name), ident(name)))
                                .collect();
                            variants.push_str(&format!(
                                "  class {variant_name}\n    attr_reader {}\n    def initialize({})\n{assigns}    end\n  end\n",
                                readers.join(", "),
                                params.join(", ")
                            ));
                        }
                    }
                }
                format!(
                    "{header}module {module}\n{variants}end\n# enum constants: {}\n",
                    constants.join(", ")
                )
            }
            ItemKind::Constant(declaration) => {
                let name = const_name(&declaration.name);
                self.check_type(&declaration.ty);
                let value = self.expression(&declaration.value);
                format!("{header}{name} = {value}\n")
            }
            ItemKind::TypeAlias(declaration) => {
                let alias = self.check_type(&declaration.ty);
                format!("{header}# type alias {} = {alias}\n", ident(&declaration.name))
            }
            ItemKind::ForeignModule(declaration) => {
                // The embedded runtime deliberately has no Ruby-side foreign
                // dispatcher; emitting a raising stub silently changed program
                // behaviour, so reject the surface instead.
                self.reject(
                    "NS8021",
                    "foreign modules are not supported by the Ruby backend first slice",
                );
                let module = const_name(&declaration.name);
                let mut functions = String::new();
                for function in &declaration.functions {
                    let fname = ident(&function.name);
                    self.check_type_opt(&function.return_type);
                    for parameter in &function.parameters {
                        self.check_type(&parameter.ty);
                    }
                    let params: Vec<String> = function
                        .parameters
                        .iter()
                        .map(|parameter| ident(&parameter.name))
                        .collect();
                    functions.push_str(&format!(
                        "  def self.{fname}({})\n    AstraRT.foreign_call({}, :{fname}, [{}])\n  end\n",
                        params.join(", "),
                        string_literal(&declaration.name),
                        params.join(", ")
                    ));
                }
                format!(
                    "{header}require '{}'\nmodule {module}\n{functions}end\n",
                    ident(&declaration.name)
                )
            }
            ItemKind::ScriptBlock(script) => self.script(script),
            ItemKind::ScopedItems(scoped) => {
                if scoped.annotation.value == "manual" {
                    self.reject(
                        "NS8001",
                        "@memory(manual) is not supported by the Ruby backend",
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

    fn check_type_opt(&mut self, ty: &Option<Type>) -> String {
        ty.as_ref().map(|t| self.check_type(t)).unwrap_or_default()
    }

    fn emit(mut self) -> Result<GeneratedRuby, BackendError> {
        let mut body = String::new();
        for item in &self.module.ast.items {
            body.push_str(&self.item(item));
        }
        if self.has_main {
            body.push_str("\nif $PROGRAM_NAME == __FILE__\n    main\nend\n");
        }
        if let Some(error) = self.rejects.first() {
            return Err(error.clone());
        }
        let stem = module_stem(&self.module.name);
        let source = format!(
            "# Generated by astra-codegen-ruby. Do not edit.\n# module: {}\n{}\n{}",
            self.module.name, PRELUDE, body
        );
        let manifest = format!(
            "# Generated by astra-codegen-ruby. Do not edit.\nname = \"{}\"\ntarget = \"{}\"\nentrypoint = \"{}.rb\"\n",
            stem, TARGET, stem
        );
        Ok(GeneratedRuby {
            source,
            manifest,
            target: TARGET.to_owned(),
        })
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

/// Emits Ruby source for a checked module.
pub fn emit(module: &RubyModule) -> Result<GeneratedRuby, BackendError> {
    Emitter::new(module).emit()
}
