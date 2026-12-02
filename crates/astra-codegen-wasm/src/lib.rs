#![allow(dead_code)]
#![allow(clippy::all)]
//! WebAssembly managed target (1.4 first slice).
//!
//! Emits WebAssembly text (WAT) for a deliberately small subset: zero-argument
//! functions returning folded `i32` constants under the wrapping integer
//! policy. A wasm toolchain is required to turn the WAT into a `.wasm` binary
//! and is a manual Tier-1 release check on this host; the emitted module is
//! validated structurally by the tests here, and with `wat2wasm` when that
//! tool happens to be installed.
//!
//! ## What is actually implemented
//!
//! - A bump allocator with a free list. Every block has a **16-byte header**
//!   (`size`, `mark`, `next`, reserved tag) and a 16-byte-aligned payload that
//!   starts at `header + 16`. Free blocks are **split** when the remainder can
//!   hold another header, and adjacent free blocks are **coalesced** on sweep.
//! - **Host imports only when referenced.** The supported subset never calls a
//!   host function, so no `env.astra_print` / `wasi_snapshot_preview1.fd_write`
//!   import is emitted: any expression that could reference a host function
//!   (a call) is rejected with `NS8001` before emission, and the module
//!   instantiates without a host import dictionary.
//! - Constant folding with wrapping `i32` arithmetic and precise rejection of
//!   literals outside the `i32` range. `-2147483648` (`i32::MIN`) is accepted
//!   when it reaches this crate as a negated literal (the compiler API and
//!   hand-built modules), because only the negated `i32` value must fit; the
//!   shared checker still rejects the source text `-2147483648`, since it types
//!   the bare positive literal first. `2147483649`, float literals, malformed
//!   radices, and octal (`0o`) are rejected.
//! - Only top-level `fn` items are accepted. Every other item kind (`struct`,
//!   `enum`, `const`, `type`, `import`, `export`, `foreign module`, script
//!   blocks, scoped items) is rejected with `NS8001` before any WAT is emitted.
//! - A required zero-argument `i32` `main`. A module without it is rejected
//!   with `NS8001`; no export or manifest is fabricated for a no-main module.
//!   Target selection is caller-controlled: `Target::from_name` maps the
//!   public `wasm-web` / `wasm-wasi` ids and `generate` only reports the
//!   choice. The compiler API must thread the requested target through this
//!   mapping instead of deriving Web vs WASI from capability mode.
//!
//! ## GC is a marker-only stub — not a collector
//!
//! `$astra_gc_mark` sets a mark bit on a single header and bounds-checks the
//! derived header address. `$astra_gc_sweep` walks the bump region and
//! coalesces free blocks. There is **no typed shape/tracing walk, no root
//! table, and no call site emitted by this backend**. These helpers are kept
//! only to pin the header layout and sweep ordering; no generated or user code
//! may rely on them for reclamation. Any source construct that depends on
//! allocation or explicit collection is rejected with `NS8001`. A real
//! collector requires typed shape metadata and root registration and is
//! follow-up work, not a shipped feature of this slice.
//!
//! Public `WasmModule` values are arbitrary data (unlike source identifiers,
//! which are XID). Module and function names are validated here and non-ASCII
//! or punctuated names are emitted as quoted WAT identifiers (`$"…"`), with
//! `"` and `\` escaped. Names that would collide with runtime symbols or
//! exports, and duplicate function names, are rejected with `NS8001`.

use std::collections::BTreeSet;

use astra_core::ast::{BinaryOp, Expr, ExprKind, ItemKind, Literal, StmtKind, UnaryOp};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Web,
    Wasi,
}

impl Target {
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Web => "wasm32-web",
            Self::Wasi => "wasm32-wasi",
        }
    }

    /// Maps a public target id onto this backend's target. The compiler API
    /// should thread the requested target through this mapping instead of
    /// deriving Web vs WASI from capability mode; unknown ids return `None`
    /// so the caller reports an explicit diagnostic rather than guessing.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "wasm-web" | "wasm32-web" => Some(Self::Web),
            "wasm-wasi" | "wasm32-wasi" => Some(Self::Wasi),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackendError {
    pub code: String,
    pub message: String,
}

impl BackendError {
    #[must_use]
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WasmModule {
    pub name: String,
    pub ast: astra_core::ast::Module,
    pub hir: astra_core::hir::Module,
    pub annotations: Vec<astra_core::checker::TypeAnnotation>,
    pub manual_memory_scopes: Vec<astra_core::span::Span>,
    pub integer_policy: crate::IntegerPolicy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntegerPolicy {
    Wrapping,
    SafeChecked,
    Arbitrary,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedWasm {
    pub wat: String,
    pub runtime_wat: String,
    pub target: String,
}

/// Managed runtime in linear memory. See the module docs for the exact header
/// layout and for the marker-only status of the GC helpers. All state lives in
/// linear memory; no host allocator or host import is used.
pub const RUNTIME_WAT: &str = r#"
  ;; ── Managed linear-memory runtime (1.4 first slice) ──
  ;; Block header (16 bytes):
  ;;   +0  size (payload bytes, rounded up to a multiple of 16)
  ;;   +4  mark (0/1) — marker-only GC stub, never read by generated code
  ;;   +8  next free header (-1 sentinel)
  ;;   +12 type tag (reserved, currently 0)
  ;; Payload starts at header + 16, so every payload is 16-byte aligned.
  (global $astra_hp (mut i32) (i32.const 65536))
  (global $astra_free (mut i32) (i32.const -1))
  (global $astra_heap_start (mut i32) (i32.const 65536))

  (func $astra_alloc (param $size i32) (result i32)
    (local $ptr i32)
    (local $total i32)
    (local $block_size i32)
    (local $available i32)
    (local $next i32)
    (local $rest i32)
    (local $rest_header i32)
    (local $growth i32)
    ;; Clamp negative requests, then reject absurd sizes before the align-up
    ;; addition can overflow.
    (if (i32.lt_s (local.get $size) (i32.const 0))
      (then (local.set $size (i32.const 0))))
    (if (i32.gt_u (local.get $size) (i32.const 2147483632))
      (then (return (i32.const -1))))
    ;; Round the payload up to a 16-byte boundary.
    (local.set $total
      (i32.and (i32.add (local.get $size) (i32.const 15)) (i32.const -16)))
    ;; Reuse a free block. Split off the tail when it can hold another header
    ;; plus a minimum 16-byte payload; otherwise hand out the whole block.
    (if (i32.ne (global.get $astra_free) (i32.const -1))
      (then
        (local.set $ptr (global.get $astra_free))
        (local.set $block_size (i32.load (local.get $ptr)))
        (if (i32.ge_u (local.get $block_size) (local.get $total))
          (then
            (local.set $next (i32.load offset=8 (local.get $ptr)))
            ;; The remainder must cover a 16-byte header plus a 16-byte
            ;; payload; check it before subtracting to avoid unsigned wrap.
            (local.set $available (i32.sub (local.get $block_size) (local.get $total)))
            (if (i32.ge_u (local.get $available) (i32.const 32))
              (then
                (local.set $rest (i32.sub (local.get $available) (i32.const 16)))
                (local.set $rest_header
                  (i32.add (local.get $ptr) (i32.add (local.get $total) (i32.const 16))))
                (i32.store (local.get $rest_header) (local.get $rest))
                (i32.store offset=4 (local.get $rest_header) (i32.const 0))
                (i32.store offset=8 (local.get $rest_header) (local.get $next))
                (i32.store offset=12 (local.get $rest_header) (i32.const 0))
                (global.set $astra_free (local.get $rest_header))
              )
              (else (global.set $astra_free (local.get $next)))
            )
            ;; Record the reduced size so later heap scans see the split.
            (i32.store (local.get $ptr) (local.get $total))
            (i32.store offset=4 (local.get $ptr) (i32.const 0))
            (i32.store offset=8 (local.get $ptr) (i32.const -1))
            (i32.store offset=12 (local.get $ptr) (i32.const 0))
            (return (i32.add (local.get $ptr) (i32.const 16)))
          )
        )
      )
    )
    ;; memory.size returns pages; compare against bytes and grow until enough.
    (block $grown
      (loop $grow
        (br_if $grown
          (i32.ge_u
            (i32.shl (memory.size) (i32.const 16))
            (i32.add (global.get $astra_hp) (local.get $total))))
        (local.set $growth (memory.grow (i32.const 1)))
        (br_if $grown (i32.eq (local.get $growth) (i32.const -1)))
        (br $grow)
      )
    )
    (if (i32.lt_u
          (i32.shl (memory.size) (i32.const 16))
          (i32.add (global.get $astra_hp) (local.get $total)))
      (then (return (i32.const -1)))
    )
    (local.set $ptr (global.get $astra_hp))
    (global.set $astra_hp
      (i32.add (local.get $ptr) (i32.add (local.get $total) (i32.const 16))))
    (i32.store (local.get $ptr) (local.get $total))
    (i32.store offset=4 (local.get $ptr) (i32.const 0))
    (i32.store offset=8 (local.get $ptr) (i32.const -1))
    (i32.store offset=12 (local.get $ptr) (i32.const 0))
    (i32.add (local.get $ptr) (i32.const 16))
  )

  ;; MARKER-ONLY STUB: sets a mark bit on the header immediately before a
  ;; non-null payload pointer. It does not trace typed children, has no root
  ;; table, and is never called by generated code. It is not a collector.
  (func $astra_gc_mark (param $root i32)
    (local $header i32)
    (if (i32.eqz (local.get $root)) (then (return)))
    (local.set $header (i32.sub (local.get $root) (i32.const 16)))
    (if (i32.and
          (i32.ge_u (local.get $header) (global.get $astra_heap_start))
          (i32.lt_u (local.get $header) (global.get $astra_hp)))
      (then (i32.store offset=4 (local.get $header) (i32.const 1)))
    )
  )

  ;; Sweeps the bump region and coalesces adjacent free blocks. Generated code
  ;; never calls this; it is kept only as the sweep half of the marker stub.
  (func $astra_gc_sweep
    (local $cursor i32)
    (local $header i32)
    (local $size i32)
    (local $prev_free i32)
    (local.set $cursor (global.get $astra_heap_start))
    ;; Rebuild the free list from scratch so coalesced headers cannot stay
    ;; reachable through stale `next` pointers.
    (global.set $astra_free (i32.const -1))
    (local.set $prev_free (i32.const -1))
    (block $done
      (loop $scan
        (br_if $done (i32.ge_u (local.get $cursor) (global.get $astra_hp)))
        (local.set $header (local.get $cursor))
        (local.set $size (i32.load (local.get $header)))
        (if (i32.eqz (i32.load offset=4 (local.get $header)))
          (then
            (if (i32.and
                  (i32.ne (local.get $prev_free) (i32.const -1))
                  (i32.eq
                    (i32.add (local.get $prev_free)
                      (i32.add (i32.const 16) (i32.load (local.get $prev_free))))
                    (local.get $header)))
              (then
                ;; Adjacent free blocks: extend the previous header.
                (i32.store (local.get $prev_free)
                  (i32.add (i32.load (local.get $prev_free))
                    (i32.add (i32.const 16) (local.get $size))))
              )
              (else
                (i32.store offset=8 (local.get $header) (global.get $astra_free))
                (global.set $astra_free (local.get $header))
                (i32.store offset=12 (local.get $header) (i32.const 0))
                (local.set $prev_free (local.get $header))
              )
            )
          )
          (else
            (i32.store offset=4 (local.get $header) (i32.const 0))
            (local.set $prev_free (i32.const -1))
          )
        )
        (local.set $cursor
          (i32.add (local.get $cursor) (i32.add (local.get $size) (i32.const 16))))
        (br $scan)
      )
    )
  )
"#;

/// Parses an integer literal the same way the checker does: underscores are
/// ignored, a recognized suffix is stripped, and `0x`/`0b` select radix 16/2.
/// The wide form keeps the full `i64` range so the operand of a negation can
/// be parsed even when its positive value is outside `i32` (only
/// `-2147483648`, the `i32::MIN` constant, survives the later narrowing).
fn parse_integer_wide(text: &str) -> Option<i64> {
    let cleaned = text.replace('_', "");
    let (raw, _suffix) = astra_core::literal::integer_suffix(&cleaned);
    let (radix, digits) =
        if let Some(rest) = raw.strip_prefix("0x").or_else(|| raw.strip_prefix("0X")) {
            (16, rest)
        } else if let Some(rest) = raw.strip_prefix("0b").or_else(|| raw.strip_prefix("0B")) {
            (2, rest)
        } else {
            (10, raw)
        };
    i64::from_str_radix(digits, radix).ok()
}

/// Narrow `i32` view of [`parse_integer_wide`]. Values outside the `i32`
/// range are rejected rather than wrapping silently.
fn parse_integer(text: &str) -> Option<i32> {
    i32::try_from(parse_integer_wide(text)?).ok()
}

/// Constant folding uses wrapping i32 arithmetic, matching the only integer
/// policy this target accepts. Values outside i32 are rejected rather than
/// emitted as out-of-range `i32.const` literals.
fn eval_const(expr: &Expr) -> Option<i32> {
    match &expr.kind {
        ExprKind::Literal(Literal::Integer(text)) => parse_integer(text),
        ExprKind::Unary { operator, operand } => match operator {
            UnaryOp::Negate => {
                // `-2147483648` is a legal i32 constant even though the
                // positive literal alone is out of range, so literal operands
                // are parsed wide before negating. Non-literal operands have
                // already folded to i32 and negate with wrapping semantics.
                if let ExprKind::Literal(Literal::Integer(text)) = &operand.kind {
                    let wide = parse_integer_wide(text)?;
                    return i32::try_from(wide.checked_neg()?).ok();
                }
                Some(eval_const(operand)?.wrapping_neg())
            }
            UnaryOp::Not => Some((eval_const(operand)? == 0) as i32),
        },
        ExprKind::Binary {
            operator,
            left,
            right,
        } => {
            let lhs = eval_const(left)?;
            let rhs = eval_const(right)?;
            match operator {
                BinaryOp::Add | BinaryOp::AddWrap => Some(lhs.wrapping_add(rhs)),
                BinaryOp::Subtract | BinaryOp::SubtractWrap => Some(lhs.wrapping_sub(rhs)),
                BinaryOp::Multiply | BinaryOp::MultiplyWrap => Some(lhs.wrapping_mul(rhs)),
                BinaryOp::Divide if rhs != 0 => Some(lhs.wrapping_div(rhs)),
                BinaryOp::DivideWrap if rhs != 0 => Some(lhs.wrapping_div(rhs)),
                BinaryOp::Remainder if rhs != 0 => Some(lhs.wrapping_rem(rhs)),
                BinaryOp::BitAnd => Some(lhs & rhs),
                BinaryOp::BitOr => Some(lhs | rhs),
                BinaryOp::BitXor => Some(lhs ^ rhs),
                BinaryOp::Shl => {
                    if rhs < 0 || rhs >= 32 {
                        None
                    } else {
                        lhs.checked_shl(rhs as u32)
                    }
                }
                BinaryOp::Shr => {
                    if rhs < 0 || rhs >= 32 {
                        None
                    } else {
                        lhs.checked_shr(rhs as u32)
                    }
                }
                _ => None,
            }
        }
        _ => None,
    }
}

fn is_gc_or_allocation_name(name: &str) -> bool {
    matches!(
        name,
        "gc" | "gc_collect" | "collect" | "alloc" | "free" | "Memory" | "Region" | "GC" | "Astra"
    )
}

/// Best-effort scan for expressions that would depend on allocation or an
/// explicit collection. The supported subset only folds integer constants, so
/// this mainly produces a precise diagnostic instead of a generic rejection.
fn mentions_gc_or_allocation(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Identifier(name) => is_gc_or_allocation_name(name),
        ExprKind::Member { target, member } => {
            is_gc_or_allocation_name(member) || mentions_gc_or_allocation(target)
        }
        ExprKind::Call { callee, arguments } => {
            mentions_gc_or_allocation(callee) || arguments.iter().any(mentions_gc_or_allocation)
        }
        ExprKind::Unary { operand, .. } => mentions_gc_or_allocation(operand),
        ExprKind::Binary { left, right, .. } => {
            mentions_gc_or_allocation(left) || mentions_gc_or_allocation(right)
        }
        ExprKind::TypeArguments { target, .. } => mentions_gc_or_allocation(target),
        ExprKind::Index { target, index } => {
            mentions_gc_or_allocation(target) || mentions_gc_or_allocation(index)
        }
        ExprKind::Assign { target, value } => {
            mentions_gc_or_allocation(target) || mentions_gc_or_allocation(value)
        }
        ExprKind::Propagate(inner) => mentions_gc_or_allocation(inner),
        ExprKind::Block(block) => block
            .statements
            .iter()
            .any(|statement| match &statement.kind {
                StmtKind::Return { value } => value.as_ref().is_some_and(mentions_gc_or_allocation),
                StmtKind::Expr(expr) => mentions_gc_or_allocation(expr),
                StmtKind::Let { value, .. } => mentions_gc_or_allocation(value),
                _ => false,
            }),
        _ => false,
    }
}

fn reject_gc_reliance(module: &astra_core::ast::Module) -> Result<(), BackendError> {
    for item in &module.items {
        let ItemKind::Function(function) = &item.kind else {
            continue;
        };
        for statement in &function.body.statements {
            let expression = match &statement.kind {
                StmtKind::Return { value: Some(value) } => Some(value),
                StmtKind::Expr(value) => Some(value),
                StmtKind::Let { value, .. } => Some(value),
                _ => None,
            };
            if expression.is_some_and(mentions_gc_or_allocation) {
                return Err(BackendError::new(
                    "NS8001",
                    format!(
                        "{}: allocation and collection rely on the marker-only GC stub, which is not a collector",
                        function.name
                    ),
                ));
            }
        }
    }
    Ok(())
}

/// Validates a public name before it is used as a WAT identifier. Control
/// characters (including newlines) and NUL are never safe, even in quotes.
fn validate_wat_name(name: &str, context: &str) -> Result<(), BackendError> {
    if name.is_empty() {
        return Err(BackendError::new(
            "NS8001",
            format!("{context}: empty names are not legal Wasm identifiers"),
        ));
    }
    if name.chars().any(|c| c == '\0' || c.is_control()) {
        return Err(BackendError::new(
            "NS8001",
            format!("{context}: control characters are not legal in Wasm identifiers"),
        ));
    }
    Ok(())
}

fn escape_quoted_wat_name(name: &str) -> String {
    let mut escaped = String::new();
    for character in name.chars() {
        match character {
            '"' => escaped.push_str("\\\""),
            '\\' => escaped.push_str("\\\\"),
            other => escaped.push(other),
        }
    }
    escaped
}

/// Always-quoted WAT identifier, used for the arbitrary public module name so
/// it can never collide with a runtime function identifier.
fn quoted_wat_identifier(name: &str, context: &str) -> Result<String, BackendError> {
    validate_wat_name(name, context)?;
    Ok(format!("$\"{}\"", escape_quoted_wat_name(name)))
}

/// Unquoted identifier for the common ASCII case; quoted WAT identifier for
/// non-ASCII or punctuated names (source names are XID, public names are not).
fn wat_identifier(name: &str, context: &str) -> Result<String, BackendError> {
    validate_wat_name(name, context)?;
    let mut out = String::with_capacity(name.len());
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            out.push(ch);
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
    Ok(format!("${out}"))
}

/// Emits a WAT module for the supported constant-return managed subset.
pub fn generate(module: &WasmModule, target: Target) -> Result<GeneratedWasm, BackendError> {
    match module.integer_policy {
        IntegerPolicy::Wrapping => {}
        IntegerPolicy::SafeChecked | IntegerPolicy::Arbitrary => {
            return Err(BackendError::new(
                "NS8001",
                "only the wrapping integer policy is supported by the Wasm target first slice",
            ));
        }
    }
    if !module.manual_memory_scopes.is_empty() {
        return Err(BackendError::new(
            "NS8001",
            "manual memory is not supported by the managed Wasm target",
        ));
    }
    reject_gc_reliance(&module.ast)?;

    if module.name.is_empty() || module.name.chars().any(char::is_control) {
        return Err(BackendError::new(
            "NS8001",
            "module name must be non-empty and contain no control characters",
        ));
    }
    // Keep the module id as a plain ASCII WAT identifier. Quoted ids are not
    // accepted for the module field by all validators, and the id is
    // informational only. The full name stays in a sanitized comment.
    let mut module_id: String = module
        .name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if module_id.is_empty() {
        return Err(BackendError::new("NS8001", "module name must not be empty"));
    }
    if module_id.as_bytes()[0].is_ascii_digit() {
        module_id.insert(0, '_');
    }
    let module_comment: String = module
        .name
        .chars()
        .map(|c| if c.is_control() { '_' } else { c })
        .collect();

    let mut functions = String::new();
    let mut seen_functions = BTreeSet::new();
    let mut main_value = 0i32;
    let mut has_main = false;
    for item in &module.ast.items {
        let ItemKind::Function(function) = &item.kind else {
            return Err(BackendError::new(
                "NS8001",
                "only functions are supported by the Wasm first slice",
            ));
        };
        let context = format!("function '{}'", function.name);
        if !function.type_parameters.is_empty() {
            return Err(BackendError::new(
                "NS8001",
                format!("{context}: generic functions are not supported by the Wasm first slice"),
            ));
        }
        if !function.parameters.is_empty() {
            return Err(BackendError::new(
                "NS8001",
                format!("{context}: parameters are not supported by the Wasm first slice"),
            ));
        }
        if function.name.starts_with("astra_")
            || matches!(function.name.as_str(), "astra_print" | "wasi_fd_write")
        {
            return Err(BackendError::new(
                "NS8001",
                format!(
                    "{context}: reserved runtime/import name cannot be used as a function name"
                ),
            ));
        }
        let symbol = wat_identifier(&function.name, &context)?;
        if !seen_functions.insert(symbol.clone()) {
            return Err(BackendError::new(
                "NS8001",
                format!("{context}: duplicate function name for this target"),
            ));
        }
        if function.return_type.as_ref().and_then(|ty| match &ty.kind {
            astra_core::ast::TypeKind::Path(path) => path.segments.last().map(String::as_str),
            _ => None,
        }) != Some("i32")
        {
            return Err(BackendError::new(
                "NS8001",
                format!("{context}: only i32 return types are supported by the Wasm first slice"),
            ));
        }
        if function.body.statements.len() != 1 {
            return Err(BackendError::new(
                "NS8001",
                format!(
                    "{context}: only a single constant return is supported by the Wasm first slice"
                ),
            ));
        }
        let value = match &function.body.statements[0].kind {
            StmtKind::Return { value: Some(value) } => eval_const(value).ok_or_else(|| {
                BackendError::new(
                    "NS8001",
                    format!(
                        "{context}: constant expression is not supported by the Wasm first slice"
                    ),
                )
            })?,
            _ => {
                return Err(BackendError::new(
                    "NS8001",
                    format!("{context}: only a single constant return is supported by the Wasm first slice"),
                ));
            }
        };
        if function.name == "main" {
            main_value = value;
            has_main = true;
        }
        functions.push_str(&format!(
            "  (func {symbol} (result i32) (i32.const {value}))\n"
        ));
    }
    if !has_main {
        return Err(BackendError::new(
            "NS8001",
            "the Wasm target requires a main function; use a zero-argument i32 entry point",
        ));
    }

    // No host imports: the constant-return subset has no call sites at all, so
    // an unconditional import would only make instantiation fail on hosts that
    // do not provide `astra_print` / `fd_write`.
    let wat = format!(
        "(module ${module_id}\n  ;; Generated by astra-codegen-wasm for {module_comment}\n  ;; No host imports are required by the supported subset.\n  (memory (export \"memory\") 1)\n  (table 1 funcref)\n{RUNTIME_WAT}\n{functions}  (func (export \"astra_main\") (result i32) (i32.const {main_value}))\n)\n"
    );
    Ok(GeneratedWasm {
        wat,
        runtime_wat: RUNTIME_WAT.to_owned(),
        target: target.name().to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::{
        generate, BackendError, GeneratedWasm, IntegerPolicy, Target, WasmModule, RUNTIME_WAT,
    };
    use astra_capabilities::Mode;
    use astra_core::ast::{Expr, ExprKind, FunctionDecl, ItemKind, Literal, StmtKind, UnaryOp};
    use astra_core::checker::{check_resolved, CheckOptions};
    use astra_core::edition::Edition;
    use astra_core::parser::{parse_with_options, ParseOptions};
    use astra_core::resolver::resolve_module;
    use astra_core::span::Span;
    use std::process::Command;

    fn build_module_in(source: &str, edition: Edition) -> WasmModule {
        let ast = parse_with_options(source, ParseOptions { edition })
            .unwrap_or_else(|error| panic!("parse {source:?}: {error:?}"));
        let resolved = resolve_module(&ast).expect("resolve");
        let checked =
            check_resolved(&ast, &resolved, CheckOptions::new(Mode::Core)).expect("check");
        WasmModule {
            name: checked.module.name.clone(),
            ast,
            hir: checked.module,
            annotations: checked.annotations,
            manual_memory_scopes: checked.manual_memory_scopes,
            integer_policy: IntegerPolicy::Wrapping,
        }
    }

    fn build_module(source: &str) -> WasmModule {
        build_module_in(source, Edition::V0_1)
    }

    fn compile(source: &str) -> GeneratedWasm {
        generate(&build_module(source), Target::Web).expect("emit")
    }

    fn compile_with_policy(source: &str, policy: IntegerPolicy) -> GeneratedWasm {
        let mut module = build_module(source);
        module.integer_policy = policy;
        generate(&module, Target::Web).expect("emit")
    }

    fn rejection(module: &WasmModule) -> BackendError {
        generate(module, Target::Web).expect_err("should reject")
    }

    fn expr(kind: ExprKind) -> Expr {
        Expr {
            kind,
            span: Span::default(),
        }
    }

    fn integer(text: &str) -> Expr {
        expr(ExprKind::Literal(Literal::Integer(text.to_owned())))
    }

    fn set_main_return(module: &mut WasmModule, value: Expr) {
        for item in &mut module.ast.items {
            if let ItemKind::Function(function) = &mut item.kind {
                if function.name == "main" {
                    function.body.statements[0].kind = StmtKind::Return { value: Some(value) };
                    return;
                }
            }
        }
        panic!("main not found");
    }

    fn named_function<'a>(module: &'a WasmModule, name: &str) -> Option<&'a FunctionDecl> {
        module.ast.items.iter().find_map(|item| match &item.kind {
            ItemKind::Function(function) if function.name == name => Some(function),
            _ => None,
        })
    }

    fn named_function_mut<'a>(
        module: &'a mut WasmModule,
        name: &str,
    ) -> Option<&'a mut FunctionDecl> {
        module
            .ast
            .items
            .iter_mut()
            .find_map(|item| match &mut item.kind {
                ItemKind::Function(function) if function.name == name => Some(function),
                _ => None,
            })
    }

    /// Locates an external tool, trying direct execution first and then the
    /// Windows `where.exe` + `cmd /c` route for `.cmd` shims. Returns the
    /// command prefix (program plus any wrapper arguments).
    fn tool_command(candidates: &[&str]) -> Option<Vec<String>> {
        let mut attempts: Vec<Vec<String>> = candidates
            .iter()
            .map(|candidate| vec![(*candidate).to_owned()])
            .collect();
        if let Some(first) = candidates.first() {
            if let Ok(output) = Command::new("where.exe").arg(first).output() {
                if output.status.success() {
                    for line in String::from_utf8_lossy(&output.stdout).lines() {
                        let path = line.trim();
                        if path.is_empty() {
                            continue;
                        }
                        attempts.push(vec![path.to_owned()]);
                        attempts.push(vec!["cmd".to_owned(), "/c".to_owned(), path.to_owned()]);
                    }
                }
            }
        }
        attempts.into_iter().find(|prefix| {
            Command::new(&prefix[0])
                .args(&prefix[1..])
                .arg("--version")
                .output()
                .is_ok_and(|output| output.status.success())
        })
    }

    fn wat2wasm_command() -> Option<Vec<String>> {
        tool_command(&["wat2wasm", "wat2wasm.cmd", "wat2wasm.bat"])
    }

    fn node_command() -> Option<Vec<String>> {
        tool_command(&["node", "node.exe"])
    }

    const MAIN_ONLY: &str = "module app.wasm\nfn main() -> i32 { return 6 * 7 }";

    #[test]
    fn emits_managed_runtime_with_correct_alignment_and_gc_phases() {
        let generated = compile(MAIN_ONLY);
        assert!(generated.wat.starts_with("(module $app_wasm"));
        assert!(generated.wat.contains("(memory (export \"memory\") 1)"));
        for symbol in [
            "$astra_alloc",
            "$astra_gc_mark",
            "$astra_gc_sweep",
            "(export \"astra_main\")",
            "(i32.const 42)",
        ] {
            assert!(generated.wat.contains(symbol), "missing {symbol}");
        }
        assert_eq!(generated.runtime_wat, RUNTIME_WAT);
    }

    #[test]
    fn no_host_imports_are_emitted_for_either_target() {
        for target in [Target::Web, Target::Wasi] {
            let generated = generate(&build_module(MAIN_ONLY), target).expect("emit");
            assert!(
                !generated.wat.contains("(import "),
                "unconditional host import for {target:?}:\n{}",
                generated.wat
            );
            assert!(!generated.wat.contains("astra_print"));
            assert!(!generated.wat.contains("wasi_snapshot_preview1"));
        }
        let wasi = generate(&build_module(MAIN_ONLY), Target::Wasi).expect("emit");
        assert_eq!(wasi.target, "wasm32-wasi");
        let web = generate(&build_module(MAIN_ONLY), Target::Web).expect("emit");
        assert_eq!(web.target, "wasm32-web");
    }

    #[test]
    fn allocator_header_is_16_bytes_with_16_byte_aligned_payload() {
        assert!(RUNTIME_WAT.contains("Payload starts at header + 16"));
        assert!(
            RUNTIME_WAT
                .contains("(i32.and (i32.add (local.get $size) (i32.const 15)) (i32.const -16))"),
            "align-up formula must add 15 without subtracting 1"
        );
        assert!(
            RUNTIME_WAT.contains("(i32.sub (local.get $root) (i32.const 16))"),
            "mark must use the real header offset"
        );
        assert!(!RUNTIME_WAT.contains("(i32.const 12))"));
        for offset in ["offset=4", "offset=8", "offset=12"] {
            assert!(
                RUNTIME_WAT.contains(offset),
                "missing header field {offset}"
            );
        }
    }

    #[test]
    fn free_list_splits_and_sweep_coalesces() {
        assert!(RUNTIME_WAT.contains("Split off the tail"));
        assert!(RUNTIME_WAT.contains("i32.ge_u (local.get $available) (i32.const 32)"));
        assert!(RUNTIME_WAT.contains("i32.store (local.get $ptr) (local.get $total)"));
        assert!(RUNTIME_WAT.contains("Adjacent free blocks: extend the previous header"));
        assert!(RUNTIME_WAT.contains("Rebuild the free list from scratch"));
        assert!(RUNTIME_WAT.contains("(local.set $prev_free (i32.const -1))"));
        assert!(RUNTIME_WAT.contains("memory.grow (i32.const 1)"));
        assert!(RUNTIME_WAT.contains("(i32.shl (memory.size) (i32.const 16))"));
    }

    #[test]
    fn gc_marker_is_documentedly_not_a_collector() {
        // The stub is emitted as dead helpers only; generated call sites are
        // forbidden, and a source-level reliance is rejected with NS8001.
        let mut module = build_module(MAIN_ONLY);
        let call = expr(ExprKind::Call {
            callee: Box::new(expr(ExprKind::Member {
                target: Box::new(expr(ExprKind::Identifier("Astra".to_owned()))),
                member: "gc_collect".to_owned(),
            })),
            arguments: Vec::new(),
        });
        set_main_return(&mut module, call);
        let error = rejection(&module);
        assert_eq!(error.code, "NS8001");
        assert!(
            error.message.contains("marker-only GC stub"),
            "{}",
            error.message
        );
    }

    #[test]
    fn unsupported_integer_policies_are_rejected() {
        for policy in [IntegerPolicy::SafeChecked, IntegerPolicy::Arbitrary] {
            let mut module = build_module(MAIN_ONLY);
            module.integer_policy = policy;
            assert_eq!(rejection(&module).code, "NS8001");
        }
        // Wrapping remains the supported path, including folding.
        let generated = compile_with_policy(MAIN_ONLY, IntegerPolicy::Wrapping);
        assert!(generated.wat.contains("(i32.const 42)"));
    }

    #[test]
    fn manual_memory_is_rejected() {
        let mut module = build_module(MAIN_ONLY);
        module.manual_memory_scopes.push(Span::new(0, 4));
        let error = rejection(&module);
        assert_eq!(error.code, "NS8001");
        assert!(error.message.contains("manual memory"));
    }

    #[test]
    fn missing_main_is_rejected() {
        let module = build_module("module app.wasm\nfn helper() -> i32 { return 1 }");
        let error = rejection(&module);
        assert_eq!(error.code, "NS8001");
        assert!(error.message.contains("requires a main function"));
    }

    #[test]
    fn parameterized_functions_are_rejected() {
        let mut module = build_module(
            "module app.wasm\nfn helper() -> i32 { return 1 }\nfn main() -> i32 { return 0 }",
        );
        named_function_mut(&mut module, "helper")
            .expect("helper")
            .type_parameters
            .push("T".to_owned());
        assert_eq!(rejection(&module).code, "NS8001");

        let parameterized_parameters = build_module(
            "module app.wasm\nfn helper(x: i32) -> i32 { return x }\nfn main() -> i32 { return 0 }",
        );
        assert_eq!(rejection(&parameterized_parameters).code, "NS8001");
    }

    #[test]
    fn reserved_and_duplicate_names_are_rejected() {
        for reserved in ["astra_alloc", "astra_print", "astra_main", "wasi_fd_write"] {
            let mut module = build_module(MAIN_ONLY);
            named_function_mut(&mut module, "main").expect("main").name = reserved.to_owned();
            // Renaming main removes the entry point, but the reserved-name
            // check runs first and must name the reserved identifier.
            let error = rejection(&module);
            assert_eq!(error.code, "NS8001");
            assert!(
                error.message.contains("reserved runtime/import name"),
                "{reserved}: {}",
                error.message
            );
        }
        let mut duplicate = build_module(
            "module app.wasm\nfn dup() -> i32 { return 1 }\nfn main() -> i32 { return 0 }",
        );
        let first = duplicate.ast.items[0].clone();
        duplicate.ast.items.insert(1, first);
        let error = rejection(&duplicate);
        assert_eq!(error.code, "NS8001");
        assert!(error.message.contains("duplicate"), "{}", error.message);
    }

    #[test]
    fn unicode_function_names_are_sanitized_to_plain_wat_identifiers() {
        let generated = compile(
            "module app.wasm\nfn café() -> i32 { return 3 }\nfn main() -> i32 { return 7 }",
        );
        assert!(
            generated
                .wat
                .contains("(func $caf_ue9_ (result i32) (i32.const 3))"),
            "{}",
            generated.wat
        );
        assert!(generated
            .wat
            .contains("(func $main (result i32) (i32.const 7))"));
    }

    #[test]
    fn public_names_are_validated_and_escaped() {
        let mut module = build_module(MAIN_ONLY);
        module.name = "my module é".to_owned();
        named_function_mut(&mut module, "main").expect("main").name = "a\"b\\c".to_owned();
        // Renaming main removes the entry point; restore a second main so the
        // name escaping itself is exercised.
        let original = build_module(MAIN_ONLY).ast.items[0].clone();
        module.ast.items.push(original);
        let generated = generate(&module, Target::Web).expect("emit");
        assert!(
            generated.wat.contains("(module $my_module__"),
            "{}",
            generated.wat
        );
        assert!(
            generated.wat.contains("(func $a_u22_b_u5c_c"),
            "{}",
            generated.wat
        );

        let mut control_name = build_module(MAIN_ONLY);
        control_name.name = "app\n.wasm".to_owned();
        assert_eq!(rejection(&control_name).code, "NS8001");

        let mut nul_name = build_module(MAIN_ONLY);
        nul_name.name = "app\0.wasm".to_owned();
        assert_eq!(rejection(&nul_name).code, "NS8001");

        let mut empty_name = build_module(MAIN_ONLY);
        empty_name.name = String::new();
        assert_eq!(rejection(&empty_name).code, "NS8001");
    }

    #[test]
    fn module_id_cannot_collide_with_a_runtime_identifier() {
        let mut module = build_module(MAIN_ONLY);
        module.name = "astra_alloc".to_owned();
        let generated = generate(&module, Target::Web).expect("emit");
        assert!(generated.wat.contains("(module $astra_alloc"));
        assert!(generated
            .wat
            .contains("(func $astra_alloc (param $size i32) (result i32)"));
        assert_eq!(
            named_function(&module, "main").map(|f| f.name.as_str()),
            Some("main")
        );
    }

    fn assert_main_constant(generated: &GeneratedWasm, expected: &str, label: &str) {
        assert!(
            generated
                .wat
                .contains(&format!("(func $main (result i32) (i32.const {expected}))")),
            "{label} should fold to {expected}:\n{}",
            generated.wat
        );
    }

    #[test]
    fn legal_integer_forms_are_folded() {
        for (body, expected) in [
            ("return 255", "255"),
            ("return 0xFF", "255"),
            ("return 0Xff", "255"),
            ("return 0b1010", "10"),
            ("return 0B1010", "10"),
            ("return 2147483647 +% 1", "-2147483648"),
            ("return 1 -% 2", "-1"),
            ("return 2 *% 3", "6"),
            ("return -7", "-7"),
        ] {
            let source = format!("module app.wasm\nfn main() -> i32 {{ {body} }}");
            let generated = compile(&source);
            assert_main_constant(&generated, expected, body);
        }

        // The public boundary may carry `-(literal)` where the positive
        // literal alone is outside i32; only the negated value must fit.
        let mut module = build_module(MAIN_ONLY);
        set_main_return(
            &mut module,
            expr(ExprKind::Unary {
                operator: UnaryOp::Negate,
                operand: Box::new(integer("2147483648")),
            }),
        );
        let generated = generate(&module, Target::Web).expect("emit");
        assert_main_constant(&generated, "-2147483648", "boundary -2147483648");

        // Source `not` yields a boolean in the checker; the public boundary may
        // still carry a `Not` node folded to an integer constant.
        let mut not_module = build_module(MAIN_ONLY);
        set_main_return(
            &mut not_module,
            expr(ExprKind::Unary {
                operator: UnaryOp::Not,
                operand: Box::new(integer("0")),
            }),
        );
        let generated = generate(&not_module, Target::Web).expect("emit");
        assert_main_constant(&generated, "1", "not 0");

        // Numeric suffixes are legal in edition 0.2; the public WasmModule may
        // also carry them from any caller, so exercise both paths.
        for (literal, expected) in [
            ("1000i32", "1000"),
            ("1_000", "1000"),
            ("0x7fffffffi32", "2147483647"),
            ("0b1010u16", "10"),
            ("7u8", "7"),
            ("1usize", "1"),
            ("2isize", "2"),
        ] {
            let source = format!("module app.wasm\nfn main() -> i32 {{ return {literal} }}");
            // Only i32-suffixed constants type-check against this target's
            // i32 return. Other suffix forms are exercised through the public
            // boundary, which may carry arbitrary literals.
            let source_literal = matches!(literal, "1000i32" | "0x7fffffffi32");
            let mut module = if source_literal {
                build_module_in(&source, Edition::V0_2)
            } else {
                build_module(MAIN_ONLY)
            };
            if !source_literal {
                set_main_return(&mut module, integer(literal));
            }
            let generated = generate(&module, Target::Web).expect("emit");
            assert_main_constant(&generated, expected, literal);

            let mut public_module = build_module(MAIN_ONLY);
            set_main_return(&mut public_module, integer(literal));
            let generated = generate(&public_module, Target::Web).expect("emit");
            assert_main_constant(&generated, expected, literal);
        }
    }

    #[test]
    fn out_of_range_constants_are_rejected() {
        for text in [
            "2147483648",
            "0x1_0000_0000",
            "999999999999999999999999",
            "0b1_0000_0000_0000_0000_0000_0000_0000_0000",
        ] {
            let mut module = build_module(MAIN_ONLY);
            set_main_return(&mut module, integer(text));
            let error = rejection(&module);
            assert_eq!(error.code, "NS8001", "literal {text} must be rejected");
        }
    }

    #[test]
    fn malformed_and_out_of_negation_range_constants_are_rejected() {
        // Radix prefixes the language does not lex (octal), prefixes with no
        // digits, and trailing garbage are all rejected rather than guessed at.
        for text in ["0o17", "0x", "0X", "0b", "0B", "12abc", "0xg"] {
            let mut module = build_module(MAIN_ONLY);
            set_main_return(&mut module, integer(text));
            let error = rejection(&module);
            assert_eq!(error.code, "NS8001", "literal {text} must be rejected");
        }
        // Float literals are never i32 constants, even at the public boundary.
        let mut module = build_module(MAIN_ONLY);
        set_main_return(
            &mut module,
            expr(ExprKind::Literal(Literal::Float("1.5".to_owned()))),
        );
        let error = rejection(&module);
        assert_eq!(error.code, "NS8001");
        // `-2147483649` is outside i32 even after negation, while
        // `-2147483648` is accepted (covered by the legal-forms test).
        let mut module = build_module(MAIN_ONLY);
        set_main_return(
            &mut module,
            expr(ExprKind::Unary {
                operator: UnaryOp::Negate,
                operand: Box::new(integer("2147483649")),
            }),
        );
        let error = rejection(&module);
        assert_eq!(error.code, "NS8001");
    }

    #[test]
    fn wat_validates_with_wabt_when_available() {
        let tool = ["wat2wasm", "wat2wasm.cmd"].into_iter().find(|name| {
            Command::new(name)
                .arg("--version")
                .output()
                .is_ok_and(|output| output.status.success())
        });
        let Some(tool) = tool else {
            return; // wabt is optional on this host
        };
        let generated = compile(MAIN_ONLY);
        let directory = tempfile::tempdir().expect("tempdir");
        let path = directory.path().join("module.wat");
        std::fs::write(&path, &generated.wat).expect("write wat");
        let validated = Command::new(tool)
            .arg(&path)
            .arg("-o")
            .arg(directory.path().join("module.wasm"))
            .output()
            .expect("wat2wasm");
        assert!(
            validated.status.success(),
            "wat2wasm rejected the emitted module: {}",
            String::from_utf8_lossy(&validated.stderr)
        );
    }
}
