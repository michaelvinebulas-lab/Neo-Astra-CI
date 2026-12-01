//! Deterministic Ruby source emitter for the checked AST boundary.
//!
//! The emitter mirrors the structure of `astra-codegen-rust::emit` but targets
//! Ruby idioms: `def`/`end`, `each` loops, `case`/`when`, native arrays and
//! ordered hashes, struct classes, enum modules, and the embedded `AstraRT`
//! prelude for Option/Result wrappers and host helpers.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use astra_core::ast::{
    BinaryOp, Block, ElseBranch, Expr, ExprKind, FailArguments, FieldInit, Item, ItemKind, Literal,
    MapEntry, MatchArmBody, Pattern, PatternKind, ScriptBlock, Stmt, StmtKind, StructFields, Type,
    TypeKind, TypePath, UnaryOp,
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

/// Names that are only meaningful as declared types in this backend. An
/// inference-only use (for example `Channel.create()`) has no runtime
/// representation and must be rejected just like a declaration.
fn is_inference_only_type(name: &str) -> bool {
    matches!(name, "Task" | "Channel" | "Ptr" | "Region")
}

fn inference_only_name(expression: &Expr) -> Option<&str> {
    match &expression.kind {
        ExprKind::Identifier(name) if is_inference_only_type(name) => Some(name),
        ExprKind::Member { target, .. } => inference_only_name(target),
        ExprKind::TypeArguments { target, .. } => inference_only_name(target),
        _ => None,
    }
}

/// The runtime namespace injected by the prelude. User declarations (and
/// required foreign namespaces) may never claim it: reopening or reassigning
/// `AstraRT` would break every helper call in the emitted program.
const RESERVED_RUNTIME_NAMESPACE: &str = "AstraRT";

/// The checked type of an inference-only surface expression. `Task`,
/// `Channel`, `Ptr`, and `Region` have no Ruby representation, so any
/// expression whose inferred type is one of them is rejected even when it
/// never appears in a type annotation.
fn inference_only_sem_type(ty: &astra_core::types::Type) -> Option<&str> {
    match ty {
        astra_core::types::Type::Named(name, _) if is_inference_only_type(name) => Some(name),
        _ => None,
    }
}

/// Whether a declared type mentions the `Option`/`Result` wrappers. A foreign
/// host returns raw Ruby values, so a wrapper-typed signature cannot be
/// marshalled and is rejected instead of silently mismatched at the call site.
fn mentions_wrapper(ty: &Type) -> bool {
    match &ty.kind {
        TypeKind::Path(path) => path
            .segments
            .iter()
            .any(|segment| segment == "Option" || segment == "Result"),
        TypeKind::Array(inner) | TypeKind::FixedArray(inner, _) => mentions_wrapper(inner),
        TypeKind::Map(key, value) => mentions_wrapper(key) || mentions_wrapper(value),
        TypeKind::Tuple(elements) => elements.iter().any(mentions_wrapper),
        TypeKind::Function { .. } | TypeKind::Unit => false,
    }
}

/// Sanitizes a source identifier into a legal Ruby local/method spelling.
/// Unicode letters are preserved; an uppercase-leading name is lowered (Ruby
/// would otherwise read it as a constant), and the reserved temporary prefix
/// is rewritten so user names can never collide with generated temporaries.
fn local_base(name: &str) -> String {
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
        out.push('x');
    }
    if let Some(first) = out.chars().next() {
        if first.is_uppercase() {
            let lowered: String = first.to_lowercase().collect();
            out.replace_range(0..first.len_utf8(), &lowered);
        }
    }
    if out.as_bytes()[0].is_ascii_digit() {
        out.insert(0, '_');
    }
    if is_ruby_keyword(&out) {
        out.push('_');
    }
    if out.starts_with("__astra_tmp") || out == "__astra_v" {
        out = format!("astra_user_{out}");
    }
    out
}

/// Sanitizes a source name into a valid Ruby constant spelling. Leading
/// underscores and digits are dropped because neither starts a Ruby constant,
/// and the first letter is upper-cased.
fn const_base(name: &str) -> String {
    let raw = local_base(name);
    let trimmed: String = raw
        .chars()
        .skip_while(|ch| *ch == '_' || ch.is_numeric())
        .collect();
    let mut out = if trimmed.is_empty() {
        "AstraConst".to_owned()
    } else {
        trimmed
    };
    if let Some(first) = out.chars().next() {
        if first.is_lowercase() {
            let uppered: String = first.to_uppercase().collect();
            out.replace_range(0..first.len_utf8(), &uppered);
        }
    }
    out
}

/// Per-emitter name registry. Every user-supplied identifier is mapped to a
/// collision-free Ruby spelling, and generated temporaries live in a reserved
/// namespace that user names are rewritten away from.
#[derive(Default)]
struct Names {
    locals: HashMap<String, String>,
    constants: HashMap<String, String>,
    used: BTreeSet<String>,
    temporaries: usize,
}

impl Names {
    fn new() -> Self {
        let mut used = BTreeSet::new();
        used.insert("__astra_v".to_owned());
        Self {
            locals: HashMap::new(),
            constants: HashMap::new(),
            used,
            temporaries: 0,
        }
    }

    fn unique(
        map: &mut HashMap<String, String>,
        used: &mut BTreeSet<String>,
        original: &str,
        base: String,
    ) -> String {
        if let Some(name) = map.get(original) {
            return name.clone();
        }
        let mut candidate = base.clone();
        let mut count = 2;
        while used.contains(&candidate) {
            candidate = format!("{base}_{count}");
            count += 1;
        }
        used.insert(candidate.clone());
        map.insert(original.to_owned(), candidate.clone());
        candidate
    }

    fn local(&mut self, original: &str) -> String {
        let base = local_base(original);
        Self::unique(&mut self.locals, &mut self.used, original, base)
    }

    fn constant(&mut self, original: &str) -> String {
        let base = const_base(original);
        Self::unique(&mut self.constants, &mut self.used, original, base)
    }

    fn fresh(&mut self) -> String {
        loop {
            self.temporaries += 1;
            let candidate = format!("__astra_tmp_{}", self.temporaries);
            if !self.used.contains(&candidate) {
                self.used.insert(candidate.clone());
                return candidate;
            }
        }
    }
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

/// Flattens user-supplied text that is embedded in a generated comment so it
/// cannot inject a new line or a Ruby expression.
fn comment_text(value: &str) -> String {
    value
        .chars()
        .map(|ch| if ch.is_control() { '_' } else { ch })
        .collect()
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
    /// (module, function) pairs. A bare name is only emitted as a foreign call
    /// when it belongs to exactly one module and does not shadow a local name.
    foreign_functions: BTreeSet<(String, String)>,
    /// Foreign function names claimed by more than one module (or shadowing a
    /// local declaration); ambiguous names are rejected rather than guessed.
    ambiguous_foreign_functions: BTreeSet<String>,
    names: Names,
    rejects: Vec<BackendError>,
    has_main: bool,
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
        // Sanitized spelling -> (module, source name) claims. Two source names
        // that sanitize to the same Ruby call would otherwise silently merge.
        let mut foreign_owners: BTreeMap<String, BTreeSet<(String, String)>> = BTreeMap::new();
        let mut local_names = BTreeSet::new();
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
                        foreign_functions.insert((decl.name.clone(), function.name.clone()));
                        foreign_owners
                            .entry(local_base(&function.name))
                            .or_default()
                            .insert((decl.name.clone(), function.name.clone()));
                    }
                }
                ItemKind::Function(decl) => {
                    local_names.insert(decl.name.clone());
                }
                ItemKind::Constant(decl) => {
                    local_names.insert(decl.name.clone());
                }
                _ => {}
            }
        }
        // A foreign function name claimed by two modules, or one that shadows
        // a locally declared name/builtin, has no unambiguous dispatch target.
        let builtin_names = [
            "Some", "Ok", "Err", "print", "println", "puts", "assert", "dbg", "bytes",
        ];
        let local_bases: BTreeSet<String> =
            local_names.iter().map(|name| local_base(name)).collect();
        let builtin_bases: BTreeSet<String> =
            builtin_names.iter().map(|name| local_base(name)).collect();
        let mut ambiguous_foreign_functions = BTreeSet::new();
        for (base, claims) in foreign_owners {
            let modules: BTreeSet<&str> =
                claims.iter().map(|(module, _)| module.as_str()).collect();
            let sources: BTreeSet<&str> = claims.iter().map(|(_, name)| name.as_str()).collect();
            if modules.len() > 1
                || sources.len() > 1
                || local_bases.contains(&base)
                || builtin_bases.contains(&base)
                || is_ruby_keyword(&base)
            {
                for (_, function) in claims {
                    ambiguous_foreign_functions.insert(function);
                }
            }
        }
        let mut rejects = Vec::new();
        if !ambiguous_foreign_functions.is_empty() {
            rejects.push(BackendError::new(
                "NS8001",
                "foreign function names must be unique across modules and must not shadow local names",
            ));
        }
        Self {
            module,
            annotations,
            type_names,
            tuple_structs,
            enum_variant_fields,
            foreign_modules,
            foreign_functions,
            ambiguous_foreign_functions,
            names: Names::new(),
            rejects,
            has_main: false,
        }
    }

    fn reject(&mut self, code: &'static str, message: impl Into<String>) -> String {
        self.rejects.push(BackendError::new(code, message.into()));
        "nil".to_owned()
    }

    fn fresh(&mut self) -> String {
        self.names.fresh()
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

    /// Whether a wrapping operation must sign-extend its masked result.
    fn wrap_signed(&self, expression: &Expr) -> bool {
        use astra_core::types::Type as Sem;
        matches!(
            self.type_of(expression),
            Some(Sem::I8 | Sem::I16 | Sem::I32 | Sem::I64 | Sem::Isize)
        )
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
            TypeKind::Map(key, value) => {
                format!("Hash<{}, {}>", self.check_type(key), self.check_type(value))
            }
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
                    local_base(name)
                } else {
                    format!("{}<{}>", local_base(name), args.join(", "))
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
                bindings.push(format!("{} = {}", self.names.local(name), value));
                Some("->(__astra_v) { true }".to_owned())
            }
            PatternKind::Literal(literal) => Some(self.literal(literal)),
            PatternKind::Tuple(patterns) => {
                let length = patterns.len();
                for (index, inner) in patterns.iter().enumerate() {
                    if let PatternKind::Identifier(name) = &inner.kind {
                        bindings.push(format!("{} = {}[{}]", self.names.local(name), value, index));
                    }
                }
                Some(format!(
                    "->(__astra_v) {{ __astra_v.is_a?(Array) && __astra_v.length == {length} }}"
                ))
            }
            PatternKind::Constructor { path, arguments } => {
                let name = path.segments.last().map(String::as_str).unwrap_or("");
                match name {
                    "Some" | "Ok" => {
                        let outer = if name == "Some" {
                            "__astra_v.is_a?(AstraRT::Option) && __astra_v.some?"
                        } else {
                            "__astra_v.is_a?(AstraRT::Result) && __astra_v.ok?"
                        };
                        let inner_value = if name == "Some" {
                            format!("{value}.value")
                        } else {
                            format!("{value}.value")
                        };
                        let mut conditions = vec![outer.to_owned()];
                        for inner in arguments {
                            match &inner.kind {
                                PatternKind::Identifier(binding) => {
                                    bindings.push(format!(
                                        "{} = {}",
                                        self.names.local(binding),
                                        inner_value
                                    ));
                                }
                                _ => {
                                    if let Some(inner_guard) =
                                        self.pattern(inner, &inner_value, bindings)
                                    {
                                        conditions.push(format!(
                                            "({}).call({})",
                                            inner_guard, inner_value
                                        ));
                                    }
                                }
                            }
                        }
                        Some(format!("->(__astra_v) {{ {} }}", conditions.join(" && ")))
                    }
                    "None" => Some(
                        "->(__astra_v) { __astra_v.is_a?(AstraRT::Option) && __astra_v.none? }"
                            .to_owned(),
                    ),
                    "Err" => {
                        let mut conditions =
                            vec!["__astra_v.is_a?(AstraRT::Result) && __astra_v.err?".to_owned()];
                        for inner in arguments {
                            match &inner.kind {
                                PatternKind::Identifier(binding) => {
                                    bindings.push(format!(
                                        "{} = {}.error",
                                        self.names.local(binding),
                                        value
                                    ));
                                }
                                _ => {
                                    let inner_value = format!("{value}.error");
                                    if let Some(inner_guard) =
                                        self.pattern(inner, &inner_value, bindings)
                                    {
                                        conditions.push(format!(
                                            "({}).call({})",
                                            inner_guard, inner_value
                                        ));
                                    }
                                }
                            }
                        }
                        Some(format!("->(__astra_v) {{ {} }}", conditions.join(" && ")))
                    }
                    _ => {
                        for (index, inner) in arguments.iter().enumerate() {
                            if let PatternKind::Identifier(binding) = &inner.kind {
                                bindings.push(format!(
                                    "{} = {}[{}]",
                                    self.names.local(binding),
                                    value,
                                    index
                                ));
                            }
                        }
                        Some(self.names.constant(name))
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
                    format!(
                        "{}::{}",
                        self.names.constant(prefix),
                        self.names.constant(variant)
                    )
                } else {
                    self.names.constant(variant)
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
                            bindings.push(format!(
                                "{} = {}.{}",
                                self.names.local(binding),
                                value,
                                self.names.local(&field)
                            ));
                        }
                    }
                }
                Some(target)
            }
        }
    }

    fn expression(&mut self, expression: &Expr) -> String {
        // `Task`, `Channel`, `Ptr`, and `Region` have no Ruby representation,
        // so an expression whose *inferred* type is one of them is rejected
        // even when it never spells the type name (the identifier forms are
        // also covered in the `Member` and `Call` arms below).
        // `Spawn` has its own specific diagnostic below, so let it through here
        // rather than pre-empting it with the generic Task-type rejection.
        let skip_inference_check = matches!(expression.kind, ExprKind::Spawn { .. });
        if let Some(name) = (!skip_inference_check)
            .then(|| self.type_of(expression))
            .flatten()
            .and_then(|ty| inference_only_sem_type(&ty).map(str::to_owned))
        {
            return self.reject(
                "NS8001",
                format!("type '{name}' is not supported by the Ruby backend first slice"),
            );
        }
        match &expression.kind {
            ExprKind::Literal(literal) => self.literal(literal),
            ExprKind::Identifier(name) if name == "None" => "AstraRT::Option.none".to_owned(),
            ExprKind::Identifier(name) => self.names.local(name),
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
                        let suffix = if self.wrap_signed(left) {
                            "_signed"
                        } else {
                            ""
                        };
                        return format!("AstraRT.wrap_add{suffix}({lhs}, {rhs}, {bits})");
                    }
                    BinaryOp::SubtractWrap => {
                        let bits = self.wrap_bits(left);
                        let suffix = if self.wrap_signed(left) {
                            "_signed"
                        } else {
                            ""
                        };
                        return format!("AstraRT.wrap_sub{suffix}({lhs}, {rhs}, {bits})");
                    }
                    BinaryOp::MultiplyWrap => {
                        let bits = self.wrap_bits(left);
                        let suffix = if self.wrap_signed(left) {
                            "_signed"
                        } else {
                            ""
                        };
                        return format!("AstraRT.wrap_mul{suffix}({lhs}, {rhs}, {bits})");
                    }
                    BinaryOp::DivideWrap => {
                        let bits = self.wrap_bits(left);
                        let suffix = if self.wrap_signed(left) {
                            "_signed"
                        } else {
                            ""
                        };
                        return format!("AstraRT.wrap_div{suffix}({lhs}, {rhs}, {bits})");
                    }
                    BinaryOp::Add => "+",
                    BinaryOp::Subtract => "-",
                    BinaryOp::Multiply => "*",
                    // Ruby's `/` and `%` floor; Astra truncates toward zero.
                    BinaryOp::Divide => {
                        return format!("AstraRT.div_trunc({lhs}, {rhs})");
                    }
                    BinaryOp::Remainder => {
                        return format!("AstraRT.rem_trunc({lhs}, {rhs})");
                    }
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
                    if is_inference_only_type(name) {
                        return self.reject(
                            "NS8001",
                            format!(
                                "type '{name}' is not supported by the Ruby backend first slice"
                            ),
                        );
                    }
                    if self
                        .enum_variant_fields
                        .contains_key(&(name.clone(), member.clone()))
                    {
                        return format!(
                            "{}::{}.new",
                            self.names.constant(name),
                            self.names.constant(member)
                        );
                    }
                    if self.foreign_modules.contains(name) {
                        return format!(
                            "{}.{}",
                            self.names.constant(name),
                            self.names.local(member)
                        );
                    }
                }
                if member.chars().all(|c| c.is_ascii_digit()) {
                    return format!("{}[{}]", self.expression(target), member);
                }
                format!("{}.{}", self.expression(target), self.names.local(member))
            }
            ExprKind::TypeArguments { target, .. } => self.expression(target),
            ExprKind::Range {
                start,
                end,
                inclusive,
            } => {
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
                let base = self.names.constant(name);
                if self.tuple_structs.contains(name) {
                    let parts: Vec<String> =
                        fields.iter().map(|f| self.expression(&f.value)).collect();
                    format!("{base}.new({})", parts.join(", "))
                } else {
                    let parts: Vec<String> = fields
                        .iter()
                        .map(|field| {
                            format!(
                                "{}: {}",
                                self.names.local(&field.name),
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
                            format!(
                                "{}: {}",
                                self.names.local(&field.name),
                                self.expression(&field.value)
                            )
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
        let mut seen_wildcard = false;
        for arm in arms {
            // Ruby's `else` is always last. Reordering a wildcard silently
            // changed which arm wins, so reject duplicate/late wildcards.
            let is_wildcard = matches!(arm.pattern.kind, PatternKind::Wildcard);
            if is_wildcard && seen_wildcard {
                self.reject("NS8021", "duplicate wildcard arm in match");
            } else if seen_wildcard {
                self.reject("NS8021", "unreachable arm after wildcard in match");
            }
            if is_wildcard {
                seen_wildcard = true;
            }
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
        // Declared types are validated by `check_path`; inference-only uses
        // (for example `Channel.create()`) never reach that path.
        if let Some(name) = inference_only_name(callee) {
            return self.reject(
                "NS8001",
                format!("type '{name}' is not supported by the Ruby backend first slice"),
            );
        }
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
                return format!("{}.new({})", self.names.constant(name), args.join(", "));
            }
            if self.ambiguous_foreign_functions.contains(name) {
                return self.reject(
                    "NS8001",
                    format!("foreign function '{name}' is ambiguous or shadows a local name"),
                );
            }
            if let Some((module, _)) = self
                .foreign_functions
                .iter()
                .find(|(_, function)| function == name)
            {
                return format!(
                    "{}.{}({})",
                    self.names.constant(module),
                    self.names.local(name),
                    args.join(", ")
                );
            }
            return format!("{}({})", self.names.local(name), args.join(", "));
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
                        self.names.constant(name),
                        self.names.local(member),
                        args.join(", ")
                    );
                }
                if self
                    .enum_variant_fields
                    .contains_key(&(name.clone(), member.clone()))
                {
                    return format!(
                        "{}::{}.new({})",
                        self.names.constant(name),
                        self.names.constant(member),
                        args.join(", ")
                    );
                }
                if self.type_names.contains(name) {
                    return format!(
                        "{}::{}({})",
                        self.names.constant(name),
                        self.names.local(member),
                        args.join(", ")
                    );
                }
            }
            return self.method_call(target, member, arguments);
        }
        let target = self.expression(callee);
        format!("{target}.call({})", args.join(", "))
    }

    fn method_call(&mut self, target: &Expr, member: &str, arguments: &[Expr]) -> String {
        use astra_core::types::Type as Sem;
        let receiver = self.type_of(target);
        let args: Vec<String> = arguments.iter().map(|e| self.expression(e)).collect();
        let first = || args.first().cloned().unwrap_or_else(|| "nil".to_owned());
        let second = || args.get(1).cloned().unwrap_or_else(|| "nil".to_owned());
        let value = self.expression(target);
        let is_str = matches!(receiver, Some(Sem::Str));
        let is_bytes = matches!(receiver, Some(Sem::Bytes));
        let is_array = matches!(
            receiver,
            Some(Sem::Array(_) | Sem::FixedArray(..) | Sem::Slice(_))
        );
        let is_map = matches!(receiver, Some(Sem::Map(..)));
        match member {
            // Ruby's `String#length` counts characters; Astra `str.len()`
            // reports UTF-8 bytes.
            "len" => {
                if is_str {
                    format!("AstraRT.str_len({value})")
                } else {
                    format!("{value}.length")
                }
            }
            "char_count" => format!("AstraRT.str_char_count({value})"),
            "slice" => {
                if args.len() != 2 {
                    return self.reject("NS8021", "slice expects two bounds");
                }
                if is_str {
                    // Fallible, byte-offset, UTF-8-boundary checked Result.
                    format!("AstraRT.str_slice({value}, {}, {})", first(), second())
                } else if is_array || is_bytes {
                    // Arrays and bytes use their own helper, not the string one.
                    format!("AstraRT.array_slice({value}, {}, {})", first(), second())
                } else {
                    self.reject(
                        "NS8021",
                        "slice is only supported on str, bytes, and arrays",
                    )
                }
            }
            "push" => format!("{value}.push({})", first()),
            "insert" => {
                if !is_map {
                    return self.reject("NS8021", "insert is only supported on maps");
                }
                format!("AstraRT.hash_insert({value}, {}, {})", first(), second())
            }
            "get" => {
                if is_map {
                    format!("AstraRT.hash_get({value}, {})", first())
                } else if is_array {
                    format!("AstraRT.array_get({value}, {})", first())
                } else {
                    self.reject("NS8021", "get is only supported on maps and arrays")
                }
            }
            "byte_at" => format!("AstraRT.str_byte_at({value}, {})", first()),
            "char_at" => format!("AstraRT.str_char_at({value}, {})", first()),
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
            _ => {
                return self.reject(
                    "NS8021",
                    format!("method '{member}' is not supported by the Ruby backend first slice"),
                )
            }
        }
    }

    fn statement(&mut self, statement: &Stmt, indent: usize, _tail: bool) -> String {
        let prefix = pad(indent);
        match &statement.kind {
            StmtKind::Let {
                name, ty, value, ..
            } => {
                if let Some(ty) = ty {
                    self.check_type(ty);
                }
                format!(
                    "{prefix}{} = {}\n",
                    self.names.local(name),
                    self.expression(value)
                )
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
                    ExprKind::Range {
                        start,
                        end,
                        inclusive,
                    } => {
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
                    self.names.local(binding),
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
            .map(|attribute| format!("# attribute @{}\n", comment_text(&attribute.name)))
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
                    self.names.local(&function.name)
                };
                let parameters: Vec<String> = function
                    .parameters
                    .iter()
                    .map(|parameter| {
                        self.check_type(&parameter.ty);
                        self.names.local(&parameter.name)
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
                let name = self.names.constant(&declaration.name);
                match &declaration.fields {
                    StructFields::Named(fields) => {
                        let readers: Vec<String> = fields
                            .iter()
                            .map(|f| format!(":{}", self.names.local(&f.name)))
                            .collect();
                        let params: Vec<String> = fields
                            .iter()
                            .map(|f| {
                                self.check_type(&f.ty);
                                format!("{}: nil", self.names.local(&f.name))
                            })
                            .collect();
                        let assigns: String = fields
                            .iter()
                            .map(|f| {
                                format!(
                                    "    @{} = {}\n",
                                    self.names.local(&f.name),
                                    self.names.local(&f.name)
                                )
                            })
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
                let module = self.names.constant(&declaration.name);
                let mut variants = String::new();
                let mut constants = Vec::new();
                for variant in &declaration.variants {
                    let variant_name = self.names.constant(&variant.name);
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
                                .map(|name| format!(":{}", self.names.local(name)))
                                .collect();
                            let params: Vec<String> =
                                names.iter().map(|name| self.names.local(name)).collect();
                            let assigns: String = names
                                .iter()
                                .map(|name| {
                                    format!(
                                        "    @{} = {}\n",
                                        self.names.local(name),
                                        self.names.local(name)
                                    )
                                })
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
                let name = self.names.constant(&declaration.name);
                self.check_type(&declaration.ty);
                let value = self.expression(&declaration.value);
                format!("{header}{name} = {value}\n")
            }
            ItemKind::TypeAlias(declaration) => {
                let alias = self.check_type(&declaration.ty);
                format!(
                    "{header}# type alias {} = {alias}\n",
                    local_base(&declaration.name)
                )
            }
            ItemKind::ForeignModule(declaration) => {
                if declaration.name == "io" {
                    self.reject(
                        "NS8021",
                        "the io foreign module is not supported by the Ruby backend first slice",
                    );
                    return String::new();
                }
                // The prelude namespace must stay behind the runtime: reopening
                // or reassigning it would break every helper call.
                if declaration.name == RESERVED_RUNTIME_NAMESPACE {
                    self.reject(
                        "NS8021",
                        format!(
                            "foreign module '{RESERVED_RUNTIME_NAMESPACE}' collides with the \
                             generated Ruby runtime namespace"
                        ),
                    );
                    return String::new();
                }
                // A required Ruby namespace already exposes module functions;
                // wrapping them in another module would either shadow the gem
                // or recurse into itself. Emit only the require and let call
                // sites address the loaded namespace directly.
                for function in &declaration.functions {
                    // A foreign host returns raw Ruby values, so a wrapper-typed
                    // signature cannot be marshalled: reject instead of
                    // silently mismatching at the call site.
                    if function.return_type.as_ref().is_some_and(mentions_wrapper)
                        || function
                            .parameters
                            .iter()
                            .any(|parameter| mentions_wrapper(&parameter.ty))
                    {
                        self.reject(
                            "NS8021",
                            "foreign module signatures may not return Option/Result values in \
                             the Ruby backend first slice",
                        );
                        return String::new();
                    }
                    self.check_type_opt(&function.return_type);
                    for parameter in &function.parameters {
                        self.check_type(&parameter.ty);
                    }
                }
                format!("{header}require '{}'\n", declaration.name.to_lowercase())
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
            comment_text(&self.module.name),
            PRELUDE,
            body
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::IntegerPolicy;
    use astra_core::parser::parse;
    use astra_core::resolver::resolve_module;

    #[test]
    fn identifier_bases_are_valid_ruby_spellings() {
        assert_eq!(const_base("_foo"), "Foo");
        assert_eq!(const_base("1st"), "St");
        assert_eq!(const_base("___"), "AstraConst");
        assert_eq!(const_base("class"), "Class_");
        assert_eq!(local_base("Class"), "class_");
        assert_eq!(local_base("Value"), "value");
        assert_eq!(local_base("__astra_tmp_1"), "astra_user___astra_tmp_1");
    }

    #[test]
    fn comment_text_cannot_inject_a_new_line() {
        assert_eq!(comment_text("a\nb\r\nc"), "a_b__c");
    }

    #[test]
    fn name_registry_avoids_collisions_and_reserves_temporaries() {
        let mut names = Names::new();
        let first = names.local("Class");
        let second = names.local("class");
        assert_eq!(first, "class_");
        assert_ne!(first, second);
        assert_eq!(names.local("Class"), first);
        let temporary = names.fresh();
        assert_eq!(temporary, "__astra_tmp_1");
        let user_temporary = names.local("__astra_tmp_1");
        assert_ne!(user_temporary, temporary);
    }

    #[test]
    fn foreign_function_shadows_are_rejected_at_emission() {
        let source =
            "foreign module a { fn shared() -> i32 }\nforeign module b { fn shared() -> i32 }\n";
        let ast = parse(source).expect("parse");
        let hir = resolve_module(&ast).expect("resolve");
        let module = RubyModule {
            name: "app".to_owned(),
            ast,
            hir,
            annotations: Vec::new(),
            manual_memory_scopes: Vec::new(),
            integer_policy: IntegerPolicy::Wrapping,
        };
        let error = emit(&module).expect_err("ambiguous foreign functions must be rejected");
        assert_eq!(error.code, "NS8001");
        assert!(error.message.contains("foreign function"));
    }
}
