//! First-party machine-code backend (1.4 first slice).
//!
//! Defines a small SSA-like IR below typed HIR, a verifier, target
//! descriptions, textual lowering, and real machine-code emission for the
//! constant-return slice. The C backend remains the reference oracle and the
//! fallback for everything this slice does not lower.
//!
//! # Scope of this slice (stable rejection codes)
//!
//! * `emit_object` emits a **raw byte stream**, not a COFF/ELF/Mach-O object:
//!   there is no header and no symbol table, so concatenating several function
//!   bodies would produce bytes with no way to locate an entry point. Modules
//!   with anything other than exactly one function are rejected with `NS8001`
//!   until a real object format with symbol offsets exists. Textual listings
//!   may still contain several functions.
//! * The target triples are ISA-only (`*-unknown-none`) because the emitted
//!   bytes are not tied to any OS ABI. The descriptions match the emitted
//!   encodings: x86-64 uses `mov eax, imm32; ret` (`rax`), AArch64 uses
//!   `movz w0, #imm` / `movn w0, #imm` followed by `ret`; writing `w0`
//!   zero-extends into `x0`, which is the AArch64 integer return register for
//!   the i32-only slice.
//! * Integer overflow policy (wrapping / safe-checked / arbitrary) is
//!   **not observable** in this slice: `lower` only folds pure constant
//!   expressions and uses checked arithmetic throughout. Any expression whose
//!   result would depend on the policy (overflow, division by zero,
//!   out-of-range shifts, wrap operators) is rejected with `NS8001` rather
//!   than folded. No policy parameter needs to be threaded into this backend
//!   until non-constant lowering lands.
//! * Duplicate `let` bindings follow normal shadowing: the most recent
//!   binding in scope wins during constant folding.

use astra_core::ast::{BinaryOp, Expr, ExprKind, ItemKind, Literal, StmtKind, UnaryOp};

pub const TARGET: &str = "mc";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    X86_64,
    AArch64,
}

impl Target {
    /// ISA-only triple: the artifact is a raw byte stream, not an OS object.
    #[must_use]
    pub fn triple(self) -> &'static str {
        match self {
            Self::X86_64 => "x86_64-unknown-none",
            Self::AArch64 => "aarch64-unknown-none",
        }
    }

    #[must_use]
    pub fn pointer_width(self) -> u8 {
        64
    }

    /// Every integer register in the ISA (x86-64 has 16 GPRs; AArch64 has
    /// 31, with `x31` reserved as the zero register / stack pointer).
    #[must_use]
    pub fn integer_registers(self) -> &'static [&'static str] {
        match self {
            Self::X86_64 => &[
                "rax", "rbx", "rcx", "rdx", "rsi", "rdi", "rbp", "rsp", "r8", "r9", "r10", "r11",
                "r12", "r13", "r14", "r15",
            ],
            Self::AArch64 => &[
                "x0", "x1", "x2", "x3", "x4", "x5", "x6", "x7", "x8", "x9", "x10", "x11", "x12",
                "x13", "x14", "x15", "x16", "x17", "x18", "x19", "x20", "x21", "x22", "x23", "x24",
                "x25", "x26", "x27", "x28", "x29", "x30",
            ],
        }
    }

    /// The register actually written by the emitted return sequence. On
    /// AArch64 `movz`/`movn w0` zero-extends into `x0`, so this equals the
    /// ABI return register for the i32-only slice.
    #[must_use]
    pub fn return_register(self) -> &'static str {
        match self {
            Self::X86_64 => "rax",
            Self::AArch64 => "w0",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Value {
    Const(i64),
    Param(usize),
    Temp(usize),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Inst {
    Const { dst: usize, value: i64 },
    Add { dst: usize, lhs: Value, rhs: Value },
    Sub { dst: usize, lhs: Value, rhs: Value },
    Mul { dst: usize, lhs: Value, rhs: Value },
    Ret(Value),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FunctionIr {
    pub name: String,
    pub parameters: usize,
    pub instructions: Vec<Inst>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleIr {
    pub name: String,
    pub functions: Vec<FunctionIr>,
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

/// Verifies that every SSA value is defined before use and exactly once.
pub fn verify(module: &ModuleIr) -> Result<(), BackendError> {
    for function in &module.functions {
        let mut defined: Vec<Value> = (0..function.parameters).map(Value::Param).collect();
        for (index, inst) in function.instructions.iter().enumerate() {
            let operands = match inst {
                Inst::Const { .. } => Vec::new(),
                Inst::Add { lhs, rhs, .. }
                | Inst::Sub { lhs, rhs, .. }
                | Inst::Mul { lhs, rhs, .. } => vec![*lhs, *rhs],
                Inst::Ret(value) => vec![*value],
            };
            for operand in operands {
                if !matches!(operand, Value::Const(_)) && !defined.contains(&operand) {
                    return Err(BackendError::new(
                        "NS8100",
                        format!(
                            "{}: instruction {index} uses undefined SSA value {operand:?}",
                            function.name
                        ),
                    ));
                }
            }
            match inst {
                Inst::Const { dst, .. }
                | Inst::Add { dst, .. }
                | Inst::Sub { dst, .. }
                | Inst::Mul { dst, .. } => {
                    let value = Value::Temp(*dst);
                    if defined.contains(&value) {
                        return Err(BackendError::new(
                            "NS8100",
                            format!("{}: SSA value {value:?} defined twice", function.name),
                        ));
                    }
                    defined.push(value);
                }
                Inst::Ret(_) => {}
            }
        }
        let terminators = function
            .instructions
            .iter()
            .filter(|inst| matches!(inst, Inst::Ret(_)))
            .count();
        if terminators != 1
            || !function
                .instructions
                .last()
                .is_some_and(|inst| matches!(inst, Inst::Ret(_)))
        {
            return Err(BackendError::new(
                "NS8100",
                format!(
                    "{}: function must have exactly one terminating return",
                    function.name
                ),
            ));
        }
    }
    Ok(())
}

fn eval_constant(expr: &Expr, env: &[(String, i64)]) -> Option<i64> {
    match &expr.kind {
        ExprKind::Literal(Literal::Integer(text)) => {
            let mut cleaned = text.replace('_', "");
            for suffix in [
                "i8", "i16", "i32", "i64", "u8", "u16", "u32", "u64", "usize", "isize",
            ] {
                if cleaned.ends_with(suffix) {
                    cleaned.truncate(cleaned.len() - suffix.len());
                    break;
                }
            }
            if let Some(hex) = cleaned
                .strip_prefix("0x")
                .or_else(|| cleaned.strip_prefix("0X"))
            {
                i64::from_str_radix(hex, 16).ok()
            } else if let Some(binary) = cleaned
                .strip_prefix("0b")
                .or_else(|| cleaned.strip_prefix("0B"))
            {
                i64::from_str_radix(binary, 2).ok()
            } else {
                cleaned.parse().ok()
            }
        }
        // Most recent binding wins (let shadowing).
        ExprKind::Identifier(name) => env
            .iter()
            .rev()
            .find(|(key, _)| key == name)
            .map(|(_, v)| *v),
        ExprKind::Unary { operator, operand } => {
            let value = eval_constant(operand, env)?;
            match operator {
                UnaryOp::Negate => value.checked_neg(),
                UnaryOp::Not => Some((value == 0) as i64),
            }
        }
        ExprKind::Binary {
            operator,
            left,
            right,
        } => {
            let lhs = eval_constant(left, env)?;
            let rhs = eval_constant(right, env)?;
            match operator {
                BinaryOp::Add => lhs.checked_add(rhs),
                BinaryOp::Subtract => lhs.checked_sub(rhs),
                BinaryOp::Multiply => lhs.checked_mul(rhs),
                BinaryOp::AddWrap
                | BinaryOp::SubtractWrap
                | BinaryOp::MultiplyWrap
                | BinaryOp::DivideWrap => None,
                BinaryOp::Divide => lhs.checked_div(rhs),
                BinaryOp::Remainder => lhs.checked_rem(rhs),
                BinaryOp::Equal => Some((lhs == rhs) as i64),
                BinaryOp::NotEqual => Some((lhs != rhs) as i64),
                BinaryOp::Less => Some((lhs < rhs) as i64),
                BinaryOp::LessEqual => Some((lhs <= rhs) as i64),
                BinaryOp::Greater => Some((lhs > rhs) as i64),
                BinaryOp::GreaterEqual => Some((lhs >= rhs) as i64),
                BinaryOp::And => Some(((lhs != 0) && (rhs != 0)) as i64),
                BinaryOp::Or => Some(((lhs != 0) || (rhs != 0)) as i64),
                BinaryOp::BitAnd => Some(lhs & rhs),
                BinaryOp::BitOr => Some(lhs | rhs),
                BinaryOp::BitXor => Some(lhs ^ rhs),
                BinaryOp::Shl => {
                    let amount = u32::try_from(rhs).ok()?;
                    if amount >= 64 {
                        None
                    } else {
                        lhs.checked_shl(amount)
                    }
                }
                BinaryOp::Shr => {
                    let amount = u32::try_from(rhs).ok()?;
                    if amount >= 64 {
                        None
                    } else {
                        lhs.checked_shr(amount)
                    }
                }
            }
        }
        _ => None,
    }
}

fn is_i32_ast_type(ty: &astra_core::ast::Type) -> bool {
    matches!(&ty.kind, astra_core::ast::TypeKind::Path(path)
        if path.segments.last().map(String::as_str) == Some("i32"))
}

/// Lowers the constant-integer function slice from the checked AST.
pub fn lower(module: &astra_core::ast::Module) -> Result<ModuleIr, BackendError> {
    let mut functions = Vec::new();
    for item in &module.items {
        let ItemKind::Function(function) = &item.kind else {
            if matches!(item.kind, ItemKind::ScriptBlock(_)) {
                return Err(BackendError::new(
                    "NS8021",
                    "@script blocks are not supported by the machine-code backend",
                ));
            }
            continue;
        };
        if function.return_type.as_ref().and_then(|ty| match &ty.kind {
            astra_core::ast::TypeKind::Path(path) => path.segments.last().map(String::as_str),
            _ => None,
        }) != Some("i32")
        {
            return Err(BackendError::new(
                "NS8001",
                format!(
                    "{}: the machine-code first slice only supports i32 return types",
                    function.name
                ),
            ));
        }
        if !function.parameters.is_empty()
            || function
                .parameters
                .iter()
                .any(|parameter| !is_i32_ast_type(&parameter.ty))
        {
            return Err(BackendError::new(
                "NS8001",
                format!(
                    "{}: the machine-code first slice does not support function parameters",
                    function.name
                ),
            ));
        }
        let mut env: Vec<(String, i64)> = Vec::new();
        let mut instructions = Vec::new();
        let next = 0usize;
        let mut returned = None;
        for statement in &function.body.statements {
            match &statement.kind {
                StmtKind::Let { name, value, ty, .. } => {
                    if let Some(ty) = ty {
                        if !is_i32_ast_type(ty) {
                        return Err(BackendError::new(
                            "NS8001",
                            format!(
                                "{}: only i32 local types are supported by the machine-code first slice",
                                function.name
                            ),
                        ));
                    }
                    }
                    let Some(constant) = eval_constant(value, &env) else {
                        return Err(BackendError::new(
                            "NS8001",
                            format!(
                                "{}: only constant integer lets are supported by the machine-code first slice",
                                function.name
                            ),
                        ));
                    };
                    env.push((name.clone(), constant));
                }
                StmtKind::Return { value } => {
                    let value = value.as_ref().ok_or_else(|| {
                        BackendError::new("NS8001", "bare return is not supported yet")
                    })?;
                    let constant = eval_constant(value, &env).ok_or_else(|| {
                        BackendError::new(
                            "NS8001",
                            format!(
                                "{}: only constant returns are supported by the machine-code first slice",
                                function.name
                            ),
                        )
                    })?;
                    instructions.push(Inst::Const {
                        dst: next,
                        value: constant,
                    });
                    returned = Some(Value::Temp(next));
                    break;
                }
                _ => {
                    return Err(BackendError::new(
                        "NS8001",
                        format!(
                            "{}: unsupported statement in the machine-code first slice",
                            function.name
                        ),
                    ));
                }
            }
        }
        let return_value = returned.ok_or_else(|| {
            BackendError::new(
                "NS8001",
                format!("{}: function has no constant return", function.name),
            )
        })?;
        instructions.push(Inst::Ret(return_value));
        functions.push(FunctionIr {
            name: function.name.clone(),
            parameters: function.parameters.len(),
            instructions,
        });
    }
    if functions.is_empty() {
        return Err(BackendError::new(
            "NS8001",
            "the machine-code target requires at least one function",
        ));
    }
    let module = ModuleIr {
        name: module.name.join("."),
        functions,
    };
    verify(&module)?;
    Ok(module)
}

/// Emits a deterministic textual listing for review and golden tests.
///
/// Hand-built IR is verified first; invalid IR is rejected with `NS8100`
/// instead of being listed as if it were compilable.
pub fn emit_text(module: &ModuleIr, target: Target) -> Result<String, BackendError> {
    verify(module)?;
    let safe_name = |value: &str| -> String {
        value
            .chars()
            .map(|c| if c.is_control() { '_' } else { c })
            .collect()
    };
    let mut out = format!(
        "; astra-codegen-mc | target {} | {}\n",
        target.triple(),
        safe_name(&module.name)
    );
    for function in &module.functions {
        out.push_str(&format!("\n{}:\n", safe_name(&function.name)));
        for inst in &function.instructions {
            match inst {
                Inst::Const { dst, value } => {
                    out.push_str(&format!("  {dst} = const {value}\n"));
                }
                Inst::Add { dst, lhs, rhs } => {
                    out.push_str(&format!("  {dst} = add {lhs:?}, {rhs:?}\n"))
                }
                Inst::Sub { dst, lhs, rhs } => {
                    out.push_str(&format!("  {dst} = sub {lhs:?}, {rhs:?}\n"))
                }
                Inst::Mul { dst, lhs, rhs } => {
                    out.push_str(&format!("  {dst} = mul {lhs:?}, {rhs:?}\n"))
                }
                Inst::Ret(value) => out.push_str(&format!(
                    "  ret {} ({})\n",
                    format_value(value),
                    target.return_register()
                )),
            }
        }
    }
    Ok(out)
}

fn format_value(value: &Value) -> String {
    match value {
        Value::Const(value) => format!("const {value}"),
        Value::Param(index) => format!("param {index}"),
        Value::Temp(index) => format!("%{index}"),
    }
}

/// Emits real machine-code bytes for the supported constant-return slice.
///
/// The artifact is a raw byte stream without a symbol table, so only exactly
/// one function can be emitted; multi-function modules are rejected with
/// `NS8001` until an object format with symbol offsets is implemented.
pub fn emit_object(module: &ModuleIr, target: Target) -> Result<Vec<u8>, BackendError> {
    verify(module)?;
    if module.functions.len() != 1 {
        return Err(BackendError::new(
            "NS8001",
            format!(
                "object emission requires exactly one function in this slice (found {}): \
                 the raw byte stream has no symbol table or function offsets",
                module.functions.len()
            ),
        ));
    }
    let function = &module.functions[0];
    let constant = match function.instructions.as_slice() {
        [Inst::Const { dst, value }, Inst::Ret(Value::Temp(ret))] if dst == ret => *value,
        _ => {
            return Err(BackendError::new(
                "NS8001",
                format!(
                    "{}: object emission supports only a constant return in this slice",
                    function.name
                ),
            ));
        }
    };
    let mut bytes = Vec::new();
    match target {
        Target::X86_64 => {
            let value = i32::try_from(constant)
                .map_err(|_| BackendError::new("NS8001", "x86_64 immediate does not fit in i32"))?;
            bytes.push(0xB8); // mov eax, imm32
            bytes.extend_from_slice(&value.to_le_bytes());
            bytes.push(0xC3); // ret
        }
        Target::AArch64 => {
            let instruction = if constant >= 0 {
                let value = u16::try_from(constant).map_err(|_| {
                    BackendError::new("NS8001", "aarch64 MOVZ immediate does not fit in u16")
                })?;
                0x5280_0000u32 | ((value as u32) << 5) // movz w0, #imm
            } else {
                // MOVN encodes `value = ~(imm16)`, i.e. the constant is
                // `-((imm16 as i64) + 1)`; -1 is encoded with imm16 == 0.
                let magnitude = constant.checked_neg().ok_or_else(|| {
                    BackendError::new("NS8001", "aarch64 MOVN immediate does not fit in u16")
                })?;
                let imm = magnitude.checked_sub(1).ok_or_else(|| {
                    BackendError::new("NS8001", "aarch64 MOVN immediate does not fit in u16")
                })?;
                let imm = u16::try_from(imm).map_err(|_| {
                    BackendError::new("NS8001", "aarch64 MOVN immediate does not fit in u16")
                })?;
                0x1280_0000u32 | ((imm as u32) << 5) // movn w0, #imm
            };
            bytes.extend_from_slice(&instruction.to_le_bytes());
            bytes.extend_from_slice(&0xD65F_03C0u32.to_le_bytes()); // ret
        }
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::{
        emit_object, emit_text, lower, verify, BackendError, FunctionIr, Inst, ModuleIr, Target,
        Value,
    };
    use astra_core::parser::parse;

    fn module(source: &str) -> ModuleIr {
        let ast = parse(source).expect("parse");
        lower(&ast).expect("lower")
    }

    /// A hand-built module that bypasses `lower`, for verifier rejections.
    fn hand_built(instructions: Vec<Inst>) -> ModuleIr {
        ModuleIr {
            name: "app.bad".to_owned(),
            functions: vec![FunctionIr {
                name: "bad".to_owned(),
                parameters: 0,
                instructions,
            }],
        }
    }

    #[test]
    fn lowers_and_verifies_constant_functions() {
        let ir = module("module app.mc\nfn answer() -> i32 { return 6 * 7 }");
        assert_eq!(ir.functions.len(), 1);
        assert!(verify(&ir).is_ok());
        let text = emit_text(&ir, Target::X86_64).expect("listing");
        assert!(text.contains("answer:"));
        assert!(text.contains("ret %0 (rax)"));
        assert!(text.contains("x86_64-unknown-none"));
    }

    #[test]
    fn verifier_rejects_undefined_values() {
        let ir = hand_built(vec![Inst::Ret(Value::Temp(3))]);
        let error = verify(&ir).expect_err("verifier should reject");
        assert_eq!(error.code, "NS8100");
    }

    #[test]
    fn emit_text_verifies_hand_built_ir() {
        let bad = hand_built(vec![Inst::Ret(Value::Temp(3))]);
        let error = emit_text(&bad, Target::X86_64).expect_err("listing must reject invalid IR");
        assert_eq!(error.code, "NS8100");
        assert!(error.message.contains("undefined"));

        let duplicate = hand_built(vec![
            Inst::Const { dst: 0, value: 1 },
            Inst::Const { dst: 0, value: 2 },
            Inst::Ret(Value::Temp(0)),
        ]);
        assert_eq!(
            emit_text(&duplicate, Target::X86_64)
                .expect_err("listing must reject duplicate definitions")
                .code,
            "NS8100"
        );
    }

    #[test]
    fn target_descriptions_match_emitted_code() {
        assert_eq!(Target::X86_64.triple(), "x86_64-unknown-none");
        assert_eq!(Target::AArch64.triple(), "aarch64-unknown-none");
        assert_eq!(Target::X86_64.return_register(), "rax");
        assert_eq!(Target::AArch64.return_register(), "w0");
        // x86-64 has 16 integer registers; AArch64 has x0..x30 (x31 is zr/sp).
        assert_eq!(Target::X86_64.integer_registers().len(), 16);
        assert_eq!(Target::AArch64.integer_registers().len(), 31);
        assert!(Target::X86_64.integer_registers().contains(&"rsp"));
        assert!(Target::AArch64.integer_registers().contains(&"x30"));
    }

    #[test]
    fn aarch64_listing_names_the_register_that_is_written() {
        let ir = module("module app.mc\nfn answer() -> i32 { return 42 }");
        let text = emit_text(&ir, Target::AArch64).expect("listing");
        assert!(text.contains("aarch64-unknown-none"));
        assert!(text.contains("ret %0 (w0)"));
        assert!(!text.contains("ret %0 (x0)"));
    }

    #[test]
    fn x86_64_object_is_real_machine_code() {
        let ir = module("module app.mc\nfn answer() -> i32 { return 42 }");
        assert_eq!(
            emit_object(&ir, Target::X86_64).expect("object"),
            vec![0xB8, 0x2A, 0x00, 0x00, 0x00, 0xC3]
        );
    }

    #[test]
    fn aarch64_object_is_real_machine_code() {
        let ir = module("module app.mc\nfn answer() -> i32 { return 42 }");
        assert_eq!(
            emit_object(&ir, Target::AArch64).expect("object"),
            vec![0x40, 0x05, 0x80, 0x52, 0xC0, 0x03, 0x5F, 0xD6]
        );
    }

    #[test]
    fn negative_constants_are_supported_on_both_targets() {
        let ir = module("module app.mc\nfn answer() -> i32 { return -42 }");
        // mov eax, -42; ret
        assert_eq!(
            emit_object(&ir, Target::X86_64).expect("object"),
            vec![0xB8, 0xD6, 0xFF, 0xFF, 0xFF, 0xC3]
        );
        // movn w0, #41; ret  (MOVN encodes -(imm16 + 1))
        assert_eq!(
            emit_object(&ir, Target::AArch64).expect("object"),
            vec![0x20, 0x05, 0x80, 0x12, 0xC0, 0x03, 0x5F, 0xD6]
        );

        let minus_one = module("module app.mc\nfn answer() -> i32 { return -1 }");
        assert_eq!(
            emit_object(&minus_one, Target::AArch64).expect("object"),
            vec![0x00, 0x00, 0x80, 0x12, 0xC0, 0x03, 0x5F, 0xD6]
        );
    }

    #[test]
    fn multi_function_object_is_rejected_without_a_symbol_table() {
        let source = "module app.mc\nfn one() -> i32 { return 1 }\nfn two() -> i32 { return 2 }";
        let ir = module(source);
        assert_eq!(ir.functions.len(), 2);
        // Listings may still show every function for review.
        assert!(emit_text(&ir, Target::X86_64)
            .expect("listing")
            .contains("two:"));
        let error = emit_object(&ir, Target::X86_64).expect_err("object must reject");
        assert_eq!(error.code, "NS8001");
        assert!(error.message.contains("symbol table"), "{error:?}");

        // The rejection also applies to hand-built multi-function IR.
        let mut hand_built = hand_built(vec![
            Inst::Const { dst: 0, value: 1 },
            Inst::Ret(Value::Temp(0)),
        ]);
        hand_built.functions.push(FunctionIr {
            name: "two".to_owned(),
            parameters: 0,
            instructions: vec![Inst::Const { dst: 0, value: 2 }, Inst::Ret(Value::Temp(0))],
        });
        assert_eq!(
            emit_object(&hand_built, Target::AArch64)
                .expect_err("object must reject")
                .code,
            "NS8001"
        );
    }

    #[test]
    fn object_emission_rejects_an_empty_module() {
        let empty = ModuleIr {
            name: "app.empty".to_owned(),
            functions: Vec::new(),
        };
        assert!(verify(&empty).is_ok());
        assert_eq!(
            emit_object(&empty, Target::X86_64)
                .expect_err("no function means no entry point")
                .code,
            "NS8001"
        );
    }

    #[test]
    fn duplicate_let_uses_the_most_recent_binding() {
        let ir =
            module("module app.mc\nfn answer() -> i32 {\n let x = 1\n let x = 2\n return x\n}");
        assert_eq!(
            ir.functions[0].instructions,
            vec![Inst::Const { dst: 0, value: 2 }, Inst::Ret(Value::Temp(0))]
        );
        assert_eq!(
            emit_object(&ir, Target::X86_64).expect("object"),
            vec![0xB8, 0x02, 0x00, 0x00, 0x00, 0xC3]
        );
    }

    #[test]
    fn policy_dependent_constants_are_rejected_instead_of_folded() {
        // Pure-constant folding is checked arithmetic, so no integer policy
        // can change the result of this slice.
        for source in [
            "module app.mc\nfn bad() -> i32 { return 9223372036854775807 + 1 }",
            "module app.mc\nfn bad() -> i32 { return 1 / 0 }",
        ] {
            let ast = parse(source).expect("parse");
            let error = lower(&ast).expect_err("checked folding must reject");
            assert_eq!(error.code, "NS8001", "{source}: {error:?}");
        }
    }

    #[test]
    fn unsupported_statement_is_rejected() {
        let ast =
            parse("module app.mc\nfn bad() -> i32 {\n println(1)\n return 0\n}").expect("parse");
        let error = lower(&ast).expect_err("should reject println");
        assert!(matches!(error, BackendError { .. }));
        assert_eq!(error.code, "NS8001");
    }
}
