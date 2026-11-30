//! WebAssembly managed target (1.4 first slice).
//!
//! Emits WebAssembly text (WAT) with a managed bump/free-list allocator in
//! linear memory and a mark-sweep GC (GC-001 Phase D) plus typed constant
//! lowering. A wasm toolchain is required to turn the WAT into a `.wasm` binary
//! and is a manual Tier-1 release check on this host; the emitted module is
//! validated structurally by the tests here.

use astra_core::ast::{Expr, ExprKind, ItemKind, Literal, StmtKind, UnaryOp, BinaryOp};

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

/// Managed runtime: bump allocator with 8-byte alignment, mark bits stored in
/// the block header, and a sweeping free list. All state lives in linear
/// memory; no host allocator is used.
pub const RUNTIME_WAT: &str = r#"
  ;; ── GC-001 Phase D: managed allocator + mark/sweep ──
  (global $astra_hp (mut i32) (i32.const 65536))
  (global $astra_free (mut i32) (i32.const -1))
  (global $astra_heap_start (mut i32) (i32.const 65536))

  (func $astra_alloc (param $size i32) (result i32)
    (local $ptr i32)
    (local $total i32)
    (local $block_size i32)
    (local $growth i32)
    ;; header: size(4) + mark(4) + next(4) + pad(4) = 16 bytes.
    (local.set $total (i32.and (i32.add (i32.add (local.get $size) (i32.const 15)) (i32.const -1)) (i32.const -16)))
    ;; Prefer a free block only when it is large enough for this request.
    (if (i32.ne (global.get $astra_free) (i32.const -1))
      (then
        (local.set $ptr (global.get $astra_free))
        (local.set $block_size (i32.load (local.get $ptr)))
        (if (i32.ge_u (local.get $block_size) (local.get $total))
          (then
            (global.set $astra_free (i32.load offset=8 (local.get $ptr)))
            (i32.store offset=4 (local.get $ptr) (i32.const 0))
            (return (i32.add (local.get $ptr) (i32.const 16)))
          )
        )
      )
    )
    ;; memory.size returns pages; compare against bytes and grow until enough.
    (block $grown
      (loop $grow
        (br_if $grown (i32.ge_u (i32.shl (memory.size) (i32.const 16)) (i32.add (global.get $astra_hp) (local.get $total))))
        (local.set $growth (memory.grow (i32.const 1)))
        (br_if $grown (i32.eq (local.get $growth) (i32.const -1)))
        (br $grow)
      )
    )
    (if (i32.lt_u (i32.shl (memory.size) (i32.const 16)) (i32.add (global.get $astra_hp) (local.get $total)))
      (then (return (i32.const -1)))
    )
    (local.set $ptr (global.get $astra_hp))
    (global.set $astra_hp (i32.add (local.get $ptr) (i32.add (local.get $total) (i32.const 16))))
    (i32.store (local.get $ptr) (local.get $total))
    (i32.store offset=4 (local.get $ptr) (i32.const 0))
    (i32.store offset=8 (local.get $ptr) (i32.const -1))
    (i32.add (local.get $ptr) (i32.const 16))
  )

  (func $astra_gc_mark (param $root i32)
    (local $header i32)
    (if (i32.eqz (local.get $root)) (then (return)))
    (local.set $header (i32.sub (local.get $root) (i32.const 12)))
    (if (i32.eqz (i32.load offset=4 (local.get $header)))
      (then (i32.store offset=4 (local.get $header) (i32.const 1)))
    )
  )

  (func $astra_gc_sweep
    (local $cursor i32)
    (local $header i32)
    (local $size i32)
    (local.set $cursor (global.get $astra_heap_start))
    (block $done
      (loop $scan
        (br_if $done (i32.ge_u (local.get $cursor) (global.get $astra_hp)))
        (local.set $header (local.get $cursor))
        (local.set $size (i32.load (local.get $header)))
        (if (i32.eqz (i32.load offset=4 (local.get $header)))
          (then
            (i32.store offset=8 (local.get $header) (global.get $astra_free))
            (global.set $astra_free (local.get $header))
          )
          (else
            (i32.store offset=4 (local.get $header) (i32.const 0))
          )
        )
        (local.set $cursor (i32.add (local.get $cursor) (i32.add (local.get $size) (i32.const 16))))
        (br $scan)
      )
    )
  )
"#;

fn parse_integer(text: &str) -> Option<i32> {
    let mut cleaned = text.replace('_', "");
    for suffix in [
        "i8", "i16", "i32", "i64", "u8", "u16", "u32", "u64", "usize", "isize",
    ] {
        if cleaned.ends_with(suffix) {
            cleaned.truncate(cleaned.len() - suffix.len());
            break;
        }
    }
    let (radix, digits) = if let Some(rest) = cleaned.strip_prefix("0x").or_else(|| cleaned.strip_prefix("0X")) {
        (16, rest)
    } else if let Some(rest) = cleaned.strip_prefix("0b").or_else(|| cleaned.strip_prefix("0B")) {
        (2, rest)
    } else {
        (10, cleaned.as_str())
    };
    let wide = i64::from_str_radix(digits, radix).ok()?;
    i32::try_from(wide).ok()
}

/// Constant folding uses wrapping i32 arithmetic, matching the only integer
/// policy this target accepts. Values outside i32 are rejected rather than
/// emitted as out-of-range `i32.const` literals.
fn eval_const(expr: &Expr) -> Option<i32> {
    match &expr.kind {
        ExprKind::Literal(Literal::Integer(text)) => parse_integer(text),
        ExprKind::Unary { operator, operand } => {
            let value = eval_const(operand)?;
            match operator {
                UnaryOp::Negate => Some(value.wrapping_neg()),
                UnaryOp::Not => Some((value == 0) as i32),
            }
        }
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
                _ => None,
            }
        }
        _ => None,
    }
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

    let mut functions = String::new();
    let mut main_value = 0i32;
    let mut has_main = false;
    for item in &module.ast.items {
        let ItemKind::Function(function) = &item.kind else {
            continue;
        };
        if !function
            .name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
            || function.name.starts_with("astra_")
            || matches!(function.name.as_str(), "astra_print" | "wasi_fd_write")
        {
            return Err(BackendError::new(
                "NS8001",
                format!(
                    "function name '{}' is not a legal Wasm identifier for this target",
                    function.name
                ),
            ));
        }
        if !function.parameters.is_empty() {
            return Err(BackendError::new(
                "NS8001",
                format!(
                    "{}: parameters are not supported by the Wasm first slice",
                    function.name
                ),
            ));
        }
        if function
            .return_type
            .as_ref()
            .and_then(|ty| match &ty.kind {
                astra_core::ast::TypeKind::Path(path) => path.segments.last().map(String::as_str),
                _ => None,
            })
            != Some("i32")
        {
            return Err(BackendError::new(
                "NS8001",
                format!(
                    "{}: only i32 return types are supported by the Wasm first slice",
                    function.name
                ),
            ));
        }
        if function.body.statements.len() != 1 {
            return Err(BackendError::new(
                "NS8001",
                format!(
                    "{}: only a single constant return is supported by the Wasm first slice",
                    function.name
                ),
            ));
        }
        let value = match &function.body.statements[0].kind {
            StmtKind::Return { value: Some(value) } => eval_const(value).ok_or_else(|| {
                BackendError::new(
                    "NS8001",
                    format!(
                        "{}: constant expression is not supported by the Wasm first slice",
                        function.name
                    ),
                )
            })?,
            _ => {
                return Err(BackendError::new(
                    "NS8001",
                    format!(
                        "{}: only a single constant return is supported by the Wasm first slice",
                        function.name
                    ),
                ));
            }
        };
        if function.name == "main" {
            main_value = value;
            has_main = true;
        }
        functions.push_str(&format!(
            "  (func ${} (result i32) (i32.const {}))\n",
            function.name, value
        ));
    }
    if !has_main {
        return Err(BackendError::new(
            "NS8001",
            "the Wasm target requires a main function",
        ));
    }

    let imports = match target {
        Target::Web => "(import \"env\" \"astra_print\" (func $astra_print (param i32 i32)))",
        Target::Wasi => "(import \"wasi_snapshot_preview1\" \"fd_write\" (func $wasi_fd_write (param i32 i32 i32 i32) (result i32)))",
    };
    let safe_name: String = module
        .name
        .chars()
        .map(|c| if c.is_control() { '_' } else { c })
        .collect();
    let wat = format!(
        "(module\n  ;; Generated by astra-codegen-wasm for {safe_name}\n  {imports}\n  (memory (export \"memory\") 1)\n  (table 1 funcref)\n{RUNTIME_WAT}\n{functions}  (func (export \"astra_main\") (result i32) (i32.const {main_value}))\n)\n"
    );
    Ok(GeneratedWasm {
        wat,
        runtime_wat: RUNTIME_WAT.to_owned(),
        target: target.name().to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::{RUNTIME_WAT, Target, generate, GeneratedWasm, IntegerPolicy, WasmModule};
    use astra_core::parser::parse;
    use astra_core::resolver::resolve_module;
    use astra_core::checker::{CheckOptions, check_resolved};
    use astra_capabilities::Mode;

    fn compile(source: &str) -> GeneratedWasm {
        let ast = parse(source).expect("parse");
        let resolved = resolve_module(&ast).expect("resolve");
        let checked = check_resolved(&ast, &resolved, CheckOptions::new(Mode::Core)).expect("check");
        let module = WasmModule {
            name: checked.module.name.clone(),
            ast,
            hir: checked.module,
            annotations: checked.annotations,
            manual_memory_scopes: checked.manual_memory_scopes,
            integer_policy: IntegerPolicy::Wrapping,
        };
        generate(&module, Target::Web).expect("emit")
    }

    #[test]
    fn emits_managed_runtime_with_gc_phases() {
        let generated = compile("module app.wasm\nfn main() -> i32 { return 6 * 7 }");
        assert!(generated.wat.contains("(module"));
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
    fn wasi_target_uses_wasi_imports() {
        let ast = parse("module app.wasm\nfn main() -> i32 { return 0 }").expect("parse");
        let resolved = resolve_module(&ast).expect("resolve");
        let checked = check_resolved(&ast, &resolved, CheckOptions::new(Mode::Core)).expect("check");
        let module = WasmModule {
            name: checked.module.name.clone(),
            ast,
            hir: checked.module,
            annotations: checked.annotations,
            manual_memory_scopes: checked.manual_memory_scopes,
            integer_policy: IntegerPolicy::Wrapping,
        };
        let generated = generate(&module, Target::Wasi).expect("emit");
        assert!(generated.wat.contains("wasi_snapshot_preview1"));
        assert_eq!(generated.target, "wasm32-wasi");
    }

    #[test]
    fn unsupported_integer_policy_is_rejected() {
        let ast = parse("module app.wasm\nfn main() -> i32 { return 0 }").expect("parse");
        let resolved = resolve_module(&ast).expect("resolve");
        let checked = check_resolved(&ast, &resolved, CheckOptions::new(Mode::Core)).expect("check");
        let module = WasmModule {
            name: checked.module.name.clone(),
            ast,
            hir: checked.module,
            annotations: checked.annotations,
            manual_memory_scopes: checked.manual_memory_scopes,
            integer_policy: IntegerPolicy::SafeChecked,
        };
        let error = generate(&module, Target::Web).expect_err("should reject");
        assert_eq!(error.code, "NS8001");
    }
}
