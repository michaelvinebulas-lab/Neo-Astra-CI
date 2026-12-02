#![allow(clippy::all)]
//! Public-API regression tests for the machine-code backend.
//!
//! These run through `astra_codegen_mc`'s exported surface only (no `super::`
//! access) and assert exact bytes plus stable rejections. The AArch64 decoder
//! below independently reconstructs `w0` from the emitted MOVZ/MOVN/MOVK
//! stream, so a wrong immediate encoding fails even when the byte length is
//! right.

use astra_codegen_mc::{
    emit_elf_object, emit_object, emit_text, lower, FunctionIr, Inst, ModuleIr, Target, Value,
};
use astra_core::parser::parse;

fn lower_source(source: &str) -> ModuleIr {
    let ast = parse(source).expect("parse");
    lower(&ast).expect("lower")
}

/// Constants that exercise every immediate encoding boundary on both targets.
const CONSTANTS: &[i32] = &[
    0,
    1,
    42,
    -42,
    -1,
    i16::MAX as i32, // 32767: top of the single MOVZ/MOVN range
    i16::MIN as i32, // -32768: MOVN range
    32768,           // positive, needs MOVZ+MOVK
    65535,           // largest 16-bit immediate
    65536,           // first value needing MOVZ+MOVK
    70000,           // wide positive
    -65536,          // last MOVN value (imm16 = 0xFFFF)
    -65537,          // first wide negative
    -70000,          // wide negative
    i32::MAX,        // 0x7FFF_FFFF
    i32::MIN,        // 0x8000_0000
];

fn decode_x86_64(bytes: &[u8]) -> i32 {
    assert_eq!(bytes.len(), 6, "mov eax,imm32; ret is 6 bytes: {bytes:?}");
    assert_eq!(bytes[0], 0xB8, "expected mov eax, imm32");
    assert_eq!(bytes[5], 0xC3, "expected ret");
    i32::from_le_bytes([bytes[1], bytes[2], bytes[3], bytes[4]])
}

/// Replays MOVZ/MOVN/MOVK on `w0` and returns the materialised i32.
fn decode_aarch64(bytes: &[u8]) -> i32 {
    assert_eq!(bytes.len() % 4, 0, "AArch64 instructions are 4 bytes");
    let mut w0: u32 = 0;
    let mut seen_ret = false;
    for chunk in bytes.as_chunks::<4>().0 {
        let word = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        if word == 0xD65F_03C0 {
            seen_ret = true;
            break;
        }
        let shift = ((word >> 21) & 0x3) * 16;
        let imm16 = (word >> 5) & 0xFFFF;
        match word & 0x7F80_0000 {
            0x5280_0000 => w0 = imm16 << shift,    // movz
            0x1280_0000 => w0 = !(imm16 << shift), // movn
            0x7280_0000 => {
                // movk keeps every other halfword
                let mask = !(0xFFFFu32 << shift);
                w0 = (w0 & mask) | (imm16 << shift);
            }
            other => panic!("unexpected AArch64 instruction {other:#010x}"),
        }
    }
    assert!(seen_ret, "emitted code must end with ret");
    w0 as i32
}

#[test]
fn constant_functions_round_trip_through_both_encoders() {
    for &constant in CONSTANTS {
        let source = format!("module app.mc\nfn answer() -> i32 {{ return {constant} }}");
        let ir = lower_source(&source);

        let x86 = emit_object(&ir, Target::X86_64).expect("x86_64 object");
        assert_eq!(
            decode_x86_64(&x86),
            constant,
            "x86_64 must materialise {constant}"
        );

        let arm = emit_object(&ir, Target::AArch64).expect("aarch64 object");
        assert_eq!(
            decode_aarch64(&arm),
            constant,
            "aarch64 must materialise {constant}"
        );
    }
}

#[test]
fn golden_bytes_for_documented_examples() {
    let ir = lower_source("module app.mc\nfn answer() -> i32 { return 42 }");
    assert_eq!(
        emit_object(&ir, Target::X86_64).expect("object"),
        [0xB8, 0x2A, 0x00, 0x00, 0x00, 0xC3]
    );
    assert_eq!(
        emit_object(&ir, Target::AArch64).expect("object"),
        [0x40, 0x05, 0x80, 0x52, 0xC0, 0x03, 0x5F, 0xD6]
    );

    let listing = emit_text(&ir, Target::AArch64).expect("listing");
    assert_eq!(
        listing,
        "; astra-codegen-mc | target aarch64-unknown-none | app.mc\n\
         \n\
         answer:\n\
         \x20 0 = const 42\n\
         \x20 ret %0 (w0)\n"
    );
}

#[test]
fn rejections_are_stable() {
    let cases: &[(&str, &str, &str)] = &[
        (
            "parameters",
            "module app.mc\nfn bad(x: i32) -> i32 { return 0 }",
            "parameter",
        ),
        (
            "non-i32 parameter",
            "module app.mc\nfn bad(x: u8) -> i32 { return 0 }",
            "parameter",
        ),
        (
            "non-i32 return",
            "module app.mc\nfn bad() -> i64 { return 0 }",
            "i32 return types",
        ),
        (
            "non-i32 local",
            "module app.mc\nfn bad() -> i32 { let x: bool = true\n return 0 }",
            "i32 local types",
        ),
        (
            "out-of-range constant",
            "module app.mc\nfn bad() -> i32 { return 4294967296 }",
            "does not fit in i32",
        ),
        (
            "non-constant return",
            "module app.mc\nfn bad() -> i32 { return missing }",
            "constant returns",
        ),
        ("empty module", "module app.mc", "at least one function"),
    ];
    for (name, source, needle) in cases {
        let ast = parse(source).expect("parse");
        let error = lower(&ast).expect_err("{name} must be rejected");
        assert_eq!(error.code, "NS8001", "{name}: {error:?}");
        assert!(
            error.message.contains(needle),
            "{name}: {} did not contain {needle:?}",
            error.message
        );
    }
}

#[test]
fn multi_function_modules_are_rejected_for_the_raw_stream_only() {
    let source = "module app.mc\nfn one() -> i32 { return 1 }\nfn two() -> i32 { return 2 }";
    let ir = lower_source(source);

    let raw = emit_object(&ir, Target::X86_64).expect_err("no symbol table");
    assert_eq!(raw.code, "NS8001");
    assert!(raw.message.contains("symbol table"), "{}", raw.message);

    // The ELF object does have a symbol table, so it accepts the module.
    let elf = emit_elf_object(&ir, Target::X86_64).expect("elf object");
    assert_eq!(&elf[0..4], b"\x7FELF");
    assert!(elf.windows(4).any(|window| window == b"one\x00"));
    assert!(elf.windows(4).any(|window| window == b"two\x00"));
}

#[test]
fn elf_objects_carry_the_right_machine_and_text() {
    let ir = lower_source("module app.mc\nfn answer() -> i32 { return -1 }");
    for (target, machine) in [(Target::X86_64, 62u16), (Target::AArch64, 183u16)] {
        let elf = emit_elf_object(&ir, target).expect("elf object");
        assert_eq!(&elf[0..4], b"\x7FELF");
        assert_eq!(elf[4], 2, "ELFCLASS64");
        assert_eq!(elf[5], 1, "little endian");
        assert_eq!(u16::from_le_bytes([elf[16], elf[17]]), 1, "ET_REL");
        assert_eq!(
            u16::from_le_bytes([elf[18], elf[19]]),
            machine,
            "e_machine for {target:?}"
        );
        // The .text bytes are the raw instruction stream.
        let raw = emit_object(&ir, target).expect("raw bytes");
        assert!(
            elf.windows(raw.len()).any(|window| window == &raw[..]),
            "ELF .text must contain the raw stream for {target:?}"
        );
    }
}

#[test]
fn emit_text_verifies_ir_before_emitting() {
    // Hand-built IR that bypasses `lower` must be rejected, not listed.
    let undefined = ModuleIr {
        name: "app.bad".to_owned(),
        functions: vec![FunctionIr {
            name: "bad".to_owned(),
            parameters: 0,
            instructions: vec![Inst::Ret(Value::Temp(3))],
        }],
    };
    for target in [Target::X86_64, Target::AArch64] {
        let error = emit_text(&undefined, target).expect_err("listings must verify IR first");
        assert_eq!(error.code, "NS8100", "{target:?}: {error:?}");
    }

    let duplicate = ModuleIr {
        name: "app.bad".to_owned(),
        functions: vec![FunctionIr {
            name: "bad".to_owned(),
            parameters: 0,
            instructions: vec![
                Inst::Const { dst: 0, value: 1 },
                Inst::Const { dst: 0, value: 2 },
                Inst::Ret(Value::Temp(0)),
            ],
        }],
    };
    assert_eq!(
        emit_text(&duplicate, Target::X86_64)
            .expect_err("duplicate SSA definitions must be rejected")
            .code,
        "NS8100"
    );

    // A valid module still lists, naming the documented return register.
    let ok = lower_source("module app.mc\nfn answer() -> i32 { return 42 }");
    assert!(emit_text(&ok, Target::X86_64)
        .expect("listing")
        .contains("ret %0 (rax)"));
}

#[test]
fn duplicate_let_bindings_use_the_most_recent_binding() {
    let ir = lower_source(
        "module app.mc\nfn answer() -> i32 {\n let x = 1\n let x = 41\n return x + 1\n}",
    );
    // The shadowing `x = 41` must win: the folded return is 42, not 2.
    assert_eq!(
        emit_object(&ir, Target::X86_64).expect("object"),
        [0xB8, 42, 0x00, 0x00, 0x00, 0xC3]
    );
    assert!(emit_text(&ir, Target::AArch64)
        .expect("listing")
        .contains("0 = const 42"));
}

#[test]
fn integer_policy_is_unobservable_for_pure_constants() {
    // Checked folding: expressions whose result would depend on the
    // wrapping/safe/arbitrary policy are rejected instead of folded, and
    // there is no policy knob in this backend to disagree with them.
    for source in [
        "module app.mc\nfn bad() -> i32 { return 9223372036854775807 + 1 }",
        "module app.mc\nfn bad() -> i32 { return 1 / 0 }",
        "module app.mc\nfn bad() -> i32 { return 1 +% 1 }",
    ] {
        let error = lower(&parse(source).expect("parse"))
            .expect_err("policy-dependent folding must be rejected");
        assert_eq!(error.code, "NS8001", "{source}: {error:?}");
    }

    // Out-of-range shifts are rejected too (shifts parse in edition 0.2).
    let shift = astra_core::parser::parse_with_options(
        "module app.mc\nfn bad() -> i32 { return 1 << 64 }",
        astra_core::parser::ParseOptions {
            edition: astra_core::edition::Edition::V0_2,
        },
    )
    .expect("parse");
    assert_eq!(
        lower(&shift)
            .expect_err("policy-dependent folding must be rejected")
            .code,
        "NS8001"
    );

    // A policy-independent constant folds to the same bytes on both targets.
    let ir = lower_source("module app.mc\nfn answer() -> i32 { return 2 * 3 + 4 }");
    assert_eq!(
        emit_object(&ir, Target::X86_64).expect("x86_64 object"),
        [0xB8, 10, 0x00, 0x00, 0x00, 0xC3]
    );
    assert_eq!(
        emit_object(&ir, Target::AArch64).expect("aarch64 object"),
        [0x40, 0x01, 0x80, 0x52, 0xC0, 0x03, 0x5F, 0xD6]
    );
}
