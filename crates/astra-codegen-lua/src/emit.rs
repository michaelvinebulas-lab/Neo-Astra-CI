//! Lua source emitter for the checked typed-IR boundary.
//!
//! The emitter follows the shape of `astra-codegen-rust`: it consumes the AST
//! directly, uses type annotations only for disambiguating map operations and
//! integer widths, and records stable rejections instead of silently changing
//! semantics. Constructs with no expression form in Lua (`match`, blocks,
//! `if`) are lowered to real Lua statements in statement position so that
//! `return`/`break`/`continue` reach the enclosing function or loop. In
//! expression position they still use an IIFE, but control transfer across
//! that boundary is rejected with `NS8021`.

use std::collections::{BTreeSet, HashMap};

use astra_core::ast::{
    BinaryOp, Block, ElseBranch, Expr, ExprKind, FailArguments, FieldInit, Item, ItemKind, Literal,
    MapEntry, MatchArm, MatchArmBody, Pattern, PatternKind, ScriptBlock, Stmt, StmtKind,
    StructFields, Type, TypeKind, TypePath, UnaryOp,
};
use astra_core::literal::{float_suffix, integer_suffix};
use astra_core::types::Type as SemType;

use crate::runtime::PRELUDE;
use crate::{BackendError, GeneratedLua, LuaModule, TARGET};

/// Lua keywords (5.1 through 5.4) that cannot be plain identifiers.
fn is_lua_keyword(name: &str) -> bool {
    matches!(
        name,
        "and"
            | "break"
            | "do"
            | "else"
            | "elseif"
            | "end"
            | "false"
            | "for"
            | "function"
            | "goto"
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

fn is_plain_lua_ident(name: &str) -> bool {
    let mut characters = name.chars();
    match characters.next() {
        Some(first) if first.is_ascii_alphabetic() || first == '_' => {}
        _ => return false,
    }
    !is_lua_keyword(name) && characters.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

/// Sanitizes an Astra identifier into a legal, deterministic Lua identifier.
/// Global collision handling is done by `Emitter::name`.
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
            // U+0080..U+009F are Unicode control characters, but a decimal
            // Lua escape would emit a raw invalid UTF-8 byte. Encode them as
            // their UTF-8 byte sequence instead.
            c if (0x80..=0x9f).contains(&(c as u32)) => {
                let mut buffer = [0_u8; 4];
                for byte in c.encode_utf8(&mut buffer).bytes() {
                    out.push_str(&format!("\\{byte}"));
                }
            }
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

/// Comments cannot contain newlines or other control characters: they would
/// let a module name inject arbitrary Lua source.
fn comment_text(value: &str) -> String {
    value
        .chars()
        .map(|ch| {
            if ch.is_control() || ch.is_whitespace() {
                '_'
            } else {
                ch
            }
        })
        .collect()
}

/// Escapes all control characters for a TOML basic string.
fn toml_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Returns `(width, signed)` for a primitive integer type name.
fn width_from_name(name: &str) -> Option<(u32, bool)> {
    match name {
        "i8" => Some((8, true)),
        "i16" => Some((16, true)),
        "i32" => Some((32, true)),
        "i64" => Some((64, true)),
        "isize" => Some((64, true)),
        "u8" => Some((8, false)),
        "u16" => Some((16, false)),
        "u32" => Some((32, false)),
        "u64" => Some((64, false)),
        "usize" => Some((64, false)),
        _ => None,
    }
}

fn semantic_width(ty: &SemType) -> Option<(u32, bool)> {
    match ty {
        SemType::I8 => Some((8, true)),
        SemType::I16 => Some((16, true)),
        SemType::I32 => Some((32, true)),
        SemType::I64 | SemType::Isize => Some((64, true)),
        SemType::U8 => Some((8, false)),
        SemType::U16 => Some((16, false)),
        SemType::U32 => Some((32, false)),
        SemType::U64 | SemType::Usize => Some((64, false)),
        SemType::Result(ok, _) | SemType::Option(ok) => semantic_width(ok),
        SemType::Named(name, _) => width_from_name(name),
        _ => None,
    }
}

fn ast_width(ty: &Type) -> Option<(u32, bool)> {
    if let TypeKind::Path(path) = &ty.kind {
        width_from_name(path.segments.last().map(String::as_str).unwrap_or_default())
    } else {
        None
    }
}

// ── Control-transfer detection ───────────────────────────────────────────────
//
// A Lua IIFE is a new function boundary. `return`/`break`/`continue` inside one
// cannot reach the enclosing function or loop, so constructs that need an IIFE
// must reject them rather than emit invalid or silently different Lua.

fn block_has_transfer(block: &Block) -> bool {
    block.statements.iter().any(stmt_has_transfer)
}

fn stmt_has_transfer(statement: &Stmt) -> bool {
    match &statement.kind {
        StmtKind::Return { .. } | StmtKind::Break | StmtKind::Continue => true,
        StmtKind::Defer(inner) => stmt_has_transfer(inner),
        StmtKind::While { body, .. } | StmtKind::For { body, .. } => block_has_transfer(body),
        StmtKind::Scoped(scoped) => scoped.statements.iter().any(stmt_has_transfer),
        StmtKind::Let { value, .. } | StmtKind::Expr(value) => expr_has_transfer(value),
    }
}

fn expr_has_transfer(expression: &Expr) -> bool {
    match &expression.kind {
        ExprKind::Literal(_) | ExprKind::Identifier(_) => false,
        ExprKind::Unary { operand, .. } | ExprKind::Propagate(operand) => {
            expr_has_transfer(operand)
        }
        ExprKind::Binary { left, right, .. } => expr_has_transfer(left) || expr_has_transfer(right),
        ExprKind::Assign { target, value } => expr_has_transfer(target) || expr_has_transfer(value),
        ExprKind::Call { callee, arguments } => {
            expr_has_transfer(callee) || arguments.iter().any(expr_has_transfer)
        }
        ExprKind::Index { target, index } => expr_has_transfer(target) || expr_has_transfer(index),
        ExprKind::Member { target, .. } | ExprKind::TypeArguments { target, .. } => {
            expr_has_transfer(target)
        }
        ExprKind::Range { start, end, .. } => expr_has_transfer(start) || expr_has_transfer(end),
        ExprKind::Array(elements) | ExprKind::Tuple(elements) => {
            elements.iter().any(expr_has_transfer)
        }
        ExprKind::Map(entries) => entries
            .iter()
            .any(|entry| expr_has_transfer(&entry.key) || expr_has_transfer(&entry.value)),
        ExprKind::StructInit { fields, .. } => {
            fields.iter().any(|field| expr_has_transfer(&field.value))
        }
        ExprKind::Block(block) => block_has_transfer(block),
        ExprKind::If {
            condition,
            then_branch,
            else_branch,
        } => {
            expr_has_transfer(condition)
                || block_has_transfer(then_branch)
                || else_branch.as_ref().is_some_and(|branch| match branch {
                    ElseBranch::Block(block) => block_has_transfer(block),
                    ElseBranch::If(expression) => expr_has_transfer(expression),
                })
        }
        ExprKind::Match { value, arms } => {
            expr_has_transfer(value)
                || arms.iter().any(|arm| match &arm.body {
                    MatchArmBody::Expr(expression) => expr_has_transfer(expression),
                    MatchArmBody::Block(block) => block_has_transfer(block),
                })
        }
        ExprKind::Spawn { body } => block_has_transfer(body),
        ExprKind::Fail { arguments, .. } => match arguments {
            FailArguments::Tuple(values) => values.iter().any(expr_has_transfer),
            FailArguments::Struct(fields) => {
                fields.iter().any(|field| expr_has_transfer(&field.value))
            }
        },
        ExprKind::Panic { message } | ExprKind::Abort { message } => expr_has_transfer(message),
    }
}

fn is_value_expression(expression: &Expr) -> bool {
    matches!(
        expression.kind,
        ExprKind::If { .. } | ExprKind::Match { .. } | ExprKind::Block(_)
    )
}

struct Emitter<'a> {
    module: &'a LuaModule,
    /// Expression span to checked semantic type, used to disambiguate map
    /// operations from array operations and to recover integer widths.
    annotations: HashMap<(usize, usize), SemType>,
    type_names: BTreeSet<String>,
    tuple_structs: BTreeSet<String>,
    foreign_modules: BTreeSet<String>,
    rejects: Vec<BackendError>,
    temporaries: usize,
    /// Labels for `continue`, innermost loop last.
    continue_labels: Vec<String>,
    /// Deterministic, collision-free spelling of every user identifier.
    names: HashMap<String, String>,
    used_names: BTreeSet<String>,
    /// Types of `let` bindings and parameters in the current function.
    variables: HashMap<String, SemType>,
    /// Bindings initialized from a map literal (or annotated as a map).
    map_variables: BTreeSet<String>,
    /// Bindings annotated as `str`: string iteration must go through
    /// `Astra.chars`, never `ipairs` (which requires a table).
    string_variables: BTreeSet<String>,
    /// Width expected by the enclosing `let` annotation, used when a call has
    /// no checked annotation of its own.
    expected_width: Option<(u32, bool)>,
    /// Fallible functions return tagged `Astra.ok(...)` values.
    wrap_returns: bool,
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
        let mut tuple_structs = BTreeSet::new();
        let mut foreign_modules = BTreeSet::new();
        for item in &module.ast.items {
            match &item.kind {
                ItemKind::Struct(declaration) => {
                    type_names.insert(declaration.name.clone());
                    if matches!(declaration.fields, StructFields::Tuple(_)) {
                        tuple_structs.insert(declaration.name.clone());
                    }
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
        let mut emitter = Self {
            module,
            annotations,
            type_names,
            tuple_structs,
            foreign_modules,
            rejects: Vec::new(),
            temporaries: 0,
            continue_labels: Vec::new(),
            names: HashMap::new(),
            used_names: BTreeSet::new(),
            variables: HashMap::new(),
            map_variables: BTreeSet::new(),
            string_variables: BTreeSet::new(),
            expected_width: None,
            wrap_returns: false,
        };
        emitter.collect_names();
        emitter
    }

    // ── Identifier hygiene ───────────────────────────────────────────────────

    fn bind_name(&mut self, raw: &str) {
        if self.names.contains_key(raw) {
            return;
        }
        if raw == "Astra" || raw.starts_with("__astra_") {
            self.reject(
                "NS8021",
                format!("identifier '{raw}' is reserved by the Lua backend runtime"),
            );
        }
        let base = ident(raw);
        let mut candidate = base.clone();
        let mut counter = 2;
        while self.used_names.contains(&candidate) {
            candidate = format!("{base}_{counter}");
            counter += 1;
        }
        self.used_names.insert(candidate.clone());
        self.names.insert(raw.to_owned(), candidate);
    }

    fn name(&self, raw: &str) -> String {
        self.names.get(raw).cloned().unwrap_or_else(|| ident(raw))
    }

    /// The canonical spelling of a struct field. Shape declarations,
    /// initializers, and member access all go through this one method.
    fn field_key(&self, name: &str) -> String {
        if name.parse::<usize>().is_ok() {
            name.to_owned()
        } else {
            self.name(name)
        }
    }

    fn field_assignment_key(&self, name: &str) -> String {
        let key = self.field_key(name);
        if let Ok(index) = key.parse::<usize>() {
            format!("[{index}]")
        } else if is_plain_lua_ident(&key) {
            key
        } else {
            format!("[{}]", lua_string(&key))
        }
    }

    fn field_access(&self, base: &str, name: &str) -> String {
        let key = self.field_key(name);
        if is_plain_lua_ident(&key) {
            format!("({base}).{key}")
        } else {
            format!("({base})[{}]", lua_string(&key))
        }
    }

    fn collect_names(&mut self) {
        // `main` is emitted verbatim as the entry point.
        self.used_names.insert("Astra".to_owned());
        self.used_names.insert("main".to_owned());
        self.names.insert("main".to_owned(), "main".to_owned());
        for item in &self.module.ast.items {
            self.collect_item_names(item);
        }
    }

    fn collect_item_names(&mut self, item: &Item) {
        match &item.kind {
            ItemKind::Import(import) => match &import.form {
                astra_core::ast::ImportForm::Path { alias, .. } => {
                    if let Some(alias) = alias {
                        self.bind_name(alias);
                    }
                }
                astra_core::ast::ImportForm::Namespace { alias, .. }
                | astra_core::ast::ImportForm::Default { alias, .. } => self.bind_name(alias),
                astra_core::ast::ImportForm::Named { specifiers, .. } => {
                    for specifier in specifiers {
                        self.bind_name(&specifier.local);
                    }
                }
                astra_core::ast::ImportForm::DefaultNamed {
                    default,
                    specifiers,
                    ..
                } => {
                    self.bind_name(default);
                    for specifier in specifiers {
                        self.bind_name(&specifier.local);
                    }
                }
                astra_core::ast::ImportForm::SideEffect { .. } => {}
            },
            ItemKind::Export(declaration) => match &declaration.form {
                astra_core::ast::ExportForm::List { specifiers, .. } => {
                    for specifier in specifiers {
                        self.bind_name(&specifier.local);
                    }
                }
                astra_core::ast::ExportForm::All { alias, .. } => {
                    if let Some(alias) = alias {
                        self.bind_name(alias);
                    }
                }
                astra_core::ast::ExportForm::DefaultValue(expression) => {
                    self.collect_expr_names(expression)
                }
                astra_core::ast::ExportForm::DefaultFunction(function) => {
                    self.collect_function_names(function)
                }
            },
            ItemKind::Function(function) => self.collect_function_names(function),
            ItemKind::Struct(declaration) => {
                self.bind_name(&declaration.name);
                if let StructFields::Named(fields) = &declaration.fields {
                    for field in fields {
                        self.bind_name(&field.name);
                    }
                }
            }
            ItemKind::Enum(declaration) => {
                self.bind_name(&declaration.name);
                for variant in &declaration.variants {
                    self.bind_name(&variant.name);
                    if let Some(fields) = &variant.fields {
                        for field in fields {
                            if let Some(name) = &field.name {
                                self.bind_name(name);
                            }
                        }
                    }
                }
            }
            ItemKind::Constant(declaration) => {
                self.bind_name(&declaration.name);
                self.collect_expr_names(&declaration.value);
            }
            ItemKind::TypeAlias(declaration) => self.bind_name(&declaration.name),
            ItemKind::ForeignModule(declaration) => {
                self.bind_name(&declaration.name);
                for function in &declaration.functions {
                    self.bind_name(&function.name);
                    for parameter in &function.parameters {
                        self.bind_name(&parameter.name);
                    }
                }
            }
            ItemKind::ScriptBlock(script) => self.bind_name(&script.name),
            ItemKind::ScopedItems(scoped) => {
                for item in &scoped.items {
                    self.collect_item_names(item);
                }
            }
        }
    }

    fn collect_function_names(&mut self, function: &astra_core::ast::FunctionDecl) {
        self.bind_name(&function.name);
        for parameter in &function.parameters {
            self.bind_name(&parameter.name);
        }
        self.collect_block_names(&function.body);
    }

    fn collect_block_names(&mut self, block: &Block) {
        for statement in &block.statements {
            match &statement.kind {
                StmtKind::Let { name, value, .. } => {
                    self.bind_name(name);
                    self.collect_expr_names(value);
                }
                StmtKind::Return { value } => {
                    if let Some(value) = value {
                        self.collect_expr_names(value);
                    }
                }
                StmtKind::Defer(inner) => self.collect_stmt_names(inner),
                StmtKind::While { condition, body } => {
                    self.collect_expr_names(condition);
                    self.collect_block_names(body);
                }
                StmtKind::For {
                    binding,
                    iterable,
                    body,
                } => {
                    self.bind_name(binding);
                    self.collect_expr_names(iterable);
                    self.collect_block_names(body);
                }
                StmtKind::Expr(expression) => self.collect_expr_names(expression),
                StmtKind::Scoped(scoped) => {
                    for statement in &scoped.statements {
                        self.collect_stmt_names(statement);
                    }
                }
                StmtKind::Break | StmtKind::Continue => {}
            }
        }
    }

    fn collect_stmt_names(&mut self, statement: &Stmt) {
        let block = Block {
            statements: vec![statement.clone()],
            span: statement.span,
        };
        self.collect_block_names(&block);
    }

    fn collect_pattern_names(&mut self, pattern: &Pattern) {
        match &pattern.kind {
            PatternKind::Identifier(name) => self.bind_name(name),
            PatternKind::Tuple(patterns)
            | PatternKind::Constructor {
                arguments: patterns,
                ..
            } => {
                for pattern in patterns {
                    self.collect_pattern_names(pattern);
                }
            }
            PatternKind::Variant { arguments, .. } => {
                if let Some(arguments) = arguments {
                    for pattern in arguments {
                        self.collect_pattern_names(pattern);
                    }
                }
            }
            PatternKind::Wildcard | PatternKind::Literal(_) => {}
        }
    }

    fn collect_expr_names(&mut self, expression: &Expr) {
        match &expression.kind {
            ExprKind::Literal(_) | ExprKind::Identifier(_) => {}
            ExprKind::Unary { operand, .. } | ExprKind::Propagate(operand) => {
                self.collect_expr_names(operand)
            }
            ExprKind::Binary { left, right, .. } => {
                self.collect_expr_names(left);
                self.collect_expr_names(right);
            }
            ExprKind::Assign { target, value } => {
                self.collect_expr_names(target);
                self.collect_expr_names(value);
            }
            ExprKind::Call { callee, arguments } => {
                self.collect_expr_names(callee);
                for argument in arguments {
                    self.collect_expr_names(argument);
                }
            }
            ExprKind::Index { target, index } => {
                self.collect_expr_names(target);
                self.collect_expr_names(index);
            }
            ExprKind::Member { target, .. } | ExprKind::TypeArguments { target, .. } => {
                self.collect_expr_names(target)
            }
            ExprKind::Range { start, end, .. } => {
                self.collect_expr_names(start);
                self.collect_expr_names(end);
            }
            ExprKind::Array(elements) | ExprKind::Tuple(elements) => {
                for element in elements {
                    self.collect_expr_names(element);
                }
            }
            ExprKind::Map(entries) => {
                for entry in entries {
                    self.collect_expr_names(&entry.key);
                    self.collect_expr_names(&entry.value);
                }
            }
            ExprKind::StructInit { fields, .. } => {
                for field in fields {
                    self.collect_expr_names(&field.value);
                }
            }
            ExprKind::Block(block) => self.collect_block_names(block),
            ExprKind::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.collect_expr_names(condition);
                self.collect_block_names(then_branch);
                match else_branch.as_ref() {
                    Some(ElseBranch::Block(block)) => self.collect_block_names(block),
                    Some(ElseBranch::If(expression)) => self.collect_expr_names(expression),
                    None => {}
                }
            }
            ExprKind::Match { value, arms } => {
                self.collect_expr_names(value);
                for arm in arms {
                    self.collect_pattern_names(&arm.pattern);
                    match &arm.body {
                        MatchArmBody::Expr(expression) => self.collect_expr_names(expression),
                        MatchArmBody::Block(block) => self.collect_block_names(block),
                    }
                }
            }
            ExprKind::Spawn { body } => self.collect_block_names(body),
            ExprKind::Fail { arguments, .. } => match arguments {
                FailArguments::Tuple(values) => {
                    for value in values {
                        self.collect_expr_names(value);
                    }
                }
                FailArguments::Struct(fields) => {
                    for field in fields {
                        self.collect_expr_names(&field.value);
                    }
                }
            },
            ExprKind::Panic { message } | ExprKind::Abort { message } => {
                self.collect_expr_names(message)
            }
        }
    }

    // ── Shared helpers ───────────────────────────────────────────────────────

    fn reject(&mut self, code: &'static str, message: impl Into<String>) -> String {
        let error = BackendError::new(code, message.into());
        if !self.rejects.contains(&error) {
            self.rejects.push(error);
        }
        "nil".to_owned()
    }

    fn fresh(&mut self, prefix: &str) -> String {
        loop {
            self.temporaries += 1;
            let candidate = format!("{prefix}{}", self.temporaries);
            if !self.used_names.contains(&candidate) {
                self.used_names.insert(candidate.clone());
                return candidate;
            }
        }
    }

    fn semantic_type_of(&self, expression: &Expr) -> Option<&SemType> {
        self.annotations
            .get(&(expression.span.start, expression.span.end))
    }

    fn width_of(&self, expression: &Expr) -> Option<(u32, bool)> {
        if let Some(ty) = self.semantic_type_of(expression) {
            if let Some(width) = semantic_width(ty) {
                return Some(width);
            }
            if matches!(ty, SemType::F32 | SemType::F64) {
                // A checked float never takes an integer wrap helper.
                return None;
            }
        }
        match &expression.kind {
            ExprKind::Identifier(name) => self.variables.get(name).and_then(semantic_width),
            ExprKind::Literal(Literal::Integer(text)) => integer_suffix(text)
                .1
                .as_ref()
                .and_then(semantic_width)
                // An unsuffixed literal adopts the width expected by the
                // enclosing `let`/binding, so `let x: i8 = 1 + 2` still wraps.
                .or(self.expected_width),
            ExprKind::Literal(Literal::Float(_)) => None,
            ExprKind::Binary { left, right, .. } => {
                self.width_of(left).or_else(|| self.width_of(right))
            }
            ExprKind::Unary { operand, .. } | ExprKind::Propagate(operand) => {
                self.width_of(operand)
            }
            ExprKind::Call { callee, .. } => {
                if let ExprKind::Member { target, .. } = &callee.kind {
                    self.width_of(target)
                } else {
                    None
                }
            }
            ExprKind::Member { target, .. } | ExprKind::Index { target, .. } => {
                self.width_of(target)
            }
            ExprKind::TypeArguments { target, .. } => self.width_of(target),
            _ => self.expected_width,
        }
    }

    fn is_float_expr(&self, expression: &Expr) -> bool {
        if matches!(expression.kind, ExprKind::Literal(Literal::Float(_))) {
            return true;
        }
        matches!(
            self.semantic_type_of(expression),
            Some(SemType::F32 | SemType::F64)
        )
    }

    fn is_map_expr(&self, expression: &Expr) -> bool {
        if matches!(expression.kind, ExprKind::Map(_)) {
            return true;
        }
        if let ExprKind::Identifier(name) = &expression.kind {
            if self.map_variables.contains(name) {
                return true;
            }
        }
        matches!(self.semantic_type_of(expression), Some(SemType::Map(_, _)))
    }

    fn is_string_expr(&self, expression: &Expr) -> bool {
        if matches!(expression.kind, ExprKind::Literal(Literal::String(_))) {
            return true;
        }
        matches!(self.semantic_type_of(expression), Some(SemType::Str))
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

    // ── Expressions ──────────────────────────────────────────────────────────

    fn expression(&mut self, expression: &Expr) -> String {
        if is_value_expression(expression) && expr_has_transfer(expression) {
            let _ = self.reject(
                "NS8021",
                "return/break/continue cannot cross an implicit Lua function boundary in expression position",
            );
        }
        match &expression.kind {
            ExprKind::Literal(literal) => self.literal(literal),
            ExprKind::Identifier(name) => {
                if name == "None" {
                    "Astra.none()".to_owned()
                } else {
                    self.name(name)
                }
            }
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
                let arithmetic = matches!(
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
                );
                if arithmetic {
                    if let Some((bits, signed)) = self
                        .width_of(left)
                        .or_else(|| self.width_of(right))
                    {
                        if bits <= 32 {
                            let helper = match operator {
                                BinaryOp::Add | BinaryOp::AddWrap => "Astra.wrap_add",
                                BinaryOp::Subtract | BinaryOp::SubtractWrap => "Astra.wrap_sub",
                                BinaryOp::Divide | BinaryOp::DivideWrap => "Astra.wrap_div",
                                BinaryOp::Remainder => "Astra.wrap_rem",
                                _ => "Astra.wrap_mul",
                            };
                            return format!("{helper}({lhs}, {rhs}, {bits}, {signed})");
                        }
                    }
                }
                format!("({lhs} {symbol} {rhs})")
            }
            ExprKind::Assign { target, value } => {
                let temporary = self.fresh("__astra_tmp_");
                let value = self.expression(value);
                let assignment = self.assignment_statement_value(target, &temporary, 1);
                format!(
                    "(function()\n    local {temporary} = {value}\n{assignment}    return {temporary}\nend)()"
                )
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
            ExprKind::Propagate(_) => self.reject(
                "NS8021",
                "'?' error propagation is not supported by the Lua backend; handle tagged Astra.ok/Astra.err values explicitly",
            ),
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
                self.struct_init(Self::path_name(path), fields)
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

    fn struct_init(&mut self, name: &str, fields: &[FieldInit]) -> String {
        let parts = self.field_inits(fields);
        format!("Astra.struct_init({}, {{ {parts} }})", self.name(name))
    }

    fn field_inits(&mut self, fields: &[FieldInit]) -> String {
        fields
            .iter()
            .map(|field| {
                format!(
                    "{} = {}",
                    self.field_assignment_key(&field.name),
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
                return format!("{}.{}", self.name(name), self.name(member));
            }
        }
        if member.parse::<usize>().is_ok() {
            let target = self.expression(target);
            return format!("Astra.index({target}, {member})");
        }
        let target = self.expression(target);
        self.field_access(&target, member)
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
                    return format!("Astra.some({})", self.argument_list(arguments));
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
            // Tuple structs are called like functions: `Pair(1, 2)`.
            if self.tuple_structs.contains(name) {
                let fields: Vec<FieldInit> = arguments
                    .iter()
                    .enumerate()
                    .map(|(index, value)| FieldInit {
                        name: index.to_string(),
                        value: value.clone(),
                        span: value.span,
                    })
                    .collect();
                return self.struct_init(name, &fields);
            }
            return format!("{}({})", self.name(name), self.argument_list(arguments));
        }
        if let ExprKind::Member { target, member } = &callee.kind {
            if let ExprKind::Identifier(module) = &target.kind {
                if self.foreign_modules.contains(module) {
                    return format!(
                        "{}.{}({})",
                        self.name(module),
                        self.name(member),
                        self.argument_list(arguments)
                    );
                }
            }
            if let ExprKind::Identifier(name) = &target.kind {
                if self.type_names.contains(name) {
                    return format!(
                        "{}.{}({})",
                        self.name(name),
                        self.name(member),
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

    /// Emits a checked/wrapping arithmetic helper with the width recovered from
    /// a checked annotation, a `let` type, or a literal suffix. Unavailable or
    /// 64-bit widths are rejected rather than silently using Lua's 64-bit
    /// arithmetic.
    fn arithmetic_helper(
        &mut self,
        helper: &str,
        width: Option<(u32, bool)>,
        base: &str,
        operand: &str,
    ) -> String {
        match width {
            Some((bits, signed)) if bits <= 32 => {
                format!("Astra.{helper}({base}, {operand}, {bits}, {signed})")
            }
            Some((bits, _)) => self.reject(
                "NS8021",
                format!("{helper} is not supported at {bits} bits by the Lua backend"),
            ),
            None => self.reject(
                "NS8021",
                format!("{helper} requires a known integer width for the Lua backend"),
            ),
        }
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
        let width = self.width_of(target);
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
            "chars" => format!("Astra.chars({target})"),
            "slice" => {
                if arguments.len() != 2 {
                    return self.reject("NS8021", "slice expects two bounds");
                }
                format!(
                    "Astra.slice({target}, {}, {})",
                    first.unwrap(),
                    second.unwrap()
                )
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
            "to_int" | "parse_int" => match width {
                Some((bits, signed)) if bits <= 32 => {
                    format!("Astra.parse_int({target}, {bits}, {signed})")
                }
                Some((_, _)) => self.reject(
                    "NS8021",
                    "parse_int is not supported at this integer width by the Lua backend",
                ),
                None => self.reject(
                    "NS8021",
                    "parse_int requires a known integer width for the Lua backend",
                ),
            },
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
            "entries" => format!("Astra.map_entries({target})"),
            "unwrap" => format!("Astra.unwrap({target})"),
            "unwrap_or" => format!(
                "Astra.unwrap_or({target}, {})",
                first.unwrap_or_else(|| "nil".to_owned())
            ),
            "is_some" => format!("Astra.is_some({target})"),
            "is_none" => format!("Astra.is_none({target})"),
            "is_ok" => format!("Astra.is_ok({target})"),
            "is_err" => format!("Astra.is_err({target})"),
            "checked_add" | "wrapping_add" => {
                let helper = if member == "checked_add" {
                    "checked_add"
                } else {
                    "wrap_add"
                };
                let operand = first.unwrap_or_else(|| "0".to_owned());
                self.arithmetic_helper(helper, width, &target, &operand)
            }
            "checked_sub" | "wrapping_sub" => {
                let helper = if member == "checked_sub" {
                    "checked_sub"
                } else {
                    "wrap_sub"
                };
                let operand = first.unwrap_or_else(|| "0".to_owned());
                self.arithmetic_helper(helper, width, &target, &operand)
            }
            "checked_mul" | "wrapping_mul" => {
                let helper = if member == "checked_mul" {
                    "checked_mul"
                } else {
                    "wrap_mul"
                };
                let operand = first.unwrap_or_else(|| "0".to_owned());
                self.arithmetic_helper(helper, width, &target, &operand)
            }
            other => {
                if let Ok(index) = other.parse::<usize>() {
                    self.reject(
                        "NS8021",
                        "calling a tuple field is not supported by the Lua backend first slice",
                    );
                    format!("Astra.index({target}, {index})")
                } else {
                    let args = self.argument_list(arguments);
                    format!("({target}).{}({})", self.name(other), args)
                }
            }
        }
    }

    // ── Patterns ─────────────────────────────────────────────────────────────

    /// Recursively translates a match pattern into a condition plus locals that
    /// bind its names from the matched value expression.
    fn pattern(&mut self, pattern: &Pattern, value: &str) -> (Vec<String>, String) {
        match &pattern.kind {
            PatternKind::Wildcard => (Vec::new(), "true".to_owned()),
            PatternKind::Identifier(name) if name == "None" => {
                (Vec::new(), format!("Astra.is_none({value})"))
            }
            PatternKind::Identifier(name) => (
                vec![format!("local {} = {}", self.name(name), value)],
                "true".to_owned(),
            ),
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
                        let (bindings, payload) = self.pattern_first(arguments, &accessor);
                        let helper = match name {
                            "Some" => "Astra.is_some",
                            "Ok" => "Astra.is_ok",
                            _ => "Astra.is_err",
                        };
                        let condition = combine_condition(helper, value, &payload);
                        (bindings, condition)
                    }
                    _ => {
                        let (bindings, inner) = self.pattern_first(arguments, value);
                        let mut conditions = vec![format!("Astra.tag({value}) == \"{name}\"")];
                        if !inner.is_empty() && inner != "true" {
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
                        let (bindings, payload) = self.pattern_first(arguments, &accessor);
                        let helper = match name {
                            "Some" => "Astra.is_some",
                            "Ok" => "Astra.is_ok",
                            _ => "Astra.is_err",
                        };
                        let condition = combine_condition(helper, value, &payload);
                        (bindings, condition)
                    }
                    _ => {
                        let mut bindings = Vec::new();
                        let mut conditions =
                            vec![format!("({value}).__astra_variant == \"{name}\"")];
                        if let Some(arguments) = arguments {
                            for (index, inner) in arguments.iter().enumerate() {
                                let accessed = format!("Astra.index({value}, {index})");
                                let (inner_bindings, condition) = self.pattern(inner, &accessed);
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

    /// Binds the first nested pattern of a single-field constructor/variant and
    /// returns both its bindings and its condition.
    fn pattern_first(&mut self, arguments: &[Pattern], value: &str) -> (Vec<String>, String) {
        match arguments.first() {
            Some(pattern) => self.pattern(pattern, value),
            None => (Vec::new(), String::new()),
        }
    }

    // ── Expression-position control flow (IIFE) ──────────────────────────────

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

    // ── Statement-position control flow ──────────────────────────────────────

    /// Emits a value-producing `if` as real Lua statements assigning to a
    /// target, so nested `return`/`break`/`continue` reach the real enclosing
    /// function or loop.
    fn value_if(
        &mut self,
        condition: &Expr,
        then_branch: &Block,
        else_branch: Option<&ElseBranch>,
        target: &str,
        indent: usize,
    ) -> String {
        let condition = self.expression(condition);
        let mut out = format!("{}if ({condition}) then\n", pad(indent));
        out.push_str(&self.branch_into(then_branch, target, indent + 1));
        match else_branch {
            None => {}
            Some(ElseBranch::Block(block)) => {
                out.push_str(&pad(indent));
                out.push_str("else\n");
                out.push_str(&self.branch_into(block, target, indent + 1));
            }
            Some(ElseBranch::If(expression)) => {
                if let ExprKind::If {
                    condition,
                    then_branch,
                    else_branch,
                } = &expression.kind
                {
                    out.push_str(&self.value_if_chain(
                        condition,
                        then_branch,
                        else_branch.as_ref(),
                        target,
                        indent,
                    ));
                } else {
                    let rendered = self.expression(expression);
                    out.push_str(&pad(indent));
                    out.push_str("else\n");
                    out.push_str(&pad(indent + 1));
                    out.push_str(&format!("{target} = {rendered}\n"));
                }
            }
        }
        out.push_str(&pad(indent));
        out.push_str("end\n");
        out
    }

    fn value_if_chain(
        &mut self,
        condition: &Expr,
        then_branch: &Block,
        else_branch: Option<&ElseBranch>,
        target: &str,
        indent: usize,
    ) -> String {
        let condition = self.expression(condition);
        let mut out = format!("{}elseif ({condition}) then\n", pad(indent));
        out.push_str(&self.branch_into(then_branch, target, indent + 1));
        match else_branch {
            None => {}
            Some(ElseBranch::Block(block)) => {
                out.push_str(&pad(indent));
                out.push_str("else\n");
                out.push_str(&self.branch_into(block, target, indent + 1));
            }
            Some(ElseBranch::If(expression)) => {
                if let ExprKind::If {
                    condition,
                    then_branch,
                    else_branch,
                } = &expression.kind
                {
                    out.push_str(&self.value_if_chain(
                        condition,
                        then_branch,
                        else_branch.as_ref(),
                        target,
                        indent,
                    ));
                } else {
                    let rendered = self.expression(expression);
                    out.push_str(&pad(indent));
                    out.push_str("else\n");
                    out.push_str(&pad(indent + 1));
                    out.push_str(&format!("{target} = {rendered}\n"));
                }
            }
        }
        out
    }

    /// Emits a block's statements, assigning its tail expression to `target`.
    fn branch_into(&mut self, block: &Block, target: &str, indent: usize) -> String {
        if block.statements.is_empty() {
            return format!("{}{target} = nil\n", pad(indent));
        }
        let mut out = String::new();
        let last = block.statements.len() - 1;
        for (index, statement) in block.statements.iter().enumerate() {
            if index == last {
                match &statement.kind {
                    StmtKind::Expr(expression) if is_value_expression(expression) => {
                        out.push_str(&self.value_statements(expression, target, indent));
                    }
                    StmtKind::Expr(expression) => {
                        let rendered = self.expression(expression);
                        out.push_str(&pad(indent));
                        out.push_str(&format!("{target} = {rendered}\n"));
                    }
                    StmtKind::Return { .. } | StmtKind::Break | StmtKind::Continue => {
                        out.push_str(&self.statement(statement, indent));
                    }
                    _ => {
                        out.push_str(&self.statement(statement, indent));
                        out.push_str(&pad(indent));
                        out.push_str(&format!("{target} = nil\n"));
                    }
                }
            } else {
                out.push_str(&self.statement(statement, indent));
            }
        }
        out
    }

    fn value_match(
        &mut self,
        value: &Expr,
        arms: &[MatchArm],
        target: &str,
        indent: usize,
    ) -> String {
        let temporary = self.fresh("__astra_match_");
        let matched = self.expression(value);
        let mut out = format!("{}local {temporary} = {matched}\n", pad(indent));
        for (index, arm) in arms.iter().enumerate() {
            let (bindings, condition) = self.pattern(&arm.pattern, &temporary);
            out.push_str(&pad(indent));
            if index == 0 {
                out.push_str("if ");
            } else {
                out.push_str("elseif ");
            }
            out.push_str(&condition);
            out.push_str(" then\n");
            for binding in bindings {
                out.push_str(&pad(indent + 1));
                out.push_str(&binding);
                out.push('\n');
            }
            match &arm.body {
                MatchArmBody::Expr(expression) if is_value_expression(expression) => {
                    out.push_str(&self.value_statements(expression, target, indent + 1));
                }
                MatchArmBody::Expr(expression) => {
                    let rendered = self.expression(expression);
                    out.push_str(&pad(indent + 1));
                    out.push_str(&format!("{target} = {rendered}\n"));
                }
                MatchArmBody::Block(block) => {
                    out.push_str(&self.branch_into(block, target, indent + 1));
                }
            }
        }
        out.push_str(&pad(indent));
        out.push_str(&format!(
            "else\n{}error(\"non-exhaustive match\", 0)\n",
            pad(indent + 1)
        ));
        out.push_str(&pad(indent));
        out.push_str("end\n");
        out
    }

    fn value_statements(&mut self, expression: &Expr, target: &str, indent: usize) -> String {
        match &expression.kind {
            ExprKind::If {
                condition,
                then_branch,
                else_branch,
            } => self.value_if(condition, then_branch, else_branch.as_ref(), target, indent),
            ExprKind::Match { value, arms } => self.value_match(value, arms, target, indent),
            ExprKind::Block(block) => {
                let mut out = format!("{}do\n", pad(indent));
                out.push_str(&self.branch_into(block, target, indent + 1));
                out.push_str(&pad(indent));
                out.push_str("end\n");
                out
            }
            _ => {
                let rendered = self.expression(expression);
                format!("{}{target} = {rendered}\n", pad(indent))
            }
        }
    }

    /// Emits a control-flow expression as a statement, without an IIFE.
    fn statement_expression(&mut self, expression: &Expr, indent: usize) -> String {
        match &expression.kind {
            ExprKind::If {
                condition,
                then_branch,
                else_branch,
            } => {
                let condition = self.expression(condition);
                let mut out = format!("{}if ({condition}) then\n", pad(indent));
                out.push_str(&self.block(then_branch, indent + 1));
                match else_branch.as_ref() {
                    Some(ElseBranch::Block(block)) => {
                        out.push_str(&pad(indent));
                        out.push_str("else\n");
                        out.push_str(&self.block(block, indent + 1));
                    }
                    Some(ElseBranch::If(expression)) => {
                        out.push_str(&self.statement_elseif(expression, indent));
                    }
                    None => {}
                }
                out.push_str(&pad(indent));
                out.push_str("end\n");
                out
            }
            ExprKind::Match { value, arms } => self.statement_match(value, arms, indent),
            ExprKind::Block(block) => {
                let mut out = format!("{}do\n", pad(indent));
                out.push_str(&self.block(block, indent + 1));
                out.push_str(&pad(indent));
                out.push_str("end\n");
                out
            }
            _ => format!("{}{}\n", pad(indent), self.expression(expression)),
        }
    }

    fn statement_elseif(&mut self, expression: &Expr, indent: usize) -> String {
        if let ExprKind::If {
            condition,
            then_branch,
            else_branch,
        } = &expression.kind
        {
            let condition = self.expression(condition);
            let mut out = format!("{}elseif ({condition}) then\n", pad(indent));
            out.push_str(&self.block(then_branch, indent + 1));
            match else_branch.as_ref() {
                Some(ElseBranch::Block(block)) => {
                    out.push_str(&pad(indent));
                    out.push_str("else\n");
                    out.push_str(&self.block(block, indent + 1));
                }
                Some(ElseBranch::If(expression)) => {
                    out.push_str(&self.statement_elseif(expression, indent));
                }
                None => {}
            }
            return out;
        }
        let rendered = self.expression(expression);
        format!("{}else\n{}{}\n", pad(indent), pad(indent + 1), rendered)
    }

    fn statement_match(&mut self, value: &Expr, arms: &[MatchArm], indent: usize) -> String {
        let temporary = self.fresh("__astra_match_");
        let matched = self.expression(value);
        let mut out = format!("{}local {temporary} = {matched}\n", pad(indent));
        for (index, arm) in arms.iter().enumerate() {
            let (bindings, condition) = self.pattern(&arm.pattern, &temporary);
            out.push_str(&pad(indent));
            if index == 0 {
                out.push_str("if ");
            } else {
                out.push_str("elseif ");
            }
            out.push_str(&condition);
            out.push_str(" then\n");
            for binding in bindings {
                out.push_str(&pad(indent + 1));
                out.push_str(&binding);
                out.push('\n');
            }
            match &arm.body {
                MatchArmBody::Expr(expression) => {
                    // A bare expression is not a Lua statement; bind it to a
                    // fresh local so its value is evaluated without emitting
                    // invalid syntax.
                    let temporary = self.fresh("__astra_discard_");
                    out.push_str(&format!(
                        "{}local {} = {}\n",
                        pad(indent + 1),
                        temporary,
                        self.expression(expression)
                    ));
                }
                MatchArmBody::Block(block) => out.push_str(&self.block(block, indent + 1)),
            }
        }
        out.push_str(&pad(indent));
        out.push_str(&format!(
            "else\n{}error(\"non-exhaustive match\", 0)\n",
            pad(indent + 1)
        ));
        out.push_str(&pad(indent));
        out.push_str("end\n");
        out
    }

    // ── Statements ───────────────────────────────────────────────────────────

    fn assignment_statement_value(&mut self, target: &Expr, value: &str, indent: usize) -> String {
        let prefix = pad(indent);
        match &target.kind {
            ExprKind::Index {
                target: base,
                index,
            } => {
                let base = self.expression(base);
                let index = self.expression(index);
                format!("{prefix}Astra.set_index({base}, {index}, {value})\n")
            }
            ExprKind::Member {
                target: base,
                member,
            } => {
                if member.parse::<usize>().is_ok() {
                    let base = self.expression(base);
                    format!("{prefix}Astra.set_index({base}, {member}, {value})\n")
                } else {
                    let base = self.expression(base);
                    format!("{prefix}{} = {value}\n", self.field_access(&base, member))
                }
            }
            _ => {
                let target = self.expression(target);
                format!("{prefix}{target} = {value}\n")
            }
        }
    }

    fn statement(&mut self, statement: &Stmt, indent: usize) -> String {
        let prefix = pad(indent);
        match &statement.kind {
            StmtKind::Let {
                name, ty, value, ..
            } => {
                let rendered_name = self.name(name);
                let previous_width = self.expected_width;
                if matches!(value.kind, ExprKind::Map(_)) {
                    self.map_variables.insert(name.clone());
                }
                if let Some(ty) = ty {
                    let _ = self.type_annotation(ty);
                    if matches!(ty.kind, TypeKind::Map(_, _)) {
                        self.map_variables.insert(name.clone());
                    }
                    if let Some(width) = ast_width(ty) {
                        self.variables.insert(name.clone(), variable_type(width));
                        self.expected_width = Some(width);
                    }
                }
                let result = if is_value_expression(value) {
                    let mut out = format!("{prefix}local {rendered_name}\n");
                    out.push_str(&self.value_statements(value, &rendered_name, indent));
                    out
                } else {
                    let rendered = self.expression(value);
                    format!("{prefix}local {rendered_name} = {rendered}\n")
                };
                self.expected_width = previous_width;
                result
            }
            StmtKind::Return { value } => match value {
                Some(value) if is_value_expression(value) => {
                    let temporary = self.fresh("__astra_result_");
                    let mut out = format!("{prefix}local {temporary}\n");
                    out.push_str(&self.value_statements(value, &temporary, indent));
                    if self.wrap_returns {
                        out.push_str(&format!("{prefix}return Astra.ok({temporary})\n"));
                    } else {
                        out.push_str(&format!("{prefix}return {temporary}\n"));
                    }
                    out
                }
                Some(value) => {
                    let rendered = self.expression(value);
                    if self.wrap_returns {
                        format!("{prefix}return Astra.ok({rendered})\n")
                    } else {
                        format!("{prefix}return {rendered}\n")
                    }
                }
                None => {
                    if self.wrap_returns {
                        format!("{prefix}return Astra.ok(nil)\n")
                    } else {
                        format!("{prefix}return\n")
                    }
                }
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
                let binding = self.name(binding);
                let label = self.fresh("__astra_continue_");
                self.continue_labels.push(label.clone());
                let rendered_body = self.block(body, indent + 1);
                self.continue_labels.pop();
                let header = match &iterable.kind {
                    ExprKind::Range {
                        start,
                        end,
                        inclusive,
                    } => {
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
                        let iterable_expr = self.expression(iterable);
                        let iterator = if self.is_map_expr(iterable) {
                            format!("Astra.map_keys({iterable_expr})")
                        } else if self.is_string_expr(iterable) {
                            format!("Astra.chars({iterable_expr})")
                        } else {
                            iterable_expr
                        };
                        format!("{prefix}for _, {binding} in ipairs({iterator}) do\n")
                    }
                };
                format!("{header}{rendered_body}{prefix}    ::{label}::\n{prefix}end\n")
            }
            StmtKind::Expr(expression) => {
                if let ExprKind::Assign { target, value } = &expression.kind {
                    let rendered = self.expression(value);
                    self.assignment_statement_value(target, &rendered, indent)
                } else if is_value_expression(expression) {
                    self.statement_expression(expression, indent)
                } else if matches!(expression.kind, ExprKind::Call { .. }) {
                    let rendered = self.expression(expression);
                    format!("{prefix}{rendered}\n")
                } else {
                    // Lua only accepts calls and assignments as bare
                    // statements; keep evaluation but discard the value.
                    let temporary = self.fresh("__astra_discard_");
                    let rendered = self.expression(expression);
                    format!("{prefix}local {temporary} = {rendered}\n")
                }
            }
            StmtKind::Scoped(scoped) => {
                if scoped.annotation.value == "manual" {
                    self.reject(
                        "NS8001",
                        "@memory(manual) is not supported by the Lua backend",
                    );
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

    // ── Items ────────────────────────────────────────────────────────────────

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
                let name = self.name(&function.name);
                self.variables.clear();
                let parameters: Vec<String> = function
                    .parameters
                    .iter()
                    .map(|parameter| {
                        let _ = self.type_annotation(&parameter.ty);
                        if matches!(parameter.ty.kind, TypeKind::Map(_, _)) {
                            self.map_variables.insert(parameter.name.clone());
                        }
                        if let Some(width) = ast_width(&parameter.ty) {
                            self.variables
                                .insert(parameter.name.clone(), variable_type(width));
                        }
                        self.name(&parameter.name)
                    })
                    .collect();
                if let Some(return_type) = &function.return_type {
                    self.type_annotation(return_type);
                }
                let errors = self.error_set(&function.error_set);
                self.wrap_returns = !function.error_set.is_empty();
                let ends_with_return = matches!(
                    function
                        .body
                        .statements
                        .last()
                        .map(|statement| &statement.kind),
                    Some(StmtKind::Return { .. })
                );
                let mut body = self.block(&function.body, 1);
                if self.wrap_returns && !ends_with_return {
                    // Fallible functions always return a tagged value, even
                    // when control reaches the end of the body implicitly.
                    // Never append after an explicit final return: Lua
                    // requires `return` to be the last statement in a block.
                    body.push_str("    return Astra.ok(nil)\n");
                }
                self.wrap_returns = false;
                format!(
                    "{attributes}local function {name}({}){errors}\n{body}end\n",
                    parameters.join(", ")
                )
            }
            ItemKind::Struct(declaration) => {
                let name = self.name(&declaration.name);
                let fields: Vec<String> = match &declaration.fields {
                    StructFields::Named(fields) => fields
                        .iter()
                        .map(|field| {
                            self.type_annotation(&field.ty);
                            lua_string(&self.field_key(&field.name))
                        })
                        .collect(),
                    StructFields::Tuple(fields) => fields
                        .iter()
                        .enumerate()
                        .map(|(index, field)| {
                            self.type_annotation(field);
                            index.to_string()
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
                let name = self.name(&declaration.name);
                let variants: Vec<String> = declaration
                    .variants
                    .iter()
                    .map(|variant| {
                        let label = lua_string(&variant.name);
                        let variant_name = self.name(&variant.name);
                        match &variant.fields {
                            None => format!(
                                "    {variant_name} = Astra.variant({}, {}),\n",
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
                                            Some(name) => self.name(name),
                                            None => format!("__{index}"),
                                        }
                                    })
                                    .collect();
                                let initializers: Vec<String> = fields
                                    .iter()
                                    .enumerate()
                                    .map(|(index, field)| {
                                        let parameter = match &field.name {
                                            Some(name) => self.name(name),
                                            None => format!("__{index}"),
                                        };
                                        let positional = format!("[{}] = {parameter}", index + 1);
                                        match &field.name {
                                            Some(name) => {
                                                let name = self.name(name);
                                                format!("{name} = {parameter}, {positional}")
                                            }
                                            None => positional,
                                        }
                                    })
                                    .collect();
                                format!(
                                    "    {variant_name} = function({}) return Astra.variant({}, {}, {{ {} }}) end,\n",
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
                format!(
                    "{attributes}local {} = {value}\n",
                    self.name(&declaration.name)
                )
            }
            ItemKind::TypeAlias(declaration) => {
                let description = self.type_annotation(&declaration.ty);
                format!(
                    "{attributes}-- type alias {} = {description}\n",
                    self.name(&declaration.name)
                )
            }
            ItemKind::ForeignModule(declaration) => {
                if declaration
                    .functions
                    .iter()
                    .any(|f| !f.error_set.is_empty())
                {
                    self.reject(
                        "NS8021",
                        "foreign functions with error effects are not supported by the Lua backend",
                    );
                }
                let module = self.name(&declaration.name);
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
                    self.reject(
                        "NS8001",
                        "@memory(manual) is not supported by the Lua backend",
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
        let name = module_stem(&comment_text(&self.module.name));
        let source = format!(
            "-- Generated by astra-codegen-lua. Do not edit.\n-- module: {}\n-- integer policy: wrapping\n{}\n{}",
            comment_text(&self.module.name), PRELUDE, body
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

fn combine_condition(helper: &str, value: &str, payload: &str) -> String {
    if payload.is_empty() || payload == "true" {
        format!("{helper}({value})")
    } else {
        format!("({helper}({value}) and {payload})")
    }
}

fn variable_type((bits, signed): (u32, bool)) -> SemType {
    match (bits, signed) {
        (8, true) => SemType::I8,
        (16, true) => SemType::I16,
        (32, true) => SemType::I32,
        (64, true) => SemType::I64,
        (8, false) => SemType::U8,
        (16, false) => SemType::U16,
        (32, false) => SemType::U32,
        (64, false) => SemType::U64,
        _ => SemType::Unknown,
    }
}

pub fn emit(module: &LuaModule) -> Result<GeneratedLua, BackendError> {
    Emitter::new(module).emit()
}
