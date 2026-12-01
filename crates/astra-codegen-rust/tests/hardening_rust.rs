//! Regression tests for the 1.4 adversarial-hardening gaps in the Rust
//! backend: hygiene, builtin shadowing, reserved names, generics, turbofish,
//! ranges, `main` validation, `io` signatures, `Never` bindings, char escapes,
//! and scoped items.

use std::process::Command;

use astra_capabilities::Mode;
use astra_codegen_rust::{GeneratedRust, IntegerPolicy, RustModule, generate};
use astra_core::checker::{CheckOptions, check_resolved};
use astra_core::edition::Edition;
use astra_core::parser::{ParseOptions, parse_with_options};
use astra_core::resolver::resolve_module;

fn compile(source: &str) -> Result<GeneratedRust, String> {
    compile_with_mode(source, Mode::Core)
}

fn compile_with_mode(source: &str, mode: Mode) -> Result<GeneratedRust, String> {
    let rust_module = checked_module(source, mode)?;
    generate(&rust_module).map_err(|error| format!("{}: {}", error.code, error.message))
}

fn checked_module(source: &str, mode: Mode) -> Result<RustModule, String> {
    let module = parse_with_options(
        source,
        ParseOptions {
            edition: Edition::V0_2,
        },
    )
    .map_err(|error| format!("parse failed: {error:?}"))?;
    let resolved = resolve_module(&module).map_err(|error| format!("resolve failed: {error:?}"))?;
    let checked = check_resolved(
        &module,
        &resolved,
        CheckOptions::new(mode).with_edition(Edition::V0_2),
    )
    .map_err(|error| format!("type check failed: {error:?}"))?;
    Ok(RustModule {
        name: checked.module.name.clone(),
        ast: module,
        hir: checked.module,
        annotations: checked.annotations,
        manual_memory_scopes: checked.manual_memory_scopes,
        integer_policy: IntegerPolicy::Wrapping,
    })
}

fn emit(source: &str) -> GeneratedRust {
    compile(source).expect("emission should succeed")
}

fn reject_code(source: &str, code: &str, fragment: &str) {
    let error = compile(source).expect_err("emission should be rejected");
    assert!(error.contains(code), "expected {code}, got: {error}");
    assert!(
        error.contains(fragment),
        "expected '{fragment}' in diagnostic, got: {error}"
    );
}

fn rustc_build(generated: &GeneratedRust) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("temp dir");
    let source = dir.path().join("main.rs");
    let exe = dir.path().join(if cfg!(windows) {
        "program.exe"
    } else {
        "program"
    });
    std::fs::write(&source, &generated.source).expect("write source");
    let build = Command::new("rustc")
        .arg("--edition")
        .arg("2021")
        .arg("-A")
        .arg("warnings")
        .arg("-o")
        .arg(&exe)
        .arg(&source)
        .output()
        .expect("rustc should start");
    assert!(
        build.status.success(),
        "rustc rejected generated source:\n{}",
        String::from_utf8_lossy(&build.stderr)
    );
    dir
}

fn rustc_run(generated: &GeneratedRust) -> (String, i32) {
    let dir = rustc_build(generated);
    let exe = dir.path().join(if cfg!(windows) {
        "program.exe"
    } else {
        "program"
    });
    let run = Command::new(&exe).output().expect("program should run");
    (
        String::from_utf8_lossy(&run.stdout).into_owned(),
        run.status.code().unwrap_or(-1),
    )
}

#[test]
fn generated_temporaries_are_hygienic_against_user_names() {
    let generated = emit(
        "pub fn main() -> i32 {\n\
            let __astra_tmp_1 = 7\n\
            let map = {\"a\": 1}\n\
            println(__astra_tmp_1)\n\
            println(map.get(\"a\").unwrap())\n\
            return 0\n\
         }",
    );
    let source = &generated.source;
    // The user's binding is preserved and the map literal's generated binding
    // skipped over the collision instead of shadowing it.
    assert!(source.contains("let __astra_tmp_1: i32 = 7"), "{source}");
    assert!(source.contains("let mut __astra_tmp_2"), "{source}");
    assert!(!source.contains("let mut __astra_tmp_1"), "{source}");
    let (stdout, code) = rustc_run(&generated);
    assert_eq!(stdout, "7\n1\n");
    assert_eq!(code, 0);
}

#[test]
fn user_println_shadows_the_host_builtin() {
    let generated = emit(
        "fn println(value: i32) -> i32 { return value + 1 }\n\
         pub fn main() -> i32 {\n\
            println(41)\n\
            return 0\n\
         }",
    );
    assert!(
        !generated.source.contains("astra_rt::println"),
        "user println must not be lowered to the runtime helper:\n{}",
        generated.source
    );
    assert!(
        generated.source.contains("fn println(value: i32) -> i32"),
        "{}",
        generated.source
    );
    let (_, code) = rustc_run(&generated);
    assert_eq!(code, 0);
}

#[test]
fn user_dbg_resolves_instead_of_being_rejected() {
    let generated = emit(
        "fn dbg(value: i32) -> i32 { return value }\n\
         pub fn main() -> i32 {\n\
            println(dbg(3))\n\
            return 0\n\
         }",
    );
    let (stdout, code) = rustc_run(&generated);
    assert_eq!(stdout, "3\n");
    assert_eq!(code, 0);
}

#[test]
fn local_shadowing_does_not_leak_into_builtin_calls() {
    let generated = emit(
        "fn other() -> i32 {\n\
            let println = 1\n\
            return println\n\
         }\n\
         pub fn main() -> i32 {\n\
            println(7)\n\
            return other()\n\
         }",
    );
    let (stdout, code) = rustc_run(&generated);
    assert_eq!(stdout, "7\n");
    assert_eq!(code, 1);
}

#[test]
fn undefined_dbg_is_still_rejected_with_a_stable_code() {
    reject_code(
        "pub fn main() -> i32 { dbg(1); return 0 }",
        "NS8021",
        "dbg is not supported",
    );
}

#[test]
fn reserved_runtime_and_wrapper_names_are_rejected() {
    reject_code(
        "struct String { value: i32 }\npub fn main() -> i32 { return 0 }",
        "NS8001",
        "'String' is reserved",
    );
    reject_code(
        "fn astra_main() -> i32 { return 0 }\npub fn main() -> i32 { return 0 }",
        "NS8001",
        "'astra_main' is reserved",
    );
    let error = compile_with_mode(
        "foreign module astra_rt { fn value() -> i32 }\npub fn main() -> i32 { return 0 }",
        Mode::System,
    )
    .expect_err("the astra_rt foreign module must be rejected");
    assert!(error.contains("NS8001"), "{error}");
    assert!(error.contains("reserved"), "{error}");
}

#[test]
fn generic_pass_through_still_emits() {
    let generated = emit(
        "fn identity<T>(value: T) -> T { return value }\n\
         pub fn main() -> i32 {\n\
            println(identity(7))\n\
            return 0\n\
         }",
    );
    let (stdout, code) = rustc_run(&generated);
    assert_eq!(stdout, "7\n");
    assert_eq!(code, 0);
}

#[test]
fn trait_dependent_generic_bodies_are_rejected() {
    reject_code(
        "fn show<T>(value: T) -> T { println(value); return value }\n\
         pub fn main() -> i32 { return 0 }",
        "NS8021",
        "cannot infer trait bounds",
    );
}

#[test]
fn explicit_type_arguments_become_turbofish() {
    let generated = emit(
        "struct Wrapper<T> { value: T }\n\
         fn identity<T>(value: T) -> T { return value }\n\
         pub fn main() -> i32 {\n\
            let number = identity::<i32>(7)\n\
            let wrapped: Wrapper<i32> = Wrapper::<i32> { value: number }\n\
            let absent: Option<i32> = None::<i32>\n\
            println(wrapped.value)\n\
            println(absent.is_some())\n\
            return 0\n\
         }",
    );
    let source = &generated.source;
    assert!(source.contains("identity::<i32>(7)"), "{source}");
    assert!(source.contains("Wrapper::<i32> {"), "{source}");
    assert!(source.contains("None::<i32>"), "{source}");
    let (stdout, code) = rustc_run(&generated);
    assert_eq!(stdout, "7\nfalse\n");
    assert_eq!(code, 0);
}

#[test]
fn range_values_outside_for_loops_are_rejected() {
    reject_code(
        "pub fn main() -> i32 { let bounds = 0..3; return 0 }",
        "NS8021",
        "range values",
    );
}

#[test]
fn loops_still_accept_ranges() {
    let generated = emit(
        "pub fn main() -> i32 {\n\
            let mut total = 0\n\
            for value in 0..4 { total = total + value }\n\
            println(total)\n\
            return 0\n\
         }",
    );
    let (stdout, code) = rustc_run(&generated);
    assert_eq!(stdout, "6\n");
    assert_eq!(code, 0);
}

#[test]
fn main_with_error_effect_or_bad_return_is_rejected() {
    reject_code(
        "pub fn main() -> i32 ! ParseIntError { return 0 }",
        "NS8001",
        "error effect",
    );
    reject_code(
        "pub fn main() -> str { return \"oops\" }",
        "NS8001",
        "main must take no parameters",
    );
}

#[test]
fn duplicate_main_is_rejected_at_the_backend_boundary() {
    // The resolver rejects a second `main` in source, so construct the
    // boundary payload directly to confirm the backend validates it too.
    let mut rust_module =
        checked_module("pub fn main() -> i32 { return 0 }", Mode::Core).expect("checked module");
    let main_item = rust_module.ast.items[0].clone();
    rust_module.ast.items.push(main_item);
    let error = generate(&rust_module).expect_err("duplicate main must be rejected");
    assert_eq!(error.code, "NS8001");
    assert!(error.message.contains("exactly once"), "{}", error.message);
}

#[test]
fn io_wrappers_honor_their_declared_signatures() {
    let generated = compile_with_mode(
        "foreign module io {\n\
            fn read_line() -> str\n\
            fn read_int() -> i32 ! ParseIntError\n\
         }\n\
         pub fn main() -> i32 {\n\
            let value = io.read_line()\n\
            println(value)\n\
            return 0\n\
         }",
        Mode::System,
    )
    .expect("valid io signatures should emit");
    let source = &generated.source;
    assert!(source.contains("pub fn read_line() -> String"), "{source}");
    assert!(
        source.contains("pub fn read_int() -> Result<i32, astra_rt::ParseIntError>"),
        "{source}"
    );

    let error = compile_with_mode(
        "foreign module io { fn read_int() -> str ! ParseIntError }\n\
         pub fn main() -> i32 { return 0 }",
        Mode::System,
    )
    .expect_err("mismatched io.read_int signature must be rejected");
    assert!(error.contains("NS8021"), "{error}");
    assert!(error.contains("io.read_int"), "{error}");

    let error = compile_with_mode(
        "foreign module io { fn read_line() -> str ! ParseIntError }\n\
         pub fn main() -> i32 { return 0 }",
        Mode::System,
    )
    .expect_err("mismatched io.read_line error set must be rejected");
    assert!(error.contains("NS8021"), "{error}");
    assert!(error.contains("io.read_line"), "{error}");
}

#[test]
fn never_typed_bindings_omit_the_never_annotation() {
    let generated = emit(
        "pub fn main() -> i32 {\n\
            let diverging = panic(\"unreachable\")\n\
            return 0\n\
         }",
    );
    assert!(
        !generated.source.contains("let diverging: !"),
        "generated `let x: !` is not valid Rust:\n{}",
        generated.source
    );
    rustc_build(&generated);
}

#[test]
fn explicit_never_types_are_rejected() {
    reject_code(
        "fn diverge() -> Never { panic(\"stop\") }\npub fn main() -> i32 { return 0 }",
        "NS8001",
        "never type",
    );
}

#[test]
fn character_literals_escape_control_characters() {
    let generated = emit(
        "pub fn main() -> i32 {\n\
            let esc = '\\u{1b}'\n\
            println(esc)\n\
            return 0\n\
         }",
    );
    assert!(
        generated.source.contains("'\\u{1b}'"),
        "{}",
        generated.source
    );
    let (stdout, code) = rustc_run(&generated);
    assert_eq!(stdout, "\u{1b}\n");
    assert_eq!(code, 0);
}

#[test]
fn main_inside_a_scoped_item_is_reexported_for_the_wrapper() {
    let generated = emit(
        "@mode(core) {\n\
            pub fn main() -> i32 {\n\
                println(5)\n\
                return 0\n\
            }\n\
         }",
    );
    let source = &generated.source;
    assert!(
        source.contains("pub use __astra_scope_1::astra_main;"),
        "{source}"
    );
    let (stdout, code) = rustc_run(&generated);
    assert_eq!(stdout, "5\n");
    assert_eq!(code, 0);
}

#[test]
fn scoped_items_emit_separate_modules() {
    let generated = emit(
        "fn outer() -> i32 { return 6 }\n\
         @mode(core) { fn helper() -> i32 { return outer() + 1 } }\n\
         pub fn main() -> i32 { return 0 }",
    );
    let source = &generated.source;
    assert!(source.contains("mod __astra_scope_1"), "{source}");
    assert!(source.contains("use super::*;"), "{source}");
    rustc_build(&generated);
}
