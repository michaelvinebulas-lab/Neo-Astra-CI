//! Rust source emitter for the checked typed-IR boundary.

use std::collections::{BTreeSet, HashMap, HashSet};

use astra_core::ast::{
    BinaryOp, Block, ElseBranch, Expr, ExprKind, FailArguments, FieldInit, Item, ItemKind, Literal,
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

/// Names the Rust backend reserves for its own runtime and generated wrapper.
fn reserved_name(name: &str) -> bool {
    matches!(name, "astra_rt" | "astra_main" | "String")
}

fn path_name(path: &TypePath) -> &str {
    path.segments.last().map(String::as_str).unwrap_or("")
}

fn named_path(path: &TypePath, expected: &str) -> bool {
    path_name(path) == expected && path.arguments.is_empty()
}

// -- Identifier collection ---------------------------------------------------
//
// Generated bindings must be hygienic: a user is free to name a local
// `__astra_tmp_1`, so the emitter collects every user-written identifier and
// skips any generated name that would collide with one.

fn collect_pattern(pattern: &Pattern, out: &mut HashSet<String>) {
    match &pattern.kind {
        PatternKind::Identifier(name) => {
            out.insert(name.clone());
        }
        PatternKind::Tuple(patterns) => {
            for pattern in patterns {
                collect_pattern(pattern, out);
            }
        }
        PatternKind::Constructor { path, arguments }
        | PatternKind::Variant {
            path,
            arguments: Some(arguments),
            ..
        } => {
            out.insert(path_name(path).to_owned());
            for pattern in arguments {
                collect_pattern(pattern, out);
            }
        }
        PatternKind::Variant { .. } | PatternKind::Literal(_) | PatternKind::Wildcard => {}
    }
}

fn collect_type(ty: &Type, out: &mut HashSet<String>) {
    match &ty.kind {
        TypeKind::Path(path) => {
            out.insert(path_name(path).to_owned());
            for argument in &path.arguments {
                collect_type(argument, out);
            }
        }
        TypeKind::Array(inner) | TypeKind::FixedArray(inner, _) => collect_type(inner, out),
        TypeKind::Map(key, value) => {
            collect_type(key, out);
            collect_type(value, out);
        }
        TypeKind::Tuple(elements) => {
            for element in elements {
                collect_type(element, out);
            }
        }
        TypeKind::Function {
            parameters,
            return_type,
            ..
        } => {
            for parameter in parameters {
                collect_type(parameter, out);
            }
            if let Some(return_type) = return_type {
                collect_type(return_type, out);
            }
        }
        TypeKind::Unit => {}
    }
}

fn collect_expr(expr: &Expr, out: &mut HashSet<String>) {
    match &expr.kind {
        ExprKind::Literal(_) => {}
        ExprKind::Identifier(name) => {
            out.insert(name.clone());
        }
        ExprKind::Unary { operand, .. } | ExprKind::Propagate(operand) => {
            collect_expr(operand, out)
        }
        ExprKind::Binary { left, right, .. } => {
            collect_expr(left, out);
            collect_expr(right, out);
        }
        ExprKind::Assign { target, value } => {
            collect_expr(target, out);
            collect_expr(value, out);
        }
        ExprKind::Call { callee, arguments } => {
            collect_expr(callee, out);
            for argument in arguments {
                collect_expr(argument, out);
            }
        }
        ExprKind::Index { target, index } => {
            collect_expr(target, out);
            collect_expr(index, out);
        }
        ExprKind::Range { start, end, .. } => {
            collect_expr(start, out);
            collect_expr(end, out);
        }
        ExprKind::Member { target, member } => {
            out.insert(member.clone());
            collect_expr(target, out);
        }
        ExprKind::TypeArguments { target, arguments } => {
            collect_expr(target, out);
            for argument in arguments {
                collect_type(argument, out);
            }
        }
        ExprKind::Array(elements) | ExprKind::Tuple(elements) => {
            for element in elements {
                collect_expr(element, out);
            }
        }
        ExprKind::Map(entries) => {
            for entry in entries {
                collect_expr(&entry.key, out);
                collect_expr(&entry.value, out);
            }
        }
        ExprKind::StructInit { path, fields } => {
            out.insert(path_name(path).to_owned());
            for field in fields {
                out.insert(field.name.clone());
                collect_expr(&field.value, out);
            }
        }
        ExprKind::Block(block) => collect_block(block, out),
        ExprKind::If {
            condition,
            then_branch,
            else_branch,
        } => {
            collect_expr(condition, out);
            collect_block(then_branch, out);
            if let Some(ElseBranch::Block(block)) = else_branch {
                collect_block(block, out);
            }
            if let Some(ElseBranch::If(expression)) = else_branch {
                collect_expr(expression, out);
            }
        }
        ExprKind::Match { value, arms } => {
            collect_expr(value, out);
            for arm in arms {
                collect_pattern(&arm.pattern, out);
                match &arm.body {
                    MatchArmBody::Expr(expression) => collect_expr(expression, out),
                    MatchArmBody::Block(block) => collect_block(block, out),
                }
            }
        }
        ExprKind::Spawn { body } => collect_block(body, out),
        ExprKind::Fail { error, arguments } => {
            out.insert(path_name(error).to_owned());
            match arguments {
                FailArguments::Tuple(values) => {
                    for value in values {
                        collect_expr(value, out);
                    }
                }
                FailArguments::Struct(fields) => {
                    for field in fields {
                        out.insert(field.name.clone());
                        collect_expr(&field.value, out);
                    }
                }
            }
        }
        ExprKind::Panic { message } | ExprKind::Abort { message } => collect_expr(message, out),
    }
}

fn collect_stmt(stmt: &Stmt, out: &mut HashSet<String>) {
    match &stmt.kind {
        StmtKind::Let {
            name, ty, value, ..
        } => {
            out.insert(name.clone());
            if let Some(ty) = ty {
                collect_type(ty, out);
            }
            collect_expr(value, out);
        }
        StmtKind::Return { value } => {
            if let Some(value) = value {
                collect_expr(value, out);
            }
        }
        StmtKind::While { condition, body } => {
            collect_expr(condition, out);
            collect_block(body, out);
        }
        StmtKind::For {
            binding,
            iterable,
            body,
        } => {
            out.insert(binding.clone());
            collect_expr(iterable, out);
            collect_block(body, out);
        }
        StmtKind::Expr(expression) => collect_expr(expression, out),
        StmtKind::Scoped(scoped) => {
            for stmt in &scoped.statements {
                collect_stmt(stmt, out);
            }
        }
        StmtKind::Defer(stmt) => collect_stmt(stmt, out),
        StmtKind::Break | StmtKind::Continue => {}
    }
}

fn collect_block(block: &Block, out: &mut HashSet<String>) {
    for stmt in &block.statements {
        collect_stmt(stmt, out);
    }
}

fn collect_item(item: &Item, out: &mut HashSet<String>) {
    collect_item_kind(&item.kind, out);
}

fn collect_item_kind(kind: &ItemKind, out: &mut HashSet<String>) {
    match kind {
        ItemKind::Import(_) | ItemKind::Export(_) => {}
        ItemKind::Function(function) => {
            out.insert(function.name.clone());
            for parameter in &function.type_parameters {
                out.insert(parameter.clone());
            }
            for parameter in &function.parameters {
                out.insert(parameter.name.clone());
                collect_type(&parameter.ty, out);
            }
            if let Some(return_type) = &function.return_type {
                collect_type(return_type, out);
            }
            collect_block(&function.body, out);
        }
        ItemKind::Struct(declaration) => {
            out.insert(declaration.name.clone());
            for parameter in &declaration.type_parameters {
                out.insert(parameter.clone());
            }
            match &declaration.fields {
                StructFields::Named(fields) => {
                    for field in fields {
                        out.insert(field.name.clone());
                        collect_type(&field.ty, out);
                    }
                }
                StructFields::Tuple(fields) => {
                    for field in fields {
                        collect_type(field, out);
                    }
                }
            }
        }
        ItemKind::Enum(declaration) => {
            out.insert(declaration.name.clone());
            for parameter in &declaration.type_parameters {
                out.insert(parameter.clone());
            }
            for variant in &declaration.variants {
                out.insert(variant.name.clone());
                if let Some(fields) = &variant.fields {
                    for field in fields {
                        if let Some(name) = &field.name {
                            out.insert(name.clone());
                        }
                        collect_type(&field.ty, out);
                    }
                }
            }
        }
        ItemKind::Constant(declaration) => {
            out.insert(declaration.name.clone());
            collect_type(&declaration.ty, out);
            collect_expr(&declaration.value, out);
        }
        ItemKind::TypeAlias(declaration) => {
            out.insert(declaration.name.clone());
            for parameter in &declaration.type_parameters {
                out.insert(parameter.clone());
            }
            collect_type(&declaration.ty, out);
        }
        ItemKind::ForeignModule(declaration) => {
            out.insert(declaration.name.clone());
            for function in &declaration.functions {
                out.insert(function.name.clone());
                for parameter in &function.parameters {
                    out.insert(parameter.name.clone());
                    collect_type(&parameter.ty, out);
                }
                if let Some(return_type) = &function.return_type {
                    collect_type(return_type, out);
                }
            }
        }
        ItemKind::ScriptBlock(script) => {
            out.insert(script.name.clone());
            for export in &script.exports {
                out.insert(export.name.clone());
            }
        }
        ItemKind::ScopedItems(scoped) => {
            for item in &scoped.items {
                collect_item(item, out);
            }
        }
    }
}

/// Top-level declaration names, including names declared inside scoped items.
fn collect_declared_names(item: &Item, out: &mut HashSet<String>) {
    match &item.kind {
        ItemKind::ScopedItems(scoped) => {
            for inner in &scoped.items {
                collect_declared_names(inner, out);
            }
        }
        ItemKind::Function(function) => {
            out.insert(function.name.clone());
        }
        ItemKind::Struct(declaration) => {
            out.insert(declaration.name.clone());
        }
        ItemKind::Enum(declaration) => {
            out.insert(declaration.name.clone());
        }
        ItemKind::Constant(declaration) => {
            out.insert(declaration.name.clone());
        }
        ItemKind::TypeAlias(declaration) => {
            out.insert(declaration.name.clone());
        }
        ItemKind::ForeignModule(declaration) => {
            out.insert(declaration.name.clone());
        }
        ItemKind::ScriptBlock(script) => {
            out.insert(script.name.clone());
        }
        ItemKind::Import(_) | ItemKind::Export(_) => {}
    }
}

/// Module-level value names. When one of these matches a built-in
/// (`println`, `assert`, ...), the user definition wins and the call is
/// emitted as an ordinary call instead of a host-runtime helper.
fn collect_module_values(item: &Item, out: &mut HashSet<String>) {
    match &item.kind {
        ItemKind::Function(function) => {
            out.insert(function.name.clone());
        }
        ItemKind::Constant(declaration) => {
            out.insert(declaration.name.clone());
        }
        ItemKind::ForeignModule(declaration) => {
            for function in &declaration.functions {
                out.insert(function.name.clone());
            }
        }
        ItemKind::ScopedItems(scoped) => {
            for inner in &scoped.items {
                collect_module_values(inner, out);
            }
        }
        ItemKind::Struct(_)
        | ItemKind::Enum(_)
        | ItemKind::TypeAlias(_)
        | ItemKind::ScriptBlock(_)
        | ItemKind::Import(_)
        | ItemKind::Export(_) => {}
    }
}

fn pattern_names(pattern: &Pattern, out: &mut HashSet<String>) {
    match &pattern.kind {
        PatternKind::Identifier(name) => {
            out.insert(name.clone());
        }
        PatternKind::Tuple(patterns) => {
            for pattern in patterns {
                pattern_names(pattern, out);
            }
        }
        PatternKind::Constructor { arguments, .. }
        | PatternKind::Variant {
            arguments: Some(arguments),
            ..
        } => {
            for pattern in arguments {
                pattern_names(pattern, out);
            }
        }
        PatternKind::Variant { .. } | PatternKind::Literal(_) | PatternKind::Wildcard => {}
    }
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
    /// Module-level value names declared by the user. A built-in call is only
    /// lowered to the host runtime when its name is not user-bound.
    module_values: HashSet<String>,
    /// Locals currently in scope, innermost last. Tracked while emitting so a
    /// local shadowing of `println` does not leak into unrelated functions.
    local_scopes: Vec<HashSet<String>>,
    /// Every user-written identifier, used to keep generated temporaries
    /// hygienic against deliberate `__astra_tmp_*` bindings.
    user_identifiers: HashSet<String>,
    foreign_modules: BTreeSet<String>,
    foreign_functions: BTreeSet<String>,
    rejects: Vec<BackendError>,
    main_return: Option<String>,
    in_result_fn: bool,
    temporaries: usize,
    scope_modules: usize,
    /// Type parameters of the function currently being emitted. Operations
    /// that need trait bounds on these parameters cannot be lowered.
    active_type_parameters: BTreeSet<String>,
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
        let mut module_values = HashSet::new();
        let mut raw_user_identifiers = HashSet::new();
        let mut reserved_violations = Vec::new();
        for item in &module.ast.items {
            collect_item(item, &mut raw_user_identifiers);
            collect_module_values(item, &mut module_values);
            let mut declared = HashSet::new();
            collect_declared_names(item, &mut declared);
            for name in declared {
                if reserved_name(&name) {
                    reserved_violations.push(name);
                }
            }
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
                    if decl.name == "astra_rt" {
                        reserved_violations.push("astra_rt".to_owned());
                    }
                    foreign_modules.insert(decl.name.clone());
                    for function in &decl.functions {
                        foreign_functions.insert(function.name.clone());
                    }
                }
                _ => {}
            }
        }
        let user_identifiers: HashSet<String> = raw_user_identifiers
            .into_iter()
            .map(|name| ident(&name))
            .collect();
        let mut rejects = Vec::new();
        if let Some(name) = reserved_violations.first() {
            rejects.push(BackendError::new(
                "NS8001",
                format!("'{name}' is reserved by the Rust backend runtime"),
            ));
        }
        Self {
            module,
            annotations,
            type_names,
            module_values,
            local_scopes: Vec::new(),
            user_identifiers,
            foreign_modules,
            foreign_functions,
            rejects,
            main_return: None,
            in_result_fn: false,
            temporaries: 0,
            scope_modules: 0,
            active_type_parameters: BTreeSet::new(),
        }
    }

    fn reject(&mut self, code: &'static str, message: impl Into<String>) -> String {
        self.rejects.push(BackendError::new(code, message.into()));
        "()".to_owned()
    }

    /// Returns a generated binding name that cannot collide with any name the
    /// user wrote. The counter keeps moving until the candidate is free.
    fn fresh(&mut self) -> String {
        loop {
            self.temporaries += 1;
            let candidate = format!("__astra_tmp_{}", self.temporaries);
            if !self.user_identifiers.contains(&candidate) {
                return candidate;
            }
        }
    }

    fn is_user_bound(&self, name: &str) -> bool {
        self.module_values.contains(name)
            || self.local_scopes.iter().any(|scope| scope.contains(name))
    }

    fn push_scope(&mut self) {
        self.local_scopes.push(HashSet::new());
    }

    fn pop_scope(&mut self) {
        self.local_scopes.pop();
    }

    fn bind_local(&mut self, name: &str) {
        if let Some(scope) = self.local_scopes.last_mut() {
            scope.insert(name.to_owned());
        }
    }

    fn fresh_module(&mut self) -> String {
        loop {
            self.scope_modules += 1;
            let candidate = format!("__astra_scope_{}", self.scope_modules);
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

    /// True when `ty` mentions one of the type parameters of the function
    /// currently being emitted.
    fn type_uses_active_generic(&self, ty: &astra_core::types::Type) -> bool {
        use astra_core::types::Type as Sem;
        match ty {
            Sem::Generic(name) => self.active_type_parameters.contains(name),
            Sem::Named(_, args) | Sem::Tuple(args) => {
                args.iter().any(|arg| self.type_uses_active_generic(arg))
            }
            Sem::Option(inner)
            | Sem::Array(inner)
            | Sem::Slice(inner)
            | Sem::FixedArray(inner, _)
            | Sem::Range(inner) => self.type_uses_active_generic(inner),
            Sem::Result(ok, error) => {
                self.type_uses_active_generic(ok) || self.type_uses_active_generic(error)
            }
            Sem::Map(key, value) => {
                self.type_uses_active_generic(key) || self.type_uses_active_generic(value)
            }
            Sem::Function(_)
            | Sem::I8
            | Sem::I16
            | Sem::I32
            | Sem::I64
            | Sem::U8
            | Sem::U16
            | Sem::U32
            | Sem::U64
            | Sem::Usize
            | Sem::Isize
            | Sem::F32
            | Sem::F64
            | Sem::Bool
            | Sem::Char
            | Sem::Str
            | Sem::Bytes
            | Sem::Unit
            | Sem::Never
            | Sem::Error
            | Sem::Unknown => false,
        }
    }

    fn expr_uses_active_generic(&mut self, expression: &Expr) -> bool {
        match self.type_of(expression) {
            Some(ty) => self.type_uses_active_generic(&ty),
            None => false,
        }
    }

    /// Rejects an operation that would need a trait bound on a generic
    /// parameter. Neo Astra has no bound syntax, so there is no honest way to
    /// lower it to Rust.
    fn reject_generic_operation(&mut self, operation: &str) -> String {
        self.reject(
            "NS8021",
            format!(
                "generic function body uses '{operation}' on a type parameter; the Rust backend cannot infer trait bounds"
            ),
        )
    }

    fn type_arguments_suffix(&mut self, arguments: &[Type]) -> String {
        if arguments.is_empty() {
            return String::new();
        }
        let rendered: Vec<String> = arguments.iter().map(|ty| self.rust_type(ty)).collect();
        format!("::<{}>", rendered.join(", "))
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
                "str" => return "std::string::String".to_owned(),
                "bytes" => return "Vec<u8>".to_owned(),
                "Never" => {
                    return self.reject(
                        "NS8001",
                        "the never type is not supported in declared types by the Rust backend",
                    );
                }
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
                    let args: Vec<String> =
                        path.arguments.iter().map(|t| self.rust_type(t)).collect();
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
            Sem::Str => "std::string::String".into(),
            Sem::Bytes => "Vec<u8>".into(),
            Sem::Unit => "()".into(),
            Sem::Never => self.reject(
                "NS8001",
                "the never type is not supported in inferred binding types by the Rust backend",
            ),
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
            Sem::Range(_) => self.reject(
                "NS8021",
                "range values outside a for-loop iterable are not supported by the Rust backend",
            ),
            Sem::Map(key, value) => format!(
                "astra_rt::OrderedMap<{}, {}>",
                self.semantic_type(key),
                self.semantic_type(value)
            ),
            Sem::Tuple(elements) => {
                tuple_type(elements.iter().map(|t| self.semantic_type(t)).collect())
            }
            Sem::Named(name, args) => {
                if let Some(error) = builtin_error(name) {
                    return error.to_owned();
                }
                let base = ident(name);
                if args.is_empty() {
                    base
                } else {
                    let rendered: Vec<String> =
                        args.iter().map(|t| self.semantic_type(t)).collect();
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
            Literal::String(text) => format!("std::string::String::from({})", string_literal(text)),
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
                if self.expr_uses_active_generic(operand) {
                    return self.reject_generic_operation("unary operator");
                }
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
                if self.expr_uses_active_generic(left) || self.expr_uses_active_generic(right) {
                    return self.reject_generic_operation("binary operator");
                }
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
                if self.expr_uses_active_generic(target) {
                    return self.reject_generic_operation("assignment");
                }
                let lhs = self.assignment_target(target);
                let rhs = self.expression(value);
                format!("{lhs} = {rhs}")
            }
            ExprKind::Call { callee, arguments } => self.call(callee, arguments),
            ExprKind::Index { target, index } => {
                if self.expr_uses_active_generic(target) {
                    return self.reject_generic_operation("indexing");
                }
                let target = self.expression(target);
                let index = self.expression(index);
                format!("({target})[({index}) as usize]")
            }
            ExprKind::Member { target, member } => {
                if let ExprKind::Identifier(name) = &target.kind
                    && (self.type_names.contains(name)
                        || matches!(name.as_str(), "Option" | "Result"))
                {
                    return format!("{}::{}", ident(name), ident(member));
                }
                if self.expr_uses_active_generic(target) {
                    return self.reject_generic_operation("member access");
                }
                format!("{}.{}", self.expression(target), ident(member))
            }
            ExprKind::TypeArguments { target, arguments } => {
                let suffix = self.type_arguments_suffix(arguments);
                match &target.kind {
                    ExprKind::Identifier(name) => format!("{}{suffix}", ident(name)),
                    _ => format!("{}{suffix}", self.expression(target)),
                }
            }
            ExprKind::Range {
                start,
                end,
                inclusive,
            } => {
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
                let name = path_name(path);
                let suffix = self.type_arguments_suffix(&path.arguments);
                let parts: Vec<String> = fields
                    .iter()
                    .map(|field| {
                        format!("{}: {}", ident(&field.name), self.expression(&field.value))
                    })
                    .collect();
                format!("{}{suffix} {{ {} }}", ident(name), parts.join(", "))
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
                        format!(
                            "if {condition} {then_block} else {}",
                            self.expression(expression)
                        )
                    }
                }
            }
            ExprKind::Match { value, arms } => {
                if self.expr_uses_active_generic(value) {
                    return self.reject_generic_operation("match on a generic value");
                }
                let value = self.expression(value);
                let rendered: Vec<String> = arms
                    .iter()
                    .map(|arm| {
                        self.push_scope();
                        let mut names = HashSet::new();
                        pattern_names(&arm.pattern, &mut names);
                        for name in names {
                            self.bind_local(&name);
                        }
                        let pattern = self.pattern(&arm.pattern);
                        let body = match &arm.body {
                            MatchArmBody::Expr(expression) => self.expression(expression),
                            MatchArmBody::Block(block) => self.block(block, 0),
                        };
                        self.pop_scope();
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
        let mut lines = vec![format!("let mut {name} = astra_rt::OrderedMap::new();")];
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
        // Explicit type arguments become a Rust turbofish on the callee.
        let (callee, suffix) = match &callee.kind {
            ExprKind::TypeArguments { target, arguments } => {
                (target.as_ref(), self.type_arguments_suffix(arguments))
            }
            _ => (callee, String::new()),
        };
        if let ExprKind::Identifier(name) = &callee.kind {
            // A user binding shadows a builtin: emit an ordinary call instead
            // of silently lowering it to a host-runtime helper.
            let user_bound = self.is_user_bound(name);
            if !user_bound {
                match name.as_str() {
                    "Some" | "Ok" | "Err" => {
                        let args: Vec<String> =
                            arguments.iter().map(|e| self.expression(e)).collect();
                        return format!("{name}{suffix}({})", args.join(", "));
                    }
                    "print" | "println" => {
                        if arguments.len() != 1 {
                            return self.reject(
                                "NS8021",
                                format!("{name} expects exactly one argument in the Rust backend"),
                            );
                        }
                        if self.expr_uses_active_generic(&arguments[0]) {
                            return self
                                .reject_generic_operation(&format!("{name} on a generic value"));
                        }
                        let value = self.expression(&arguments[0]);
                        return format!("astra_rt::{name}(&({value}))");
                    }
                    "assert" => {
                        if arguments.is_empty() {
                            return self.reject("NS8021", "assert expects a condition");
                        }
                        if self.expr_uses_active_generic(&arguments[0]) {
                            return self.reject_generic_operation("assert on a generic value");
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
            }
            if self.type_names.contains(name) {
                let args: Vec<String> = arguments.iter().map(|e| self.expression(e)).collect();
                return format!("{}{suffix}({})", ident(name), args.join(", "));
            }
            if self.foreign_functions.contains(name) {
                let args: Vec<String> = arguments.iter().map(|e| self.expression(e)).collect();
                return format!("unsafe {{ {}{suffix}({}) }}", ident(name), args.join(", "));
            }
            let args: Vec<String> = arguments.iter().map(|e| self.expression(e)).collect();
            return format!("{}{suffix}({})", ident(name), args.join(", "));
        }
        if let ExprKind::Member { target, member } = &callee.kind {
            if let ExprKind::Identifier(name) = &target.kind
                && (self.type_names.contains(name) || matches!(name.as_str(), "Option" | "Result"))
            {
                let args: Vec<String> = arguments.iter().map(|e| self.expression(e)).collect();
                return format!(
                    "{}::{}{suffix}({})",
                    ident(name),
                    ident(member),
                    args.join(", ")
                );
            }
            return self.method_call(target, member, arguments);
        }
        let target = self.expression(callee);
        let args: Vec<String> = arguments.iter().map(|e| self.expression(e)).collect();
        format!("({target}){suffix}({})", args.join(", "))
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
        if self.expr_uses_active_generic(target) {
            return self.reject_generic_operation("method call on a generic value");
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
            "byte_at" => format!(
                "astra_rt::str_byte_at({name}, {})",
                args.first().cloned().unwrap_or_default()
            ),
            "char_at" => format!(
                "astra_rt::str_char_at({name}, {})",
                args.first().cloned().unwrap_or_default()
            ),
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
            "wrapping_add" => format!(
                "({name}).wrapping_add({})",
                args.first().cloned().unwrap_or_default()
            ),
            "wrapping_sub" => format!(
                "({name}).wrapping_sub({})",
                args.first().cloned().unwrap_or_default()
            ),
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
                let source_name = name.clone();
                let name = ident(name);
                let rendered = self.expression(value);
                let inferred = self.type_of(value);
                let rendered_type = ty
                    .as_ref()
                    .map(|t| self.rust_type(t))
                    .or_else(|| {
                        // `let x: ! = ...` is not usable Rust; let inference
                        // coerce diverging values instead of annotating them.
                        inferred
                            .as_ref()
                            .filter(|t| !matches!(t, astra_core::types::Type::Never))
                            .map(|t| self.semantic_type(t))
                    })
                    .unwrap_or_default();
                let mutable = if *mutable { "mut " } else { "" };
                let rendered_stmt = if rendered_type.is_empty() {
                    format!("{prefix}let {mutable}{name} = {rendered};\n")
                } else {
                    format!("{prefix}let {mutable}{name}: {rendered_type} = {rendered};\n")
                };
                self.bind_local(&source_name);
                rendered_stmt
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
                format!("{prefix}while {condition} {}\n", self.block(body, indent))
            }
            StmtKind::For {
                binding,
                iterable,
                body,
            } => {
                let binding_source = binding.clone();
                let binding = ident(binding);
                let iterable = match &iterable.kind {
                    ExprKind::Range {
                        start,
                        end,
                        inclusive,
                    } => {
                        let start = self.expression(start);
                        let end = self.expression(end);
                        if *inclusive {
                            format!("({start})..=({end})")
                        } else {
                            format!("({start})..({end})")
                        }
                    }
                    _ => {
                        if self.expr_uses_active_generic(iterable) {
                            self.reject_generic_operation("iteration over a generic value")
                        } else {
                            self.expression(iterable)
                        }
                    }
                };
                self.bind_local(&binding_source);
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
                self.push_scope();
                for statement in &scoped.statements {
                    out.push_str(&self.statement(statement, indent + 1, false));
                }
                self.pop_scope();
                out.push_str(&pad(indent));
                out.push_str("}\n");
                out
            }
        }
    }

    fn block(&mut self, block: &astra_core::ast::Block, indent: usize) -> String {
        self.push_scope();
        let mut out = String::from("{\n");
        let last = block.statements.len().saturating_sub(1);
        for (index, statement) in block.statements.iter().enumerate() {
            out.push_str(&self.statement(statement, indent + 1, index == last));
        }
        out.push_str(&pad(indent));
        out.push('}');
        self.pop_scope();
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
                    let return_ok = function.return_type.as_ref().is_none_or(|ty| {
                        matches!(&ty.kind, TypeKind::Unit)
                            || matches!(&ty.kind, TypeKind::Path(path) if named_path(path, "i32"))
                    });
                    if !function.parameters.is_empty()
                        || !return_ok
                        || !function.error_set.is_empty()
                        || self.main_return.is_some()
                    {
                        self.reject(
                            "NS8001",
                            "main must take no parameters, return i32 or unit, declare no error effect, and appear exactly once",
                        );
                    }
                    let return_type =
                        self.function_return(&function.return_type, &function.error_set);
                    self.main_return = Some(return_type);
                    "astra_main".to_owned()
                } else if function.name == "astra_main" {
                    self.reject("NS8001", "astra_main is reserved by the Rust backend");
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
                let previous_result_fn = self.in_result_fn;
                let previous_generics = std::mem::replace(
                    &mut self.active_type_parameters,
                    function.type_parameters.iter().cloned().collect(),
                );
                self.in_result_fn = !function.error_set.is_empty();
                self.push_scope();
                for parameter in &function.parameters {
                    self.bind_local(&parameter.name);
                }
                let body = self.block(&function.body, 0);
                self.pop_scope();
                self.in_result_fn = previous_result_fn;
                self.active_type_parameters = previous_generics;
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
                        format!(
                            "{header}pub struct {name}{generics} {{\n{}\n}}\n",
                            rendered.join(",\n")
                        )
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
                            let rendered: Vec<String> = fields
                                .iter()
                                .map(|field| self.rust_type(&field.ty))
                                .collect();
                            format!("{}({})", ident(&variant.name), rendered.join(", "))
                        }
                    })
                    .collect();
                format!(
                    "{header}pub enum {name} {{\n    {}\n}}\n",
                    variants.join(",\n    ")
                )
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
                            "read_line" => {
                                let return_ok = function.return_type.as_ref().is_some_and(|ty| {
                                    matches!(&ty.kind, TypeKind::Path(path) if named_path(path, "str"))
                                });
                                if !return_ok || !function.error_set.is_empty() {
                                    self.reject(
                                        "NS8021",
                                        "io.read_line must be declared as `fn read_line() -> str` with no error effect",
                                    );
                                    continue;
                                }
                                wrappers.push(format!(
                                    "    pub fn {name}() -> String {{ astra_rt::read_line() }}"
                                ));
                            }
                            "read_int" => {
                                let return_ok = function.return_type.as_ref().is_some_and(|ty| {
                                    matches!(&ty.kind, TypeKind::Path(path) if named_path(path, "i32"))
                                });
                                let errors_ok = function.error_set.len() == 1
                                    && named_path(&function.error_set[0], "ParseIntError");
                                if !return_ok || !errors_ok {
                                    self.reject(
                                        "NS8021",
                                        "io.read_int must be declared as `fn read_int() -> i32 ! ParseIntError`",
                                    );
                                    continue;
                                }
                                wrappers.push(format!(
                                    "    pub fn {name}() -> Result<i32, astra_rt::ParseIntError> {{ astra_rt::read_int() }}"
                                ));
                            }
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
                        format!(
                            "    pub fn {name}({}) -> {return_type};",
                            parameters.join(", ")
                        )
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
                // Items in a scope are private to that scope. Flattening them
                // into the crate root would let two scopes define the same
                // name twice, so emit a real Rust module instead.
                let module_name = self.fresh_module();
                let had_main = self.main_return.is_some();
                let mut inner = String::new();
                inner.push_str("    use super::*;\n    use crate::astra_rt;\n");
                for item in &scoped.items {
                    inner.push_str(&self.item(item));
                }
                let indented = inner
                    .lines()
                    .map(|line| {
                        if line.trim().is_empty() {
                            line.to_owned()
                        } else {
                            format!("    {line}")
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                let mut out = format!("{header}mod {module_name} {{\n{indented}}}\n");
                if !had_main && self.main_return.is_some() {
                    out.push_str(&format!("pub use {module_name}::astra_main;\n"));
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
            self.module.name, PRELUDE, body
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
        other if other.is_control() => format!("\\u{{{:x}}}", other as u32),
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
