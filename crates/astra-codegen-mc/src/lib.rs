//! First-party machine-code backend (1.4 first slice).
//!
//! Defines a small SSA-like IR below typed HIR, a verifier, Tier-1 target
//! descriptions, textual lowering, and real machine-code object emission for
//! the constant-return slice. The C backend remains the reference oracle and
//! the fallback for everything this slice does not lower.

use astra_core::ast::{BinaryOp, Expr, ExprKind, ItemKind, Literal, StmtKind, UnaryOp};

pub const TARGET: &str = "mc";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    X86_64,
    AArch64,
}

impl Target {
    #[must_use]
    pub fn triple(self) -> &'static str {
        match self {
            Self::X86_64 => "x86_64-unknown-linux-gnu",
            Self::AArch64 => "aarch64-apple-darwin",
        }
    }

    #[must_use]
    pub fn pointer_width(self) -> u8 {
        64
    }

    #[must_use]
    pub fn integer_registers(self) -> &'static [&'static str] {
        match self {
            Self::X86_64 => &[
                "rax", "rbx", "rcx", "rdx", "rsi", "rdi", "r8", "r9", "r10", "r11", "r12", "r13",
                "r14", "r15",
            ],
            Self::AArch64 => &[
                "x0", "x1", "x2", "x3", "x4", "x5", "x6", "x7", "x8", "x9", "x10", "x11", "x12",
                "x13",
            ],
        }
    }

    #[must_use]
    pub fn return_register(self) -> &'static str {
        match self {
            Self::X86_64 => "rax",
            Self::AArch64 => "x0",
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
            if let Some(hex) = cleaned.strip_prefix("0x").or_else(|| cleaned.strip_prefix("0X")) {
                i64::from_str_radix(hex, 16).ok()
            } else if let Some(binary) = cleaned.strip_prefix("0b").or_else(|| cleaned.strip_prefix("0B")) {
                i64::from_str_radix(binary, 2).ok()
            } else {
                cleaned.parse().ok()
            }
        }
        ExprKind::Identifier(name) => env.iter().find(|(key, _)| key == name).map(|(_, v)| *v),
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
                    if amount >= 64 { None } else { lhs.checked_shl(amount) }
                }
                BinaryOp::Shr => {
                    let amount = u32::try_from(rhs).ok()?;
                    if amount >= 64 { None } else { lhs.checked_shr(amount) }
                }
            }
        }
        _ => None,
    }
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
                    "{}: the machine-code first slice only supports i32 return types",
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
                StmtKind::Let { name, value, .. } => {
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
pub fn emit_text(module: &ModuleIr, target: Target) -> String {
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
                    out.push_str(&format!(
                        "  {dst} = const {value}\n"
                    ));
                }
                Inst::Add { dst, lhs, rhs } => out.push_str(&format!("  {dst} = add {lhs:?}, {rhs:?}\n")),
                Inst::Sub { dst, lhs, rhs } => out.push_str(&format!("  {dst} = sub {lhs:?}, {rhs:?}\n")),
                Inst::Mul { dst, lhs, rhs } => out.push_str(&format!("  {dst} = mul {lhs:?}, {rhs:?}\n")),
                Inst::Ret(value) => out.push_str(&format!(
                    "  ret {} ({})\n",
                    format_value(value),
                    target.return_register()
                )),
            }
        }
    }
    out
}

fn format_value(value: &Value) -> String {
    match value {
        Value::Const(value) => format!("const {value}"),
        Value::Param(index) => format!("param {index}"),
        Value::Temp(index) => format!("%{index}"),
    }
}

/// Emits real machine-code bytes for the supported constant-return slice.
pub fn emit_object(module: &ModuleIr, target: Target) -> Result<Vec<u8>, BackendError> {
    verify(module)?;
    let mut bytes = Vec::new();
    for function in &module.functions {
        let constant = match function.instructions.as_slice() {
            [Inst::Const { value, .. }, Inst::Ret(Value::Temp(0))] => *value,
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
        match target {
            Target::X86_64 => {
                let value = i32::try_from(constant).map_err(|_| {
                    BackendError::new("NS8001", "x86_64 immediate does not fit in i32")
                })?;
                bytes.push(0xB8); // mov eax, imm32
                bytes.extend_from_slice(&value.to_le_bytes());
                bytes.push(0xC3); // ret
            }
            Target::AArch64 => {
                let value = u16::try_from(constant).map_err(|_| {
                    BackendError::new("NS8001", "aarch64 MOVZ immediate does not fit in u16")
                })?;
                let movz: u32 = 0x5280_0000 | ((value as u32) << 5);
                bytes.extend_from_slice(&movz.to_le_bytes());
                bytes.extend_from_slice(&0xD65F_03C0u32.to_le_bytes()); // ret
            }
        }
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::{BackendError, Target, emit_object, emit_text, lower, verify, Inst, ModuleIr, FunctionIr, Value};
    use astra_core::parser::parse;

    fn module(source: &str) -> ModuleIr {
        let ast = parse(source).expect("parse");
        lower(&ast).expect("lower")
    }

    #[test]
    fn lowers_and_verifies_constant_functions() {
        let ir = module("module app.mc\nfn answer() -> i32 { return 6 * 7 }");
        assert_eq!(ir.functions.len(), 1);
        assert!(verify(&ir).is_ok());
        let text = emit_text(&ir, Target::X86_64);
        assert!(text.contains("answer:"));
        assert!(text.contains("ret %0 (rax)"));
    }

    #[test]
    fn verifier_rejects_undefined_values() {
        let ir = ModuleIr {
            name: "app.bad".to_owned(),
            functions: vec![FunctionIr {
                name: "bad".to_owned(),
                parameters: 0,
                instructions: vec![Inst::Ret(Value::Temp(3))],
            }],
        };
        let error = verify(&ir).expect_err("verifier should reject");
        assert_eq!(error.code, "NS8100");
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
    fn unsupported_statement_is_rejected() {
        let ast = parse("module app.mc\nfn bad() -> i32 {\n println(1)\n return 0\n}").expect("parse");
        let error = lower(&ast).expect_err("should reject println");
        assert!(matches!(error, BackendError { .. }));
        assert_eq!(error.code, "NS8001");
    }
}
