#![allow(dead_code)]
#![allow(clippy::all)]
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
//!   there; [`emit_elf_object`] below is the layout that carries symbol offsets
//!   for multi-function modules. Textual listings may still contain several
//!   functions.
//! * The target triples are ISA-only (`*-unknown-none`) because the emitted
//!   bytes are not tied to any OS ABI. The descriptions match the emitted
//!   encodings: x86-64 uses `mov eax, imm32; ret` (`rax`), AArch64 uses
//!   `movz w0, #imm` / `movn w0, #imm` for 16-bit immediates and
//!   `movz w0, #low16` + `movk w0, #high16, lsl #16` for wider constants,
//!   followed by `ret`; writing `w0` zero-extends into `x0`, which is the
//!   AArch64 integer return register for the i32-only slice. `MOVN` is used
//!   only for negatives whose magnitude fits in `imm16 + 1` (i.e. down to
//!   `-65536`); wider negatives go through the `MOVZ`+`MOVK` path so the
//!   encoding rules above stay exact. `Target::return_register()` names the
//!   register those encodings actually write, and the byte-exact tests pin
//!   every boundary immediate.
//! * Two object layouts exist: `emit_object` returns the **raw instruction
//!   bytes** of exactly one function (no header, no symbol table, so
//!   multi-function modules are rejected there), while `emit_elf_object`
//!   returns a little-endian **ELF64 `ET_REL`** object with `.text`,
//!   `.shstrtab`, `.strtab`, and `.symtab` sections so several functions can be
//!   located by name. Both only encode the constant-return slice; COFF and
//!   Mach-O plus linker invocation remain future work.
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
    ///
    /// AArch64 lists the 64-bit `xN` spellings; the emitted return sequence
    /// writes `w0`, the 32-bit view of `x0`, so
    /// `integer_registers().contains(&"x0")` holds for the register
    /// [`return_register`](Self::return_register) reports.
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
    /// AArch64 `movz`/`movn`/`movk w0` zero-extends into `x0`, so this equals
    /// the ABI return register for the i32-only slice.
    #[must_use]
    pub fn return_register(self) -> &'static str {
        match self {
            Self::X86_64 => "rax",
            Self::AArch64 => "w0",
        }
    }

    /// `e_machine` for the ELF64 relocatable objects produced by
    /// [`emit_elf_object`]. Values are the registered ELF machine numbers
    /// (`EM_X86_64 = 62`, `EM_AARCH64 = 183`).
    #[must_use]
    pub fn elf_machine(self) -> u16 {
        match self {
            Self::X86_64 => 62,
            Self::AArch64 => 183,
        }
    }

    /// `Machine` for COFF objects. Reserved for the planned COFF slice so the
    /// spelling lives next to the other target descriptions.
    #[must_use]
    pub fn coff_machine(self) -> u16 {
        match self {
            Self::X86_64 => 0x8664,
            Self::AArch64 => 0xAA64,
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

/// Rejects folded constants that do not fit the slice's `i32` value type at
/// the boundary instead of truncating them silently.
fn require_i32(value: i64, function: &str, context: &str) -> Result<i64, BackendError> {
    i32::try_from(value).map(i64::from).map_err(|_| {
        BackendError::new(
            "NS8001",
            format!("{function}: {context} {value} does not fit in i32"),
        )
    })
}

/// Lowers the constant-integer function slice from the checked AST.
///
/// # Integer policy is unobservable for pure constants
///
/// This backend folds only pure constant expressions and uses checked
/// arithmetic to do it, so no integer policy (wrapping, safe-checked,
/// arbitrary precision) can change the result: the fold either yields the
/// unique mathematical value or the whole function is rejected. Every
/// expression whose result would *depend* on the policy — overflow,
/// division/remainder by zero, out-of-range shifts, and the `*Wrap`
/// operators — is rejected with `NS8001` instead of being folded, and no
/// policy parameter is threaded through this backend. Non-constant
/// expressions are rejected with the same code, so a program that compiles
/// here produces the same bytes under every policy.
///
/// ```
/// use astra_codegen_mc::lower;
///
/// // Policy-dependent folding is rejected rather than resolved one way.
/// let overflow = astra_core::parser::parse(
///     "module app.mc\nfn f() -> i32 { return 9223372036854775807 + 1 }",
/// )
/// .expect("parse");
/// assert_eq!(lower(&overflow).expect_err("no policy to apply").code, "NS8001");
///
/// // A policy-independent constant folds identically under every policy.
/// let plain = astra_core::parser::parse("module app.mc\nfn f() -> i32 { return 2 * 3 + 4 }")
///     .expect("parse");
/// let ir = lower(&plain).expect("foldable");
/// assert!(ir.functions[0]
///     .instructions
///     .iter()
///     .any(|inst| matches!(inst, astra_codegen_mc::Inst::Const { value: 10, .. })));
/// ```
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
                StmtKind::Let {
                    name, value, ty, ..
                } => {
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
                    let constant = require_i32(constant, &function.name, "local constant")?;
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
                    let constant = require_i32(constant, &function.name, "return constant")?;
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
    let mut out = format!(
        "; astra-codegen-mc | target {} | {}\n",
        target.triple(),
        sanitize_name(&module.name)
    );
    for function in &module.functions {
        out.push_str(&format!("\n{}:\n", sanitize_name(&function.name)));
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
/// `NS8001` because their entry points would be unlocatable. Use
/// [`emit_elf_object`] for modules that need a symbol table.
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
    let constant = constant_return(function)?;
    encode_constant_return(constant, target)
}

/// Extracts the single folded constant a function returns.
fn constant_return(function: &FunctionIr) -> Result<i64, BackendError> {
    match function.instructions.as_slice() {
        [Inst::Const { dst, value }, Inst::Ret(Value::Temp(ret))] if dst == ret => Ok(*value),
        _ => Err(BackendError::new(
            "NS8001",
            format!(
                "{}: object emission supports only a constant return in this slice",
                function.name
            ),
        )),
    }
}

/// Encodes `return <constant>` for one target. The constant must fit in the
/// i32 result type of the slice.
fn encode_constant_return(constant: i64, target: Target) -> Result<Vec<u8>, BackendError> {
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
            // The slice must materialise any i32 result. 16-bit immediates use
            // the compact MOVZ/MOVN forms (preserving the documented encodings
            // for the existing golden tests); wider values use MOVZ followed by
            // MOVK so the whole 32-bit constant is loaded without changing the
            // return register.
            let value = i32::try_from(constant).map_err(|_| {
                BackendError::new("NS8001", "aarch64 immediate does not fit in i32")
            })?;
            let bits = value as u32;
            if constant >= 0 && bits <= u32::from(u16::MAX) {
                let instruction = 0x5280_0000u32 | (bits << 5); // movz w0, #imm
                bytes.extend_from_slice(&instruction.to_le_bytes());
            } else if constant < 0 {
                let magnitude = constant.checked_neg().ok_or_else(|| {
                    BackendError::new("NS8001", "aarch64 MOVN immediate does not fit in u16")
                })?;
                if magnitude <= 65_536 {
                    // MOVN encodes `value = ~(imm16)`, i.e. the constant is
                    // `-((imm16 as i64) + 1)`; -1 is encoded with imm16 == 0.
                    let imm = (magnitude - 1) as u16;
                    let instruction = 0x1280_0000u32 | ((imm as u32) << 5); // movn w0, #imm
                    bytes.extend_from_slice(&instruction.to_le_bytes());
                } else {
                    bytes.extend_from_slice(&movz_movk(bits));
                }
            } else {
                bytes.extend_from_slice(&movz_movk(bits));
            }
            bytes.extend_from_slice(&0xD65F_03C0u32.to_le_bytes()); // ret
        }
    }
    Ok(bytes)
}

/// `movz w0, #low16` followed by `movk w0, #high16, lsl #16`.
fn movz_movk(bits: u32) -> [u8; 8] {
    let low = (bits & 0xffff) as u16;
    let high = ((bits >> 16) & 0xffff) as u16;
    let movz = 0x5280_0000u32 | ((low as u32) << 5); // movz w0, #low
    let movk = 0x72A0_0000u32 | ((high as u32) << 5); // movk w0, #high, lsl #16
    let mut out = [0u8; 8];
    out[..4].copy_from_slice(&movz.to_le_bytes());
    out[4..].copy_from_slice(&movk.to_le_bytes());
    out
}

/// ELF64 section-header flags used by this backend.
const SHF_ALLOC: u64 = 0x2;
const SHF_EXECINSTR: u64 = 0x4;
/// Section indices inside the emitted object: 0 is the mandatory null
/// section, then `.text`, `.shstrtab`, `.strtab`, `.symtab`.
const SHN_TEXT: u16 = 1;
const SHN_STRTAB: u32 = 3;
const ELF_HEADER_SIZE: u64 = 64;
const SECTION_HEADER_SIZE: u64 = 64;
const SYMBOL_SIZE: u64 = 24;

fn align_up(value: u64, alignment: u64) -> u64 {
    value.div_ceil(alignment) * alignment
}

/// Appends `name\0` to an ELF string table and returns its offset.
fn intern(table: &mut Vec<u8>, name: &str) -> u32 {
    let offset = u32::try_from(table.len()).unwrap_or(u32::MAX);
    table.extend_from_slice(name.as_bytes());
    table.push(0);
    offset
}

/// One ELF64 section header (little-endian, 64 bytes).
#[allow(clippy::too_many_arguments)]
fn section_header(
    name: u32,
    kind: u32,
    flags: u64,
    offset: u64,
    size: u64,
    link: u32,
    info: u32,
    alignment: u64,
    entry_size: u64,
) -> Vec<u8> {
    let mut out = Vec::with_capacity(SECTION_HEADER_SIZE as usize);
    out.extend_from_slice(&name.to_le_bytes());
    out.extend_from_slice(&kind.to_le_bytes());
    out.extend_from_slice(&flags.to_le_bytes());
    out.extend_from_slice(&0u64.to_le_bytes()); // sh_addr: relocatable, no VMA
    out.extend_from_slice(&offset.to_le_bytes());
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&link.to_le_bytes());
    out.extend_from_slice(&info.to_le_bytes());
    out.extend_from_slice(&alignment.to_le_bytes());
    out.extend_from_slice(&entry_size.to_le_bytes());
    out
}

/// Emits a little-endian **ELF64 relocatable object** (`ET_REL`) holding the
/// constant-return slice.
///
/// Layout: ELF header, `.text` (the encoded function bodies concatenated in
/// module order), `.shstrtab`, `.strtab`, an 8-byte-aligned `.symtab`, and the
/// section header table. Every function becomes an `STB_GLOBAL`/`STT_FUNC`
/// symbol with its `st_value`/`st_size` inside `.text`, which is what makes
/// multi-function modules representable here (unlike [`emit_object`], the raw
/// byte stream). Bytes are fully deterministic, so golden tests can assert the
/// exact object. No relocations are needed because the slice never references
/// other symbols; COFF/Mach-O and linker invocation are future work.
pub fn emit_elf_object(module: &ModuleIr, target: Target) -> Result<Vec<u8>, BackendError> {
    verify(module)?;
    if module.functions.is_empty() {
        return Err(BackendError::new(
            "NS8001",
            "ELF emission requires at least one function (no entry point)",
        ));
    }

    // .text: encode every function body and record where it landed.
    let mut text = Vec::new();
    let mut strtab = vec![0u8];
    let mut symbols: Vec<(u32, u64, u64)> = Vec::new(); // (name, value, size)
    for function in &module.functions {
        let value = text.len() as u64;
        let bytes = encode_constant_return(constant_return(function)?, target)?;
        text.extend_from_slice(&bytes);
        let name = intern(&mut strtab, &sanitize_name(&function.name));
        symbols.push((name, value, bytes.len() as u64));
    }

    let mut shstrtab = vec![0u8];
    let name_text = intern(&mut shstrtab, ".text");
    let name_shstrtab = intern(&mut shstrtab, ".shstrtab");
    let name_strtab = intern(&mut shstrtab, ".strtab");
    let name_symtab = intern(&mut shstrtab, ".symtab");

    // .symtab: the mandatory null symbol followed by one function symbol.
    let mut symtab = vec![0u8; SYMBOL_SIZE as usize];
    for (name, value, size) in &symbols {
        symtab.extend_from_slice(&name.to_le_bytes()); // st_name
        symtab.push((1 << 4) | 2); // st_info: STB_GLOBAL | STT_FUNC
        symtab.push(0); // st_other: STV_DEFAULT
        symtab.extend_from_slice(&SHN_TEXT.to_le_bytes()); // st_shndx
        symtab.extend_from_slice(&value.to_le_bytes());
        symtab.extend_from_slice(&size.to_le_bytes());
    }

    let text_offset = ELF_HEADER_SIZE; // 64 is already 16-byte aligned
    let shstr_offset = text_offset + text.len() as u64;
    let strtab_offset = shstr_offset + shstrtab.len() as u64;
    let symtab_offset = align_up(strtab_offset + strtab.len() as u64, 8);
    let shoff = align_up(symtab_offset + symtab.len() as u64, 8);

    let mut out = Vec::with_capacity(shoff as usize + 5 * SECTION_HEADER_SIZE as usize);
    // e_ident: ELF64, two's-complement little-endian, System V ABI.
    out.extend_from_slice(&[0x7F, b'E', b'L', b'F', 2, 1, 1, 0]);
    out.extend_from_slice(&[0u8; 8]);
    out.extend_from_slice(&1u16.to_le_bytes()); // e_type: ET_REL
    out.extend_from_slice(&target.elf_machine().to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes()); // e_version
    out.extend_from_slice(&0u64.to_le_bytes()); // e_entry
    out.extend_from_slice(&0u64.to_le_bytes()); // e_phoff
    out.extend_from_slice(&shoff.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // e_flags
    out.extend_from_slice(&(ELF_HEADER_SIZE as u16).to_le_bytes()); // e_ehsize
    out.extend_from_slice(&0u16.to_le_bytes()); // e_phentsize
    out.extend_from_slice(&0u16.to_le_bytes()); // e_phnum
    out.extend_from_slice(&(SECTION_HEADER_SIZE as u16).to_le_bytes()); // e_shentsize
    out.extend_from_slice(&5u16.to_le_bytes()); // e_shnum
    out.extend_from_slice(&2u16.to_le_bytes()); // e_shstrndx

    debug_assert_eq!(out.len() as u64, text_offset);

    out.extend_from_slice(&text);
    out.extend_from_slice(&shstrtab);
    out.extend_from_slice(&strtab);
    out.resize(symtab_offset as usize, 0);
    out.extend_from_slice(&symtab);
    out.resize(shoff as usize, 0);

    let sections = [
        vec![0u8; SECTION_HEADER_SIZE as usize], // index 0: null section
        section_header(
            name_text,
            1, // SHT_PROGBITS
            SHF_ALLOC | SHF_EXECINSTR,
            text_offset,
            text.len() as u64,
            0,
            0,
            16,
            0,
        ),
        section_header(
            name_shstrtab,
            3,
            0,
            shstr_offset,
            shstrtab.len() as u64,
            0,
            0,
            1,
            0,
        ),
        section_header(
            name_strtab,
            3,
            0,
            strtab_offset,
            strtab.len() as u64,
            0,
            0,
            1,
            0,
        ),
        section_header(
            name_symtab,
            2, // SHT_SYMTAB
            0,
            symtab_offset,
            symtab.len() as u64,
            SHN_STRTAB,
            1, // first non-local symbol index (only local symbol is index 0)
            8,
            SYMBOL_SIZE,
        ),
    ];
    for section in &sections {
        out.extend_from_slice(section);
    }
    debug_assert_eq!(out.len() as u64, shoff + 5 * SECTION_HEADER_SIZE);
    Ok(out)
}

/// Replaces control characters so names are safe in listings and ELF tables.
fn sanitize_name(value: &str) -> String {
    value
        .chars()
        .map(|c| if c.is_control() { '_' } else { c })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{
        emit_elf_object, emit_object, emit_text, lower, verify, BackendError, FunctionIr, Inst,
        ModuleIr, Target, Value,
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
        // The AArch64 return register is the 32-bit view of a listed register.
        assert!(Target::AArch64.integer_registers().contains(&"x0"));
        assert!(Target::X86_64.integer_registers().contains(&"rax"));
    }

    /// The documented `return_register()` must be the register the emitted
    /// bytes actually write: `mov eax, imm32` on x86-64 (`eax` is the low
    /// half of `rax`) and `sf=0`/`Rt=0` on every AArch64 `MOVx` (`w0`).
    #[test]
    fn return_register_matches_the_emitted_encoding() {
        for source in [
            "module app.mc\nfn answer() -> i32 { return 42 }",
            "module app.mc\nfn answer() -> i32 { return -42 }",
            "module app.mc\nfn answer() -> i32 { return 70000 }",
        ] {
            let ir = module(source);

            // x86-64: opcode B8..BF is `mov r32, imm32` with rd in bits 0-2;
            // no REX prefix is emitted, so rd == 0 means `eax`.
            let x86 = emit_object(&ir, Target::X86_64).expect("x86_64 object");
            assert_eq!(x86.last(), Some(&0xC3), "must end with ret");
            let rd = x86[0].wrapping_sub(0xB8);
            assert!(rd < 8, "expected mov r32, imm32, got {:#04x}", x86[0]);
            assert_eq!(rd, 0, "the encoding must write eax/rax");
            assert!(Target::X86_64.integer_registers().contains(&"rax"));

            // AArch64: every MOVx before `ret` must carry sf=0 (32-bit
            // w-form) and Rt=0 (w0), and `ret` is the fixed 0xD65F03C0.
            let arm = emit_object(&ir, Target::AArch64).expect("aarch64 object");
            let (body, ret) = arm.split_last_chunk::<4>().expect("ret terminator");
            assert_eq!(
                u32::from_le_bytes(*ret),
                0xD65F_03C0,
                "must end with ret (which reads x30)"
            );
            for chunk in body.as_chunks::<4>().0 {
                let word = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
                assert_eq!(
                    word >> 31,
                    0,
                    "sf=0 (bit 31) selects the w-form: {word:#010x}"
                );
                assert_eq!(
                    word & 0x1F,
                    0,
                    "Rt=0 selects w0, the documented return register: {word:#010x}"
                );
            }
            assert!(Target::AArch64.integer_registers().contains(&"x0"));
        }
    }

    /// Byte-exact goldens for every immediate-encoding boundary: MOVZ vs MOVN
    /// vs MOVZ+MOVK on AArch64, `mov eax,imm32` on x86-64.
    #[test]
    fn encoding_boundaries_are_byte_exact() {
        let ret = [0xC0, 0x03, 0x5F, 0xD6];
        let cases: &[(i32, [u8; 4])] = &[
            (i16::MAX as i32, [0xE0, 0xFF, 0x8F, 0x52]), // movz w0, #32767
            (32768, [0x00, 0x00, 0x90, 0x52]),           // movz w0, #32768
            (65535, [0xE0, 0xFF, 0x9F, 0x52]),           // movz w0, #65535
            (65536, [0x00, 0x00, 0x80, 0x52]),           // movz w0, #0 ...
            (i32::MAX, [0xE0, 0xFF, 0x9F, 0x52]),        // ... then movk #0x7FFF, lsl #16
            (i16::MIN as i32, [0xE0, 0xFF, 0x8F, 0x12]), // movn w0, #32767
            (-65536, [0xE0, 0xFF, 0x9F, 0x12]),          // movn w0, #65535
            (-65537, [0xE0, 0xFF, 0x9F, 0x52]),          // movz w0, #0xFFFF ...
            (i32::MIN, [0x00, 0x00, 0x80, 0x52]),        // movz w0, #0 ...
        ];
        let movk: &[(i32, [u8; 4])] = &[
            (65536, [0x20, 0x00, 0xA0, 0x72]),    // movk w0, #1, lsl #16
            (i32::MAX, [0xE0, 0xFF, 0xAF, 0x72]), // movk w0, #0x7FFF, lsl #16
            (-65537, [0xC0, 0xFF, 0xBF, 0x72]),   // movk w0, #0xFFFE, lsl #16
            (i32::MIN, [0x00, 0x00, 0xB0, 0x72]), // movk w0, #0x8000, lsl #16
        ];
        for &(value, first) in cases {
            let ir = module(&format!(
                "module app.mc\nfn answer() -> i32 {{ return {value} }}"
            ));
            // x86-64 always materialises the constant as mov eax,imm32.
            let mut x86 = vec![0xB8];
            x86.extend_from_slice(&value.to_le_bytes());
            x86.push(0xC3);
            assert_eq!(
                emit_object(&ir, Target::X86_64).expect("x86_64 object"),
                x86,
                "x86_64 bytes for {value}"
            );

            // AArch64: first instruction, then any MOVK, then ret.
            let arm = emit_object(&ir, Target::AArch64).expect("aarch64 object");
            let expected = movk
                .iter()
                .find(|(candidate, _)| *candidate == value)
                .map_or_else(
                    || [first, ret].concat(),
                    |(_, second)| [first, *second, ret].concat(),
                );
            assert_eq!(arm, expected, "aarch64 bytes for {value}");
        }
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

    #[test]
    fn rejects_functions_with_parameters() {
        let ast = parse("module app.mc\nfn bad(x: i32) -> i32 { return 0 }").expect("parse");
        let error = lower(&ast).expect_err("parameters must be rejected");
        assert_eq!(error.code, "NS8001");
        assert!(error.message.contains("parameter"));
    }

    #[test]
    fn rejects_non_i32_return_types() {
        let ast = parse("module app.mc\nfn bad() -> i64 { return 0 }").expect("parse");
        let error = lower(&ast).expect_err("non-i32 return must be rejected");
        assert_eq!(error.code, "NS8001");
    }

    #[test]
    fn rejects_non_i32_local_types() {
        let ast =
            parse("module app.mc\nfn bad() -> i32 { let x: i64 = 1\n return 0 }").expect("parse");
        let error = lower(&ast).expect_err("non-i32 let must be rejected");
        assert_eq!(error.code, "NS8001");
    }

    #[test]
    fn rejects_non_constant_returns() {
        // A bound name is foldable, so only genuinely unrepresentable
        // expressions may be rejected as non-constant.
        let foldable =
            parse("module app.mc\nfn ok() -> i32 { let x = 1\n return x + 1 }").expect("parse");
        assert_eq!(
            lower(&foldable).expect("constant-foldable").functions[0].instructions,
            vec![Inst::Const { dst: 0, value: 2 }, Inst::Ret(Value::Temp(0))]
        );

        for source in [
            "module app.mc\nfn bad() -> i32 { return unbound }",
            "module app.mc\nfn bad() -> i32 { return read() }",
        ] {
            let ast = parse(source).expect("parse");
            let error = lower(&ast).expect_err("non-constant return must be rejected");
            assert_eq!(error.code, "NS8001", "{source}: {error:?}");
        }
    }

    #[test]
    fn rejects_non_i32_parameter_types() {
        let ast = parse("module app.mc\nfn bad(x: i64) -> i32 { return 0 }").expect("parse");
        let error = lower(&ast).expect_err("i64 parameter must be rejected");
        assert_eq!(error.code, "NS8001");
        assert!(error.message.contains("parameter"), "{error:?}");
    }

    #[test]
    fn rejects_constants_outside_i32_range() {
        for source in [
            "module app.mc\nfn bad() -> i32 { return 2147483648 }",
            "module app.mc\nfn bad() -> i32 { let x = 3000000000\n return x }",
            "module app.mc\nfn bad() -> i32 { return -2147483649 }",
        ] {
            let ast = parse(source).expect("parse");
            let error = lower(&ast).expect_err("out-of-range constant must be rejected");
            assert_eq!(error.code, "NS8001", "{source}: {error:?}");
            assert!(error.message.contains("i32"), "{source}: {error:?}");
        }
        // The exact boundaries stay accepted.
        for source in ["2147483647", "-2147483648"] {
            let ir = module(&format!(
                "module app.mc\nfn ok() -> i32 {{ return {source} }}"
            ));
            assert_eq!(
                ir.functions[0].instructions,
                vec![
                    Inst::Const {
                        dst: 0,
                        value: source.parse::<i64>().expect("lit")
                    },
                    Inst::Ret(Value::Temp(0))
                ],
                "{source}"
            );
        }
    }

    #[test]
    fn hand_built_constants_outside_i32_range_are_rejected() {
        let out_of_range = hand_built(vec![
            Inst::Const {
                dst: 0,
                value: i64::from(i32::MAX) + 1,
            },
            Inst::Ret(Value::Temp(0)),
        ]);
        for target in [Target::X86_64, Target::AArch64] {
            assert_eq!(
                emit_object(&out_of_range, target)
                    .expect_err("i64 constant is not an i32 result")
                    .code,
                "NS8001",
                "{target:?}"
            );
        }
    }

    #[test]
    fn aarch64_wide_constant_bytes_are_exact() {
        // 70000 = 0x1_1170: movz w0,#0x1170 ; movk w0,#0x1,lsl#16 ; ret
        let ir = module("module app.mc\nfn answer() -> i32 { return 70000 }");
        assert_eq!(
            emit_object(&ir, Target::AArch64).expect("object"),
            vec![
                0x00, 0x2E, 0x82, 0x52, // movz w0, #0x1170
                0x20, 0x00, 0xA0, 0x72, // movk w0, #0x1, lsl #16
                0xC0, 0x03, 0x5F, 0xD6, // ret
            ]
        );

        // -70000 = 0xFFFE_EE90: movz w0,#0xEE90 ; movk w0,#0xFFFE,lsl#16 ; ret
        let negative = module("module app.mc\nfn answer() -> i32 { return -70000 }");
        assert_eq!(
            emit_object(&negative, Target::AArch64).expect("object"),
            vec![
                0x00, 0xD2, 0x9D, 0x52, // movz w0, #0xEE90
                0xC0, 0xFF, 0xBF, 0x72, // movk w0, #0xFFFE, lsl #16
                0xC0, 0x03, 0x5F, 0xD6, // ret
            ]
        );

        // i32::MIN keeps the compact MOVN path out of the picture: the low
        // half is zero and the high half is 0x8000.
        let min = module("module app.mc\nfn answer() -> i32 { return -2147483648 }");
        assert_eq!(
            emit_object(&min, Target::AArch64).expect("object"),
            vec![
                0x00, 0x00, 0x80, 0x52, // movz w0, #0
                0x00, 0x00, 0xB0, 0x72, // movk w0, #0x8000, lsl #16
                0xC0, 0x03, 0x5F, 0xD6, // ret
            ]
        );
    }

    #[test]
    fn x86_64_object_handles_negative_one() {
        let ir = module("module app.mc\nfn answer() -> i32 { return -1 }");
        assert_eq!(
            emit_object(&ir, Target::X86_64).expect("object"),
            vec![0xB8, 0xFF, 0xFF, 0xFF, 0xFF, 0xC3]
        );
    }

    #[test]
    fn aarch64_object_handles_wide_constants() {
        let ir = module("module app.mc\nfn answer() -> i32 { return 70000 }");
        let bytes = emit_object(&ir, Target::AArch64).expect("object");
        assert_eq!(bytes.len(), 12);
        assert_eq!(&bytes[8..], &[0xC0, 0x03, 0x5F, 0xD6]);
    }

    #[test]
    fn emit_object_rejects_invalid_ir() {
        let bad = hand_built(vec![Inst::Ret(Value::Temp(3))]);
        let error = emit_object(&bad, Target::X86_64).expect_err("invalid IR must be rejected");
        assert_eq!(error.code, "NS8100");
    }

    #[test]
    fn lower_rejects_empty_modules() {
        let ast = parse("module app.mc").expect("parse");
        let error = lower(&ast).expect_err("empty module must be rejected");
        assert_eq!(error.code, "NS8001");
    }

    #[test]
    fn elf_machine_numbers_match_the_targets() {
        assert_eq!(Target::X86_64.elf_machine(), 62); // EM_X86_64
        assert_eq!(Target::AArch64.elf_machine(), 183); // EM_AARCH64
        assert_eq!(Target::X86_64.coff_machine(), 0x8664);
        assert_eq!(Target::AArch64.coff_machine(), 0xAA64);
    }

    #[test]
    fn elf_object_single_function_layout_is_exact() {
        let ir = module("module app.mc\nfn answer() -> i32 { return 42 }");
        let bytes = emit_elf_object(&ir, Target::X86_64).expect("elf object");

        // ELF64 header: ident, ET_REL/EM_X86_64, e_shoff, sizes, indices.
        assert_eq!(
            &bytes[0..16],
            &[0x7F, b'E', b'L', b'F', 2, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0]
        );
        assert_eq!(&bytes[16..20], &[1, 0, 62, 0], "e_type/e_machine");
        assert_eq!(&bytes[40..48], &160u64.to_le_bytes(), "e_shoff");
        assert_eq!(&bytes[52..54], &64u16.to_le_bytes(), "e_ehsize");
        assert_eq!(
            &bytes[58..64],
            &[64, 0, 5, 0, 2, 0],
            "shentsize/shnum/shstrndx"
        );

        // .text at 64, then .shstrtab, then .strtab, then .symtab at 112.
        assert_eq!(&bytes[64..70], &[0xB8, 0x2A, 0x00, 0x00, 0x00, 0xC3]);
        assert_eq!(
            &bytes[70..103],
            b"\x00.text\x00.shstrtab\x00.strtab\x00.symtab\x00"
        );
        assert_eq!(&bytes[103..111], b"\x00answer\x00");

        // .symtab: null symbol, then STB_GLOBAL/STT_FUNC `answer` at 0 size 6.
        assert!(bytes[112..136].iter().all(|byte| *byte == 0));
        assert_eq!(
            &bytes[136..160],
            &[1, 0, 0, 0, 0x12, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 6, 0, 0, 0, 0, 0, 0, 0]
        );

        // Section headers at 160: null, .text, .shstrtab, .strtab, .symtab.
        assert!(bytes[160..224].iter().all(|byte| *byte == 0));
        let text_section = &bytes[224..288];
        assert_eq!(&text_section[0..4], &1u32.to_le_bytes(), "sh_name .text");
        assert_eq!(&text_section[4..8], &1u32.to_le_bytes(), "SHT_PROGBITS");
        assert_eq!(&text_section[8..16], &6u64.to_le_bytes(), "ALLOC|EXEC");
        assert_eq!(&text_section[24..32], &64u64.to_le_bytes(), "sh_offset");
        assert_eq!(&text_section[32..40], &6u64.to_le_bytes(), "sh_size");
        assert_eq!(&text_section[48..56], &16u64.to_le_bytes(), "sh_addralign");

        let symtab_section = &bytes[416..480];
        assert_eq!(
            &symtab_section[0..4],
            &25u32.to_le_bytes(),
            "sh_name .symtab"
        );
        assert_eq!(&symtab_section[4..8], &2u32.to_le_bytes(), "SHT_SYMTAB");
        assert_eq!(
            &symtab_section[40..44],
            &3u32.to_le_bytes(),
            "sh_link .strtab"
        );
        assert_eq!(&symtab_section[44..48], &1u32.to_le_bytes(), "sh_info");
        assert_eq!(&symtab_section[56..64], &24u64.to_le_bytes(), "sh_entsize");

        // The .text bytes are exactly the raw single-function stream.
        assert_eq!(
            &bytes[64..70],
            &emit_object(&ir, Target::X86_64).expect("raw")[..]
        );
        assert_eq!(bytes.len(), 480, "deterministic total object size");
    }

    #[test]
    fn elf_object_multi_function_symbol_table_is_exact() {
        let source = "module app.mc\nfn one() -> i32 { return 1 }\nfn two() -> i32 { return 2 }";
        let ir = module(source);
        let bytes = emit_elf_object(&ir, Target::X86_64).expect("elf object");

        assert_eq!(&bytes[16..20], &[1, 0, 62, 0]);
        assert_eq!(&bytes[40..48], &192u64.to_le_bytes(), "e_shoff");
        assert_eq!(
            &bytes[64..76],
            &[0xB8, 1, 0, 0, 0, 0xC3, 0xB8, 2, 0, 0, 0, 0xC3],
            ".text holds both bodies in module order"
        );
        assert_eq!(&bytes[109..118], b"\x00one\x00two\x00", ".strtab");

        // Three symbols: null, `one` at offset 0 size 6, `two` at offset 6.
        assert!(bytes[120..144].iter().all(|byte| *byte == 0));
        assert_eq!(
            &bytes[144..168],
            &[1, 0, 0, 0, 0x12, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 6, 0, 0, 0, 0, 0, 0, 0]
        );
        assert_eq!(
            &bytes[168..192],
            &[5, 0, 0, 0, 0x12, 0, 1, 0, 6, 0, 0, 0, 0, 0, 0, 0, 6, 0, 0, 0, 0, 0, 0, 0]
        );
        assert_eq!(bytes.len(), 512, "deterministic total object size");
    }

    #[test]
    fn elf_object_aarch64_uses_em_aarch64() {
        let ir = module("module app.mc\nfn answer() -> i32 { return 42 }");
        let bytes = emit_elf_object(&ir, Target::AArch64).expect("elf object");
        assert_eq!(&bytes[16..20], &[1, 0, 183, 0], "e_type/e_machine");
        assert_eq!(
            &bytes[64..72],
            &[0x40, 0x05, 0x80, 0x52, 0xC0, 0x03, 0x5F, 0xD6]
        );
        assert_eq!(&bytes[40..48], &168u64.to_le_bytes(), "e_shoff");
        assert_eq!(bytes.len(), 488, "deterministic total object size");
    }

    #[test]
    fn elf_object_rejects_invalid_ir_and_bad_bodies() {
        let bad = hand_built(vec![Inst::Ret(Value::Temp(3))]);
        assert_eq!(
            emit_elf_object(&bad, Target::X86_64)
                .expect_err("verifier runs first")
                .code,
            "NS8100"
        );

        let not_a_constant_return = hand_built(vec![
            Inst::Const { dst: 0, value: 1 },
            Inst::Const { dst: 1, value: 2 },
            Inst::Add {
                dst: 2,
                lhs: Value::Temp(0),
                rhs: Value::Temp(1),
            },
            Inst::Ret(Value::Temp(2)),
        ]);
        assert_eq!(
            emit_elf_object(&not_a_constant_return, Target::AArch64)
                .expect_err("only constant returns are encoded")
                .code,
            "NS8001"
        );

        let empty = ModuleIr {
            name: "app.empty".to_owned(),
            functions: Vec::new(),
        };
        assert_eq!(
            emit_elf_object(&empty, Target::X86_64)
                .expect_err("no functions means no symbols")
                .code,
            "NS8001"
        );
    }

    #[test]
    fn elf_object_is_byte_identical_across_calls() {
        let source = "module app.mc\nfn answer() -> i32 { return -70000 }";
        let ir = module(source);
        for target in [Target::X86_64, Target::AArch64] {
            let first = emit_elf_object(&ir, target).expect("first");
            let second = emit_elf_object(&ir, target).expect("second");
            assert_eq!(first, second, "deterministic emission for {target:?}");
        }
    }
}
