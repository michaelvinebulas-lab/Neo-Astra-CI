//! Emission tests for the C17 backend.
//!
//! Each test:
//!  1. Parses + resolves + type-checks a minimal `.ns` snippet through the
//!     shared `astra-core` frontend (never re-parses in the backend itself).
//!  2. Calls `astra_codegen_c::generate` to produce a C translation unit.
//!  3. Asserts structural properties of the output (presence of expected
//!     identifiers, types, and patterns).
//!  4. Where `clang` is available on the machine, compiles the output with
//!     `-std=c17 -ffreestanding -Wall -c` to confirm it is valid C17 (no
//!     linker or libc needed).
//!
//! The clang path is probed once; if absent the compile-check is skipped and
//! the test still passes (the structural check alone guards correctness).

use std::path::PathBuf;

use astra_capabilities::Mode;
use astra_codegen_c::{CModule, EmitKind, IntegerPolicy, ProjectEntry, generate};
use astra_core::checker::{CheckOptions, check_resolved};
use astra_core::edition::Edition;
use astra_core::parser::{ParseOptions, parse, parse_with_options};
use astra_core::resolver::resolve_module;
use astra_core::type_surface::{ProjectModule, check_module_graph};

// Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬ helpers Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬

fn compile_and_emit(source: &str) -> String {
    compile_and_emit_mode(source, Mode::Core)
}

fn compile_and_emit_mode(source: &str, mode: Mode) -> String {
    let module = parse(source).expect("parse failed");
    let resolved = resolve_module(&module).expect("resolve failed");
    let checked =
        check_resolved(&module, &resolved, CheckOptions::new(mode)).expect("type check failed");
    let c_module = CModule {
        name: checked.module.name.clone(),
        ast: module,
        hir: checked.module,
        annotations: checked.annotations,
        manual_memory_scopes: checked.manual_memory_scopes,
        integer_policy: IntegerPolicy::Wrapping,
    };
    let generated = generate(&c_module).expect("C generation failed");
    generated.source
}

fn compile_and_emit_v02(source: &str) -> String {
    let module = parse_with_options(
        source,
        ParseOptions {
            edition: Edition::V0_2,
        },
    )
    .expect("parse failed");
    let resolved = resolve_module(&module).expect("resolve failed");
    let checked = check_resolved(
        &module,
        &resolved,
        CheckOptions::new(Mode::Core).with_edition(Edition::V0_2),
    )
    .expect("type check failed");
    let c_module = CModule {
        name: checked.module.name.clone(),
        ast: module,
        hir: checked.module,
        annotations: checked.annotations,
        manual_memory_scopes: checked.manual_memory_scopes,
        integer_policy: IntegerPolicy::Wrapping,
    };
    generate(&c_module).expect("C generation failed").source
}

/// Returns the path to clang if available, or None.
fn clang_path() -> Option<PathBuf> {
    // Try the known Windows LLVM install first, then PATH.
    resolve_tool([
        "C:\\Program Files\\LLVM\\bin\\clang.exe",
        "clang",
        "clang-19",
        "clang-18",
    ])
}

fn tool_path(candidate: &str) -> Option<PathBuf> {
    let path = PathBuf::from(candidate);
    if path.exists() {
        return Some(path);
    }
    if let Ok(output) = std::process::Command::new(candidate)
        .arg("--version")
        .output()
        && output.status.success()
    {
        return Some(PathBuf::from(candidate));
    }
    None
}

fn resolve_tool<const N: usize>(candidates: [&str; N]) -> Option<PathBuf> {
    candidates.iter().find_map(|candidate| tool_path(candidate))
}

/// Returns a compiler that can build a *hosted* program (libc headers and a
/// linker), or None. clang on a Windows host without an SDK cannot do this even
/// though it can compile freestanding objects, so the probe is a real compile.
fn hosted_compiler() -> Option<PathBuf> {
    for candidate in [
        "C:\\Program Files\\LLVM\\bin\\clang.exe",
        "clang",
        "gcc",
        "cc",
    ] {
        if let Some(path) = tool_path(candidate)
            && hosted_probe(&path)
        {
            return Some(path);
        }
    }
    None
}

fn hosted_probe(compiler: &std::path::Path) -> bool {
    let Ok(dir) = tempfile::tempdir() else {
        return false;
    };
    let probe = dir.path().join("probe.c");
    let obj = dir.path().join("probe.o");
    if std::fs::write(&probe, "#include <stdio.h>\nint main(void) { return 0; }\n").is_err() {
        return false;
    }
    std::process::Command::new(compiler)
        .args(["-std=c17", "-c", "-o"])
        .arg(&obj)
        .arg(&probe)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// Writes the generated C + runtime header to a temp dir, compiles it
/// freestanding (no libc), and returns the clang exit status + stderr.
/// Returns `None` if clang is not available (test skips the check).
fn clang_check(c_source: &str) -> Option<(bool, String)> {
    let clang = clang_path()?;
    let dir = tempfile::tempdir().expect("tempdir");
    let src_path = dir.path().join("module.c");
    std::fs::write(&src_path, c_source).expect("write");
    let output = std::process::Command::new(&clang)
        .args([
            "-std=c17",
            "-ffreestanding",
            "-Wall",
            "-Wno-unused-variable",
            "-c",
            "-o",
        ])
        .arg(dir.path().join("out.o"))
        .arg(&src_path)
        .output()
        .expect("clang failed to start");
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    Some((output.status.success(), stderr))
}

fn assert_clang_ok(c_source: &str) {
    if let Some((ok, stderr)) = clang_check(c_source) {
        assert!(
            ok,
            "clang rejected the generated C:\n{stderr}\n\nSource:\n{c_source}"
        );
    }
}

/// Compiles the generated C + host shim into an executable, runs it, and
/// returns (success, stdout, stderr).
/// Returns `None` when no hosted-capable compiler is available.
fn hosted_build_and_run(c_source: &str) -> Option<(bool, String, String)> {
    hosted_build_and_run_with_env(c_source, &[])
}

/// Like [`hosted_build_and_run`], but runs the executable with extra
/// environment variables (used to turn on `ASTRA_GC_STRESS`).
fn hosted_build_and_run_with_env(
    c_source: &str,
    env: &[(&str, &str)],
) -> Option<(bool, String, String)> {
    let compiler = hosted_compiler()?;
    let dir = tempfile::tempdir().expect("tempdir");
    let src_path = dir.path().join("module.c");
    let host_path = dir.path().join("astra_host.c");
    let exe_path = dir.path().join("prog.exe");
    std::fs::write(&src_path, c_source).expect("write module.c");
    std::fs::write(&host_path, astra_codegen_c::runtime::host_shim()).expect("write astra_host.c");
    let output = std::process::Command::new(&compiler)
        .args(["-std=c17", "-Wall", "-Wno-unused-variable", "-o"])
        .arg(&exe_path)
        .arg(&src_path)
        .arg(&host_path)
        .output()
        .expect("hosted compiler failed to link");
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
        return Some((false, String::new(), stderr));
    }
    let mut run = std::process::Command::new(&exe_path);
    for (key, value) in env {
        run.env(key, value);
    }
    let run_output = run.output().expect("failed to run compiled executable");
    let stdout = String::from_utf8_lossy(&run_output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&run_output.stderr).into_owned();
    Some((run_output.status.success(), stdout, stderr))
}

/// Builds one emitted library module plus a hand-written C consumer as a single
/// hosted program, runs it, and returns (success, stdout, stderr). Used by the
/// GC-001 Â§5.8 boundary tests, where the consumer holds a returned managed
/// value across an explicit collection.
/// Returns `None` when no hosted-capable compiler is available.
fn hosted_build_library_and_consumer(
    emitted: &[(String, String, Option<String>)],
    module_key: &str,
    consumer: &str,
) -> Option<(bool, String, String)> {
    let compiler = hosted_compiler()?;
    let dir = tempfile::tempdir().expect("tempdir");
    let stem = module_key
        .strip_suffix(".ns")
        .unwrap_or(module_key)
        .replace(['/', '.', '-'], "_");
    let module_c = dir.path().join(format!("{stem}.c"));
    std::fs::write(&module_c, project_source(emitted, module_key)).expect("write module");
    std::fs::write(
        dir.path().join(format!("{stem}.h")),
        project_header(emitted, module_key),
    )
    .expect("write header");
    let consumer_c = dir.path().join("consumer.c");
    std::fs::write(&consumer_c, consumer).expect("write consumer");
    let host_c = dir.path().join("astra_host.c");
    std::fs::write(&host_c, astra_codegen_c::runtime::host_shim()).expect("write host shim");
    let exe_path = dir.path().join("prog.exe");
    let output = std::process::Command::new(&compiler)
        .args(["-std=c17", "-Wall", "-Wno-unused-variable", "-I"])
        .arg(dir.path())
        .arg("-o")
        .arg(&exe_path)
        .arg(&module_c)
        .arg(&host_c)
        .arg(&consumer_c)
        .output()
        .expect("hosted compiler failed to start");
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
        return Some((false, String::new(), stderr));
    }
    let run_output = std::process::Command::new(&exe_path)
        .output()
        .expect("failed to run compiled executable");
    let stdout = String::from_utf8_lossy(&run_output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&run_output.stderr).into_owned();
    Some((run_output.status.success(), stdout, stderr))
}

/// Compiles a multi-module project (key Ã¢â€ â€™ source, in any order) through the
/// shared graph frontend and emits one translation unit per module.
///
/// Returns the emitted sources keyed by module, plus the header for each.
fn compile_project_and_emit(modules: &[(&str, &str)]) -> Vec<(String, String, Option<String>)> {
    try_compile_project(modules).expect("project generation failed")
}

/// Like [`compile_project_and_emit`] but surfaces the backend error instead of
/// panicking, so rejection tests can assert on the exact diagnostic code.
fn try_compile_project(
    modules: &[(&str, &str)],
) -> Result<Vec<(String, String, Option<String>)>, astra_codegen_c::BackendError> {
    try_compile_project_kind(modules, EmitKind::Executable)
}

/// Project emission for a specific artifact kind.
fn try_compile_project_kind(
    modules: &[(&str, &str)],
    kind: EmitKind,
) -> Result<Vec<(String, String, Option<String>)>, astra_codegen_c::BackendError> {
    let project: Vec<ProjectModule> = modules
        .iter()
        .map(|(key, source)| ProjectModule {
            key: (*key).to_string(),
            source: parse(source).expect("parse failed"),
        })
        .collect();
    let graph = check_module_graph(&project, CheckOptions::new(Mode::Core));
    assert!(
        graph.is_ok(),
        "project type check failed: {:?}",
        graph.all_diagnostics()
    );

    let entries: Vec<ProjectEntry> = project
        .iter()
        .map(|pm| {
            let checked = graph.get(&pm.key).expect("module missing from graph");
            let dep_keys: Vec<String> = checked
                .module
                .imports
                .iter()
                .map(|imp| imp.module.clone())
                .collect();
            ProjectEntry {
                module: CModule {
                    name: checked.module.name.clone(),
                    ast: pm.source.clone(),
                    hir: checked.module.clone(),
                    annotations: checked.annotations.clone(),
                    manual_memory_scopes: checked.manual_memory_scopes.clone(),
                    integer_policy: IntegerPolicy::Wrapping,
                },
                key: pm.key.clone(),
                dep_keys,
            }
        })
        .collect();

    let generated = astra_codegen_c::generate_project_with_kind(&entries, kind)?;
    Ok(entries
        .iter()
        .zip(generated.iter())
        .map(|(entry, out)| (entry.key.clone(), out.source.clone(), out.header.clone()))
        .collect())
}

/// Returns the emitted translation unit for module `key`.
fn project_source<'a>(emitted: &'a [(String, String, Option<String>)], key: &str) -> &'a str {
    &emitted
        .iter()
        .find(|(k, _, _)| k == key)
        .unwrap_or_else(|| panic!("module '{key}' not emitted"))
        .1
}

/// Returns the emitted public header for module `key`.
fn project_header<'a>(emitted: &'a [(String, String, Option<String>)], key: &str) -> &'a str {
    emitted
        .iter()
        .find(|(k, _, _)| k == key)
        .unwrap_or_else(|| panic!("module '{key}' not emitted"))
        .2
        .as_deref()
        .expect("module has no header")
}

/// Writes every emitted module and header, then compiles each module as its own
/// translation unit with clang. Pins header/runtime typedef ordering, which a
/// single-file check cannot catch (a dependency header re-includes the runtime
/// header).
fn assert_project_compiles(emitted: &[(String, String, Option<String>)]) {
    let Some(clang) = clang_path() else {
        return;
    };
    let dir = tempfile::tempdir().expect("tempdir");
    let stem_of = |key: &str| {
        key.strip_suffix(".ns")
            .unwrap_or(key)
            .replace(['/', '.', '-'], "_")
    };
    for (key, source, header) in emitted {
        let stem = stem_of(key);
        if let Some(header) = header {
            std::fs::write(dir.path().join(format!("{stem}.h")), header).expect("write header");
        }
        std::fs::write(dir.path().join(format!("{stem}.c")), source).expect("write source");
    }
    for (key, _, _) in emitted {
        let stem = stem_of(key);
        let output = std::process::Command::new(&clang)
            .args([
                "-std=c17",
                "-ffreestanding",
                "-Wall",
                "-Wno-unused-variable",
                "-I",
            ])
            .arg(dir.path())
            .arg("-c")
            .arg(dir.path().join(format!("{stem}.c")))
            .arg("-o")
            .arg(dir.path().join(format!("{stem}.o")))
            .output()
            .expect("clang failed to start");
        assert!(
            output.status.success(),
            "clang rejected module '{key}':\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

// Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬ tests Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬

#[test]
fn empty_module_emits_valid_header() {
    let out = compile_and_emit("module test.empty\n");
    assert!(out.contains("stdint.h"), "missing stdint include");
    assert!(out.contains("stdbool.h"), "missing stdbool include");
    assert!(out.contains("NS_Unit"), "missing NS_Unit typedef");
    assert_clang_ok(&out);
}

#[test]
fn simple_fn_emits_prototype_and_definition() {
    let src = "module test.funcs\npub fn add(a: i32, b: i32) -> i32 { return a + b }\n";
    let out = compile_and_emit(src);
    assert!(
        out.contains("static int32_t ns_add(int32_t v_a, int32_t v_b)"),
        "{out}"
    );
    // Wrapping policy: signed add must use the helper, not raw `+`.
    assert!(out.contains("astra_add_i32"), "{out}");
    assert_clang_ok(&out);
}

#[test]
fn void_fn_emits_void_return() {
    let src = "pub fn say_hi() { println(\"hi\") }\n";
    let out = compile_and_emit(src);
    assert!(out.contains("static void ns_say_hi(void)"), "{out}");
    assert!(out.contains("astra_println_str"), "{out}");
    assert_clang_ok(&out);
}

#[test]
fn main_fn_emits_c_main() {
    let src = "pub fn main() { println(\"hello\") }\n";
    let out = compile_and_emit(src);
    assert!(out.contains("int main(void)"), "{out}");
    assert_clang_ok(&out);
}

#[test]
fn integer_literals_strip_underscores() {
    let src = "pub fn big() -> i32 { return 1_000_000 }\n";
    let out = compile_and_emit(src);
    assert!(out.contains("1000000"), "{out}");
    assert!(!out.contains("1_000"), "{out}");
    assert_clang_ok(&out);
}

#[test]
fn bool_literals_emit_c_booleans() {
    let src = "pub fn yes() -> bool { return true }\n";
    let out = compile_and_emit(src);
    assert!(out.contains("return true"), "{out}");
    assert_clang_ok(&out);
}

#[test]
fn string_literal_emits_ns_str() {
    let src = r#"pub fn greet() -> str { return "hello" }"#;
    let out = compile_and_emit(&format!("{src}\n"));
    assert!(out.contains("NS_Str"), "{out}");
    assert!(out.contains("\"hello\""), "{out}");
    assert_clang_ok(&out);
}

#[test]
fn constant_emits_static_const() {
    let src = "const ANSWER: i32 = 42\npub fn get() -> i32 { return ANSWER }\n";
    let out = compile_and_emit(src);
    assert!(
        out.contains("static const int32_t const_ANSWER = 42"),
        "{out}"
    );
    assert!(out.contains("const_ANSWER"), "{out}");
    assert_clang_ok(&out);
}

#[test]
fn let_binding_emits_local_var() {
    let src = "pub fn calc() -> i32 {\n  let x: i32 = 10\n  return x\n}\n";
    let out = compile_and_emit(src);
    assert!(out.contains("int32_t v_x = 10"), "{out}");
    assert_clang_ok(&out);
}

#[test]
fn if_else_emits_conditional() {
    let src = "pub fn abs(x: i32) -> i32 {\n  if x < 0 { return -x } else { return x }\n}\n";
    let out = compile_and_emit(src);
    assert!(out.contains("if ("), "{out}");
    assert_clang_ok(&out);
}
#[test]
fn while_loop_emits_while() {
    let src = "pub fn countdown(n: i32) {\n  let mut count: i32 = n\n  while count > 0 { count = count - 1 }\n}\n";
    let out = compile_and_emit(src);
    assert!(out.contains("while ("), "{out}");
    assert_clang_ok(&out);
}

#[test]
fn named_struct_emits_typedef_and_init() {
    let src = r#"
struct Point { x: i32, y: i32 }
pub fn make() -> Point { return Point { x: 1, y: 2 } }
"#;
    let out = compile_and_emit(src);
    assert!(out.contains("typedef struct"), "{out}");
    assert!(out.contains("int32_t x;"), "{out}");
    assert!(out.contains("NS_Point"), "{out}");
    assert!(out.contains(".x = 1"), "{out}");
    assert_clang_ok(&out);
}

#[test]
fn enum_emits_tag_enum_and_union() {
    let src = r#"
enum Color { Red, Green, Blue }
pub fn red() -> Color { return Color.Red }
"#;
    let out = compile_and_emit(src);
    assert!(out.contains("typedef enum"), "{out}");
    assert!(out.contains("NS_Color_TAG_Red"), "{out}");
    assert!(out.contains("typedef struct"), "{out}");
    assert!(out.contains("union"), "{out}");
    assert_clang_ok(&out);
}

#[test]
fn option_some_none_emit_tagged_struct() {
    let src = "pub fn wrap(x: i32) -> Option<i32> { return Some(x) }\n";
    let out = compile_and_emit(src);
    assert!(out.contains("NS_Option_i32"), "{out}");
    assert!(out.contains(".some = true"), "{out}");
    assert_clang_ok(&out);
}

#[test]
fn result_ok_err_emit_tagged_struct() {
    let src = r#"
struct ParseError { msg: str }
pub fn parse(s: str) -> i32 ! ParseError {
  if s.is_empty() { return !ParseError { msg: "empty" } }
  return 0
}
"#;
    let out = compile_and_emit(src);
    assert!(out.contains("NS_Result_"), "{out}");
    assert!(out.contains(".ok = true"), "{out}");
    assert!(out.contains(".ok = false"), "{out}");
    assert_clang_ok(&out);
}

#[test]
fn error_propagation_emits_early_return() {
    let src = r#"
struct E { msg: str }
fn inner() -> i32 ! E { return 1 }
pub fn outer() -> i32 ! E {
  let v = inner()!
  return v
}
"#;
    let out = compile_and_emit(src);
    // The `!` propagator must emit an early-return on failure.
    assert!(out.contains("if (!"), "{out}");
    assert!(out.contains("return"), "{out}");
    assert_clang_ok(&out);
}

#[test]
fn match_on_bool_emits_if_chain() {
    let src = "pub fn describe(b: bool) -> i32 {\n  return match b {\n    true => 1\n    _ => 0\n  }\n}\n";
    let out = compile_and_emit(src);
    assert!(out.contains("if ("), "{out}");
    assert_clang_ok(&out);
}

#[test]
fn match_on_option_emits_if_some() {
    let src = r#"
pub fn unwrap_or(x: Option<i32>) -> i32 {
  return match x {
    Some(v) => v
    _ => 0
  }
}
"#;
    let out = compile_and_emit(src);
    assert!(out.contains("if ("), "{out}");
    assert!(out.contains(".some"), "{out}");
    assert_clang_ok(&out);
}

#[test]
fn match_on_result_emits_if_ok() {
    let src = r#"
struct E { code: i32 }
pub fn try_val(r: Result<i32, E>) -> i32 {
  return match r {
    Ok(v) => v
    Err(_) => -1
  }
}
"#;
    let out = compile_and_emit(src);
    assert!(out.contains(".ok"), "{out}");
    assert_clang_ok(&out);
}

#[test]
fn match_on_enum_emits_switch() {
    let src = r#"
enum Dir { North, South, East, West }
pub fn is_north(d: Dir) -> bool {
  return match d {
    Dir.North => true
    _ => false
  }
}
"#;
    let out = compile_and_emit(src);
    assert!(out.contains("switch ("), "{out}");
    assert!(out.contains("NS_Dir_TAG_North"), "{out}");
    assert_clang_ok(&out);
}

#[test]
fn array_literal_emits_ns_array() {
    let src = "pub fn nums() { let a = [1, 2, 3] }\n";
    let out = compile_and_emit(src);
    assert!(out.contains("astra_array_new_lit"), "{out}");
    assert_clang_ok(&out);
}

#[test]
fn print_int_emits_typed_helper() {
    let src = "pub fn show(x: i32) { print(x) }\n";
    let out = compile_and_emit(src);
    assert!(out.contains("astra_print_i32"), "{out}");
    assert_clang_ok(&out);
}

#[test]
fn println_str_emits_println_str() {
    let src = "pub fn greet(name: str) { println(name) }\n";
    let out = compile_and_emit(src);
    assert!(out.contains("astra_println_str"), "{out}");
    assert_clang_ok(&out);
}

#[test]
fn panic_emits_astra_panic() {
    let src = "pub fn boom() { panic(\"oops\") }\n";
    let out = compile_and_emit(src);
    assert!(out.contains("astra_panic"), "{out}");
    assert_clang_ok(&out);
}

#[test]
fn assert_emits_astra_assert() {
    let src = "pub fn check(x: bool) { assert(x) }\n";
    let out = compile_and_emit(src);
    assert!(out.contains("astra_assert"), "{out}");
    assert_clang_ok(&out);
}

#[test]
fn wrapping_add_uses_helper() {
    // The `+%` explicit-wrap operator must always use the helper regardless of policy.
    let src = "pub fn wrap(a: i32, b: i32) -> i32 { return a +% b }\n";
    let out = compile_and_emit(src);
    assert!(out.contains("astra_add_i32"), "{out}");
    assert_clang_ok(&out);
}

#[test]
fn unsigned_add_uses_plain_plus() {
    // Unsigned integer overflow is well-defined in C, so no helper needed.
    let src = "pub fn uadd(a: u32, b: u32) -> u32 { return a + b }\n";
    let out = compile_and_emit(src);
    // No astra_add helper for unsigned.
    assert!(!out.contains("astra_add_u32"), "{out}");
    assert!(out.contains("v_a + v_b"), "{out}");
    assert_clang_ok(&out);
}

#[test]
fn float_arithmetic_uses_plain_operators() {
    let src = "pub fn sum(a: f64, b: f64) -> f64 { return a + b }\n";
    let out = compile_and_emit(src);
    assert!(out.contains("double"), "{out}");
    let fn_body = &out[out.find("ns_sum").unwrap()..];
    assert!(!fn_body.contains("astra_add"), "{out}");
    assert!(fn_body.contains("v_a + v_b"), "{out}");
    assert_clang_ok(&out);
}

#[test]
fn manual_memory_alloc_free_lowers_to_arena() {
    use astra_capabilities::Mode;
    use astra_core::checker::CheckOptions;
    use astra_core::checker::check_source;
    // System mode allows manual memory; `Memory.alloc`/`Memory.free` lower to the
    // run-arena helpers. Pointer dereference/indexing is a documented follow-up.
    let src = r#"
pub fn main() -> i32 {
    {@memory:manual;
        let buf = Memory.alloc<u8>(16)
        Memory.free(buf)
    }
    return 0
}
"#;
    let checked = check_source(src, CheckOptions::new(Mode::System))
        .expect("system-mode manual memory should type check");
    let c_module = CModule {
        name: checked.module.name.clone(),
        ast: astra_core::parser::parse(src).unwrap(),
        hir: checked.module,
        annotations: checked.annotations,
        manual_memory_scopes: checked.manual_memory_scopes,
        integer_policy: IntegerPolicy::Wrapping,
    };
    let generated = generate(&c_module).expect("C generation should accept manual memory");
    let out = &generated.source;
    assert!(
        out.contains("astra_manual_alloc"),
        "expected Memory.alloc to lower to astra_manual_alloc:\n{out}"
    );
    assert!(
        out.contains("astra_manual_free"),
        "expected Memory.free to lower to astra_manual_free:\n{out}"
    );
    assert!(
        out.contains("uint8_t*"),
        "expected Ptr<u8> to map to uint8_t*:\n{out}"
    );
    assert_clang_ok(out);
}

#[test]
fn spawn_body_postfix_propagation_is_rejected_explicitly() {
    use astra_core::checker::check_resolved;
    use astra_core::parser::parse;

    let src = r#"
pub fn main() -> () ! ChannelError {
    let channel = Channel.create<str>()
    spawn || {
        channel.send("hello")!
    }
}
"#;
    let module = parse(src).expect("parse failed");
    let resolved = resolve_module(&module).expect("resolve failed");
    let checked = check_resolved(&module, &resolved, CheckOptions::new(Mode::System))
        .expect("type check failed");
    let c_module = CModule {
        name: checked.module.name.clone(),
        ast: module,
        hir: checked.module,
        annotations: checked.annotations,
        manual_memory_scopes: checked.manual_memory_scopes,
        integer_policy: IntegerPolicy::Wrapping,
    };
    let error = generate(&c_module).expect_err("spawn propagate must be rejected");
    assert_eq!(error.code, "NS8001");
    assert!(error.message.contains("spawn body"), "{error:?}");
}

#[test]
fn manual_memory_requires_system_mode_in_checker() {
    use astra_capabilities::Mode;
    use astra_core::checker::CheckOptions;
    use astra_core::checker::check_source;
    // In core mode, `Memory.alloc` is rejected with NS5004 (manual memory needs
    // system capability) before the backend ever sees it.
    let src = "pub fn f() { let b = Memory.alloc<u8>(8) }\n";
    let diagnostics = check_source(src, CheckOptions::new(Mode::Core))
        .expect_err("core mode should reject Memory.alloc");
    assert!(
        diagnostics.iter().any(|d| d.code == "NS5004"),
        "expected NS5004 for manual memory in core mode: {diagnostics:?}"
    );
}

/// `ptr.read(i)` / `ptr.write(i, v)` (spec Ã‚Â§8.4) lower to plain C indexing on
/// the `T*` that `Ptr<T>` already maps to, so a write is visible to a later
/// read and to a `Memory.free` that follows. Unchecked by design.
#[test]
fn manual_memory_pointer_access_runs() {
    use astra_capabilities::Mode;
    let src = r#"
pub fn main() -> i32 {
    {@memory:manual;
        let buf = Memory.alloc<i32>(2)
        buf.write(0, 20)
        buf.write(1, 22)
        println(buf.read(0))
        println(buf.read(1))
        let a = buf.read(0)
        let b = buf.read(1)
        println(a + b)
        Memory.free(buf)
    }
    return 0
}
"#;
    let out = compile_and_emit_mode(src, Mode::System);
    assert!(
        out.contains("buf[0] = 20"),
        "expected ptr.write to lower to pointer indexing:\n{out}"
    );
    assert!(
        out.contains("buf[1]"),
        "expected ptr.read to lower to pointer indexing:\n{out}"
    );
    assert_clang_ok(&out);
    let Some((ok, stdout, stderr)) = hosted_build_and_run(&out) else {
        eprintln!("skipping manual_memory_pointer_access_runs: no hosted compiler");
        return;
    };
    assert!(ok, "program failed:\n{stderr}");
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec!["20", "22", "42"],
        "reads must observe the writes through the pointer"
    );
}

/// Raw pointer *usage* is what makes a file `@requires(system)`, so a core-mode
/// function that merely receives a `Ptr` and reads through it is rejected with
/// NS5004 - the gate is not tied to the allocation call alone.
#[test]
fn pointer_access_requires_system_mode_in_checker() {
    use astra_capabilities::Mode;
    use astra_core::checker::CheckOptions;
    use astra_core::checker::check_source;
    let src = "pub fn peek(p: Ptr<u8>, index: usize) -> u8 { return p.read(index) }\n";
    let diagnostics = check_source(src, CheckOptions::new(Mode::Core))
        .expect_err("core mode should reject pointer access");
    assert!(
        diagnostics.iter().any(|d| d.code == "NS5004"),
        "expected NS5004 for pointer access in core mode: {diagnostics:?}"
    );
    let src = "pub fn poke(p: Ptr<u8>, index: usize, value: u8) { p.write(index, value) }\n";
    let diagnostics = check_source(src, CheckOptions::new(Mode::Core))
        .expect_err("core mode should reject pointer writes");
    assert!(
        diagnostics.iter().any(|d| d.code == "NS5004"),
        "expected NS5004 for pointer writes in core mode: {diagnostics:?}"
    );
}

/// `ptr.write` types its value against the pointer's element type, so passing
/// the wrong element type is a normal argument error rather than a silent
/// reinterpretation.
#[test]
fn pointer_write_checks_the_element_type() {
    use astra_capabilities::Mode;
    use astra_core::checker::CheckOptions;
    use astra_core::checker::check_source;
    let src = "pub fn f(p: Ptr<u8>) { p.write(0, 1) }\n";
    assert!(
        check_source(src, CheckOptions::new(Mode::System)).is_ok(),
        "a u8 pointer should accept a u8 value"
    );
    let src = "pub fn f(p: Ptr<u8>) { p.write(0, true) }\n";
    let diagnostics = check_source(src, CheckOptions::new(Mode::System))
        .expect_err("a u8 pointer should reject a bool value");
    assert!(
        !diagnostics.is_empty(),
        "expected an argument-type diagnostic: {diagnostics:?}"
    );
}

/// `Region.new(bytes)` / `region.alloc<T>(n)` / `region.free()` (spec 8.4)
/// lower to the bump-arena helpers: two carvings from one region return
/// distinct addresses, a write through one is read back through the other
/// without clobbering it, and `region.free()` releases the whole block.
#[test]
fn region_bump_arena_lowers_and_runs() {
    use astra_capabilities::Mode;
    let src = r#"
pub fn main() -> i32 {
    let region = Region.new(64)
    let first = region.alloc<i32>(2)
    first.write(0, 20)
    first.write(1, 22)
    let second = region.alloc<i32>(2)
    second.write(0, 100)
    println(first.read(0))
    println(first.read(1))
    println(second.read(0))
    region.free()
    return 0
}
"#;
    let out = compile_and_emit_mode(src, Mode::System);
    assert!(
        out.contains("astra_region_new"),
        "expected Region.new to lower to astra_region_new:\n{out}"
    );
    assert!(
        out.contains("astra_region_alloc"),
        "expected region.alloc to lower to astra_region_alloc:\n{out}"
    );
    assert!(
        out.contains("astra_region_free"),
        "expected region.free to lower to astra_region_free:\n{out}"
    );
    assert!(
        out.contains("NS_Region*"),
        "expected Region to map to NS_Region*:\n{out}"
    );
    assert_clang_ok(&out);
    let Some((ok, stdout, stderr)) = hosted_build_and_run(&out) else {
        eprintln!("skipping region_bump_arena_lowers_and_runs: no hosted compiler");
        return;
    };
    assert!(ok, "program failed:\n{stderr}");
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec!["20", "22", "100"],
        "carvings from one region must be distinct and stable until region.free"
    );
}

/// The Region API is manual memory, so the frontend gate rejects it in core
/// mode with NS5004 before the backend ever sees it - the same gate
/// `Memory.alloc` and `ptr.*` carry.
#[test]
fn region_api_requires_system_mode_in_checker() {
    use astra_capabilities::Mode;
    use astra_core::checker::CheckOptions;
    use astra_core::checker::check_source;
    let src = "pub fn f() { let r = Region.new(8)\n    r.free() }\n";
    let diagnostics = check_source(src, CheckOptions::new(Mode::Core))
        .expect_err("core mode should reject Region.new");
    assert!(
        diagnostics.iter().any(|d| d.code == "NS5004"),
        "expected NS5004 for the Region API in core mode: {diagnostics:?}"
    );
}

#[test]
fn unsupported_target_map_emits_ns_map() {
    // Maps are now supported Ã¢â‚¬â€ the backend must emit NS_Map via astra_map_new.
    use astra_core::checker::{CheckOptions, check_source};
    let src = "pub fn mm() { let m = {\"a\": 1} }\n";
    let checked = match check_source(src, CheckOptions::new(Mode::Core)) {
        Ok(r) => r,
        Err(_) => return, // if checker rejects it, backend never sees it
    };
    let c_module = CModule {
        name: checked.module.name.clone(),
        ast: astra_core::parser::parse(src).unwrap(),
        hir: checked.module,
        annotations: checked.annotations,
        manual_memory_scopes: checked.manual_memory_scopes,
        integer_policy: IntegerPolicy::Wrapping,
    };
    let result = generate(&c_module);
    assert!(
        result.is_ok(),
        "C backend should emit map literals: {:?}",
        result
    );
    let out = result.unwrap().source;
    assert!(
        out.contains("astra_map_new"),
        "expected astra_map_new:\n{out}"
    );
}

#[test]
fn tuple_struct_emits_positional_fields() {
    let src = r#"
struct Pair(i32, i32)
pub fn make() -> Pair { return Pair(1, 2) }
"#;
    let out = compile_and_emit(src);
    assert!(out.contains("NS_Pair"), "{out}");
    assert_clang_ok(&out);
}

#[test]
fn enum_with_payload_emits_union() {
    let src = r#"
enum Shape { Circle(f64), Square(f64) }
pub fn area(s: Shape) -> f64 {
  return match s {
    Shape.Circle(r) => r
    Shape.Square(side) => side
  }
}
"#;
    let out = compile_and_emit(src);
    assert!(out.contains("union"), "{out}");
    assert!(out.contains("NS_Shape_TAG_Circle"), "{out}");
    assert_clang_ok(&out);
}

#[test]
fn compiler_api_c_target_returns_artifacts() {
    use astra_compiler_api::API_VERSION;
    use astra_compiler_api::{CompileRequest, FrontendCompiler, IntegerPolicy, SourceUnit};

    let request = CompileRequest {
        api_version: API_VERSION.to_owned(),
        source: SourceUnit {
            path: "src/main.ns".to_owned(),
            text: "pub fn add(a: i32, b: i32) -> i32 { return a + b }\n".to_owned(),
        },
        target: "c".to_owned(),
        edition: Edition::V0_1,
        mode: None,
        integer_policy: IntegerPolicy::Wrapping,
        strings_model: Default::default(),
        ffi: Default::default(),
    };

    let response = FrontendCompiler.compile(&request);
    assert!(
        response.program.is_some(),
        "expected program: {:?}",
        response.diagnostics
    );
    assert!(
        response.diagnostics.is_empty(),
        "unexpected diagnostics: {:?}",
        response.diagnostics
    );
    assert!(
        response.artifacts.iter().any(|a| a["type"] == "c-source"),
        "missing c-source artifact: {:?}",
        response.artifacts
    );
    assert!(
        response
            .artifacts
            .iter()
            .any(|a| a["type"] == "c-host-shim"),
        "missing c-host-shim artifact: {:?}",
        response.artifacts
    );
    // Verify the C source artifact contains the generated function.
    let c_src = response
        .artifacts
        .iter()
        .find(|a| a["type"] == "c-source")
        .and_then(|a| a["content"].as_str())
        .unwrap_or("");
    assert!(
        c_src.contains("ns_add"),
        "expected ns_add in C source: {c_src}"
    );
}

#[test]
fn compiler_api_rejects_unsupported_target() {
    use astra_compiler_api::{
        API_VERSION, CompileRequest, FrontendCompiler, IntegerPolicy, SourceUnit,
    };
    let request = CompileRequest {
        api_version: API_VERSION.to_owned(),
        source: SourceUnit {
            path: "src/main.ns".to_owned(),
            text: "fn main() {}\n".to_owned(),
        },
        target: "native".to_owned(),
        edition: Edition::V0_1,
        mode: None,
        integer_policy: IntegerPolicy::Wrapping,
        strings_model: Default::default(),
        ffi: Default::default(),
    };
    let response = FrontendCompiler.compile(&request);
    assert!(response.program.is_none(), "expected failure");
    assert!(
        response.diagnostics.iter().any(|d| d.code == "NS8001"),
        "expected NS8001: {:?}",
        response.diagnostics
    );
}

#[test]
fn host_shim_contains_astra_panic() {
    use astra_codegen_c::runtime::HOST_SHIM;
    assert!(
        HOST_SHIM.contains("astra_panic"),
        "host shim missing astra_panic"
    );
    assert!(
        HOST_SHIM.contains("astra_println_i32"),
        "host shim missing astra_println_i32"
    );
    assert!(
        HOST_SHIM.contains("ASTRA_WRAP"),
        "host shim missing wrapping macros"
    );
}

/// Regression: `astra_host.c` is its own translation unit, so it must carry the
/// shared runtime declarations and every libc header it uses. It previously
/// omitted `NS_Bytes`/`NS_Map` (unknown type names) and `<inttypes.h>`/
/// `<math.h>` (`PRId8`, `INFINITY`), so every hosted native build failed.
#[test]
fn host_shim_is_a_complete_hosted_translation_unit() {
    let shim = astra_codegen_c::runtime::host_shim();
    for needle in [
        "NS_Bytes",
        "NS_Map",
        "NS_SliceError",
        "#include <inttypes.h>",
        "#include <math.h>",
        "#include <stdio.h>",
    ] {
        assert!(shim.contains(needle), "host shim missing {needle}");
    }
    assert!(
        shim.contains("typedef struct { const uint8_t* data; size_t len; } NS_Bytes;"),
        "host shim must use the runtime header's NS_Bytes typedef"
    );

    let Some(compiler) = hosted_compiler() else {
        return;
    };
    let dir = tempfile::tempdir().expect("tempdir");
    let src_path = dir.path().join("astra_host.c");
    let obj_path = dir.path().join("astra_host.o");
    std::fs::write(&src_path, &shim).expect("write astra_host.c");
    let output = std::process::Command::new(&compiler)
        .args(["-std=c17", "-Wall", "-c", "-o"])
        .arg(&obj_path)
        .arg(&src_path)
        .output()
        .expect("hosted compiler failed to start");
    assert!(
        output.status.success(),
        "astra_host.c did not compile:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// GC-001 Phase A: `astra_gc_alloc` records every managed block (each with an
/// `NS_Gc_Head` before its payload) so `astra_runtime_shutdown` can release the
/// whole run, while the manual family (`astra_manual_alloc`) keeps its own
/// counters that shutdown never touches. Pins the two-family split of proposal
/// Ã‚Â§5.7 plus the leak check the native gate needs.
#[test]
fn managed_arena_is_released_at_shutdown() {
    let harness = r#"
#include <stdio.h>
#include <stddef.h>
#include <stdint.h>
typedef struct NS_Gc_Shape NS_Gc_Shape;
extern const NS_Gc_Shape NS_SHAPE_LEAF;
extern void* astra_gc_alloc(const NS_Gc_Shape* shape, size_t n);
extern void astra_gc_free(void* p);
extern void* astra_manual_alloc(size_t n);
extern void astra_manual_free(void* p);
extern void astra_runtime_shutdown(void);
extern size_t astra_arena_live_count(void);
extern size_t astra_arena_total_count(void);
extern size_t astra_manual_live_count(void);
extern size_t astra_manual_total_count(void);
int main(void) {
    void* a = astra_gc_alloc(&NS_SHAPE_LEAF, 16);
    void* b = astra_gc_alloc(&NS_SHAPE_LEAF, 32);
    void* c = astra_gc_alloc(&NS_SHAPE_LEAF, 64);
    (void)a; (void)c;
    if (astra_arena_live_count() != 3) { printf("TRACK_FAIL\n"); return 1; }
    if (astra_arena_total_count() != 3) { printf("TOTAL_FAIL\n"); return 1; }
    /* Freeing one block must drop the live count by exactly one. */
    astra_gc_free(b);
    if (astra_arena_live_count() != 2) { printf("FREE_FAIL\n"); return 1; }
    /* The manual family is tracked separately and does not move the arena. */
    void* m1 = astra_manual_alloc(8);
    void* m2 = astra_manual_alloc(8);
    if (astra_manual_live_count() != 2) { printf("MANUAL_TRACK_FAIL\n"); return 1; }
    if (astra_manual_total_count() != 2) { printf("MANUAL_TOTAL_FAIL\n"); return 1; }
    if (astra_arena_live_count() != 2) { printf("MANUAL_LEAKED_INTO_ARENA\n"); return 1; }
    astra_manual_free(m1);
    if (astra_manual_live_count() != 1) { printf("MANUAL_FREE_FAIL\n"); return 1; }
    if (astra_arena_live_count() != 2) { printf("MANUAL_FREE_MOVED_ARENA\n"); return 1; }
    astra_runtime_shutdown();
    if (astra_arena_live_count() != 0) { printf("SHUTDOWN_FAIL\n"); return 1; }
    /* Shutdown never touches the manual family: m2 is still live. */
    if (astra_manual_live_count() != 1) { printf("SHUTDOWN_TOUCHED_MANUAL\n"); return 1; }
    astra_manual_free(m2);
    if (astra_manual_live_count() != 0) { printf("MANUAL_LEAK\n"); return 1; }
    if (astra_arena_total_count() != 3) { printf("TOTAL_REWOUND\n"); return 1; }
    printf("ARENA_OK\n");
    return 0;
}
"#;
    let Some((ok, stdout, stderr)) =
        hosted_build_and_run_with_env(harness, &[("ASTRA_GC_STRESS", "0")])
    else {
        eprintln!("skipping managed_arena_is_released_at_shutdown: no hosted compiler");
        return;
    };
    assert!(ok, "arena harness did not run:\n{stderr}");
    assert!(
        stdout.contains("ARENA_OK"),
        "arena lifecycle broken: {stdout}"
    );
}

/// GC-001 Phase A: every managed payload is preceded by an `NS_Gc_Head`
/// carrying the payload extent and the compiler-emitted shape, payloads are
/// zeroed on allocation, and growth zeroes the tail while preserving the old
/// bytes. This is the object model (Ã‚Â§5.5) the collector in later phases reads.
#[test]
fn gc_blocks_carry_headers_shapes_and_zeroed_payloads() {
    let harness = r#"
#include <stdio.h>
#include <stddef.h>
#include <stdint.h>
typedef struct NS_Gc_Shape NS_Gc_Shape;
typedef struct { size_t offset; const NS_Gc_Shape* shape; } NS_Gc_Shape_Field;
struct NS_Gc_Shape {
    int kind;
    size_t elem_size;
    const NS_Gc_Shape* elem;
    const NS_Gc_Shape_Field* fields;
    size_t field_count;
    size_t tag_offset;
    const NS_Gc_Shape* const* variants;
    size_t variant_count;
};
typedef struct { uint32_t marks; size_t bytes; const NS_Gc_Shape* shape; } NS_Gc_Head;
extern const NS_Gc_Shape NS_SHAPE_LEAF;
extern void* astra_gc_alloc(const NS_Gc_Shape* shape, size_t n);
extern void* astra_gc_realloc(void* p, const NS_Gc_Shape* shape, size_t n);
extern void astra_runtime_shutdown(void);
int main(void) {
    static const NS_Gc_Shape array_of_i32 = { 1, 4, &NS_SHAPE_LEAF, NULL, 0, 0, NULL, 0 };
    unsigned char* p = (unsigned char*)astra_gc_alloc(&array_of_i32, 64);
    NS_Gc_Head* head = ((NS_Gc_Head*)p) - 1;
    if (head->bytes != 64) { printf("BYTES_FAIL\n"); return 1; }
    if (head->shape != &array_of_i32) { printf("SHAPE_FAIL\n"); return 1; }
    if (head->marks != 0) { printf("MARKS_FAIL\n"); return 1; }
    for (size_t i = 0; i < 64; i++) {
        if (p[i] != 0) { printf("ZERO_FAIL\n"); return 1; }
    }
    for (size_t i = 0; i < 64; i++) { p[i] = (unsigned char)(i + 1); }
    unsigned char* q = (unsigned char*)astra_gc_realloc(p, &array_of_i32, 128);
    NS_Gc_Head* grown = ((NS_Gc_Head*)q) - 1;
    if (grown->bytes != 128) { printf("GROW_BYTES_FAIL\n"); return 1; }
    if (grown->shape != &array_of_i32) { printf("GROW_SHAPE_FAIL\n"); return 1; }
    for (size_t i = 0; i < 64; i++) {
        if (q[i] != (unsigned char)(i + 1)) { printf("GROW_COPY_FAIL\n"); return 1; }
    }
    for (size_t i = 64; i < 128; i++) {
        if (q[i] != 0) { printf("GROW_TAIL_FAIL\n"); return 1; }
    }
    astra_runtime_shutdown();
    printf("HEADER_OK\n");
    return 0;
}
"#;
    let Some((ok, stdout, stderr)) = hosted_build_and_run(harness) else {
        eprintln!(
            "skipping gc_blocks_carry_headers_shapes_and_zeroed_payloads: no hosted compiler"
        );
        return;
    };
    assert!(ok, "header harness did not run:\n{stderr}");
    assert!(
        stdout.contains("HEADER_OK"),
        "header model broken: {stdout}"
    );
}

/// GC-001 Phase A: the compiler emits a shape constant for every managed
/// container that can hold pointers, and threads it into the allocation call.
/// Covers all four grammar forms: LEAF (scalar buffers), ARRAY (buffer of fat
/// elements), RECORD (struct with a `str` field, `NS_Array`/`NS_Map` values,
/// the `NS_Channel` handle), and VARIANT (enum payloads, tag-dispatched so an
/// inactive slot is never traced). The program also runs: shape plumbing must
/// not change behaviour.
#[test]
fn shapes_are_emitted_for_managed_containers_and_still_run() {
    let src = r#"
struct Tagged {
    label: str
    n: i32
}

enum Choice {
    Word(text: str)
    Nothing
}

pub fn main() -> i32 {
    let rows = [[10, 20], [30]]
    println(rows.len())
    let labels = [Tagged { label: "a", n: 1 }]
    println(labels.len())
    let choices = [Choice.Word("w"), Choice.Nothing]
    println(choices.len())
    let m = {"k": "v"}
    println(m.len())
    let maps = [m]
    println(maps.len())
    let channel = Channel.create<i32>()
    match channel.send(7) {
        Ok(value) => println("sent"),
        Err(error) => println("closed"),
    }
    match channel.receive() {
        Ok(value) => println(value),
        Err(error) => println("closed"),
    }
    channel.close()
    return 0
}
"#;
    let out = compile_and_emit(src);
    assert!(
        !out.contains("/*") && !out.contains("//"),
        "generated C must not contain comments:\n{out}"
    );
    assert!(
        out.contains("static const NS_Gc_Shape"),
        "expected a shape table:\n{out}"
    );
    // ARRAY: the outer buffer of `[[10, 20], [30]]` holds `NS_Array` values.
    assert!(
        out.contains("NS_SHAPE_KIND_ARRAY") && out.contains("offsetof(NS_Array, data)"),
        "expected an ARRAY shape over NS_Array values:\n{out}"
    );
    // RECORD: a struct with a `str` field names the field offset.
    assert!(
        out.contains("NS_SHAPE_KIND_RECORD") && out.contains("offsetof(NS_Tagged, label)"),
        "expected a RECORD shape naming the str field:\n{out}"
    );
    // VARIANT: enum payloads dispatch on the tag and name the payload member.
    assert!(
        out.contains("NS_SHAPE_KIND_VARIANT")
            && out.contains("offsetof(NS_Choice, tag)")
            && out.contains("offsetof(NS_Choice, payload.Word)"),
        "expected a VARIANT shape for the enum:\n{out}"
    );
    // Map buffers and the channel handle keep their data/keys/values slots.
    assert!(
        out.contains("offsetof(NS_Map, keys)")
            && out.contains("offsetof(NS_Map, values)")
            && out.contains("offsetof(NS_Channel, data)"),
        "expected map and channel shapes:\n{out}"
    );
    // The shapes reach the allocation calls themselves.
    assert!(
        out.contains("astra_array_new_lit(2, sizeof(") && out.contains("}, &NS_SHAPE_"),
        "expected array literals to pass their block shape:\n{out}"
    );
    assert!(
        out.contains("astra_map_new(sizeof(NS_Str), sizeof(NS_Str), true, &NS_SHAPE_"),
        "expected map literals to pass key and value shapes:\n{out}"
    );
    assert!(
        out.contains("astra_channel_new(sizeof(int32_t), &NS_SHAPE_"),
        "expected channel creation to pass handle and data shapes:\n{out}"
    );
    assert_clang_ok(&out);
    let Some((ok, stdout, stderr)) = hosted_build_and_run(&out) else {
        eprintln!(
            "skipping shapes_are_emitted_for_managed_containers_and_still_run: no hosted compiler"
        );
        return;
    };
    assert!(ok, "program failed:\n{stderr}");
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec!["2", "1", "2", "1", "1", "sent", "7"],
        "shape plumbing must not change runtime behaviour"
    );
}

/// GC-001 Phase B: the collector marks exactly the blocks reachable from the
/// published root slots, frees the rest, is stable across repeated collections,
/// and returns a frame's slots to the live count so a returning frame stops
/// pinning its locals.
#[test]
fn collector_frees_unrooted_blocks_and_keeps_published_roots() {
    let harness = r#"
#include <stdio.h>
#include <stddef.h>
#include <stdint.h>
typedef struct NS_Gc_Shape NS_Gc_Shape;
extern const NS_Gc_Shape NS_SHAPE_LEAF;
extern void* astra_gc_alloc(const NS_Gc_Shape* shape, size_t n);
extern void astra_gc_collect(void);
extern size_t astra_arena_live_count(void);
extern size_t astra_gc_frame_enter(size_t slots);
extern void astra_gc_frame_exit(size_t rf);
extern void astra_gc_publish(size_t index, void* payload);
extern size_t astra_gc_collected_count(void);
int main(void) {
    size_t rf = astra_gc_frame_enter(2);
    void* a = astra_gc_alloc(&NS_SHAPE_LEAF, 16);
    void* b = astra_gc_alloc(&NS_SHAPE_LEAF, 16);
    void* c = astra_gc_alloc(&NS_SHAPE_LEAF, 16);
    (void)b;
    astra_gc_publish(rf + 0, a);
    astra_gc_publish(rf + 1, c);
    astra_gc_collect();
    if (astra_arena_live_count() != 2) { printf("MARK_FAIL\n"); return 1; }
    if (astra_gc_collected_count() != 1) { printf("COUNT_FAIL\n"); return 2; }
    /* A second collection keeps survivors and frees nothing new. */
    astra_gc_collect();
    if (astra_arena_live_count() != 2) { printf("STABLE_FAIL\n"); return 3; }
    if (astra_gc_collected_count() != 2) { printf("COUNT2_FAIL\n"); return 4; }
    /* Frame return releases its slots; the next collection frees everything. */
    astra_gc_frame_exit(rf);
    astra_gc_collect();
    if (astra_arena_live_count() != 0) { printf("RELEASE_FAIL\n"); return 5; }
    printf("ROOTS_OK\n");
    return 0;
}
"#;
    let Some((ok, stdout, stderr)) =
        hosted_build_and_run_with_env(harness, &[("ASTRA_GC_STRESS", "0")])
    else {
        eprintln!(
            "skipping collector_frees_unrooted_blocks_and_keeps_published_roots: no hosted compiler"
        );
        return;
    };
    assert!(ok, "roots harness did not run:\n{stderr}");
    assert!(stdout.contains("ROOTS_OK"), "root marking broken: {stdout}");
}

/// GC-001 Phase B: tracing follows the compiler-emitted shapes (a `RECORD` slot
/// keeps its target alive), resolves interior pointers to their containing
/// block (spec Ã‚Â§5.6 slices), and dispatches `VARIANT` payloads on the tag so an
/// inactive slot is never followed.
#[test]
fn collector_traces_shapes_interior_pointers_and_variants() {
    let harness = r#"
#include <stdio.h>
#include <stddef.h>
#include <stdint.h>
#include <string.h>
typedef struct NS_Gc_Shape NS_Gc_Shape;
typedef struct { size_t offset; const NS_Gc_Shape* shape; } NS_Gc_Shape_Field;
struct NS_Gc_Shape {
    int kind;
    size_t elem_size;
    const NS_Gc_Shape* elem;
    const NS_Gc_Shape_Field* fields;
    size_t field_count;
    size_t tag_offset;
    const NS_Gc_Shape* const* variants;
    size_t variant_count;
};
extern const NS_Gc_Shape NS_SHAPE_LEAF;
extern const NS_Gc_Shape NS_SHAPE_STR;
extern void* astra_gc_alloc(const NS_Gc_Shape* shape, size_t n);
extern void astra_gc_collect(void);
extern size_t astra_arena_live_count(void);
extern size_t astra_gc_frame_enter(size_t slots);
extern void astra_gc_frame_exit(size_t rf);
extern void astra_gc_publish(size_t index, void* payload);

/* RECORD { 0: NS_SHAPE_STR } - an object whose first field points at a LEAF
   buffer (what an inline `NS_Str` value looks like). */
static const NS_Gc_Shape_Field holder_fields[] = { { 0, &NS_SHAPE_STR } };
static const NS_Gc_Shape holder_shape = { 2, 0, NULL, holder_fields, 1, 0, NULL, 0 };
/* VARIANT { tag at 0; tag 1's payload is a pointer slot at offset 8 } */
static const NS_Gc_Shape_Field payload_fields[] = { { 8, &NS_SHAPE_LEAF } };
static const NS_Gc_Shape payload_shape = { 2, 0, NULL, payload_fields, 1, 0, NULL, 0 };
static const NS_Gc_Shape* variant_slots[] = { NULL, &payload_shape };
static const NS_Gc_Shape variant_shape = { 3, 0, NULL, NULL, 0, 0, variant_slots, 2 };

int main(void) {
    size_t rf = astra_gc_frame_enter(2);

    /* Interior pointer: publishing `text + 2` must keep the containing block. */
    void* text = astra_gc_alloc(&NS_SHAPE_LEAF, 5);
    astra_gc_publish(rf, (char*)text + 2);
    astra_gc_collect();
    if (astra_arena_live_count() != 1) { printf("INTERIOR_FAIL\n"); return 1; }
    astra_gc_publish(rf, NULL);
    astra_gc_collect();
    if (astra_arena_live_count() != 0) { printf("INTERIOR_RELEASE_FAIL\n"); return 2; }

    /* RECORD: the holder reaches its `str` buffer through the shape. */
    void* field = astra_gc_alloc(&NS_SHAPE_LEAF, 5);
    void* holder = astra_gc_alloc(&holder_shape, sizeof(void*));
    *(void**)holder = field;
    astra_gc_publish(rf + 0, holder);
    astra_gc_collect();
    if (astra_arena_live_count() != 2) { printf("RECORD_FAIL\n"); return 3; }

    /* VARIANT, inactive tag: the payload slot is not followed. */
    void* payload = astra_gc_alloc(&NS_SHAPE_LEAF, 5);
    void* variant = astra_gc_alloc(&variant_shape, 16);
    memset(variant, 0, 16);
    *(int*)variant = 0;
    *(void**)((char*)variant + 8) = payload;
    astra_gc_publish(rf + 1, variant);
    astra_gc_collect();
    /* variant + holder + field survive; the untagged payload is collected. */
    if (astra_arena_live_count() != 3) { printf("VARIANT_SKIP_FAIL\n"); return 4; }

    /* VARIANT, active tag: now the payload is traced. */
    void* payload2 = astra_gc_alloc(&NS_SHAPE_LEAF, 5);
    *(int*)variant = 1;
    *(void**)((char*)variant + 8) = payload2;
    astra_gc_collect();
    if (astra_arena_live_count() != 4) { printf("VARIANT_MARK_FAIL\n"); return 5; }

    astra_gc_frame_exit(rf);
    astra_gc_collect();
    if (astra_arena_live_count() != 0) { printf("RELEASE_FAIL\n"); return 6; }
    printf("TRACE_OK\n");
    return 0;
}
"#;
    let Some((ok, stdout, stderr)) =
        hosted_build_and_run_with_env(harness, &[("ASTRA_GC_STRESS", "0")])
    else {
        eprintln!(
            "skipping collector_traces_shapes_interior_pointers_and_variants: no hosted compiler"
        );
        return;
    };
    assert!(ok, "trace harness did not run:\n{stderr}");
    assert!(
        stdout.contains("TRACE_OK"),
        "shape tracing broken: {stdout}"
    );
}

/// GC-001 Phase B: every function gets a root frame - enter, publish after each
/// managed local and parameter binding, a safepoint at entry and at loop
/// back-edges, and a frame exit before each return.
#[test]
fn frame_roots_are_emitted_for_parameters_locals_and_loops() {
    let src = r#"
fn describe(name: str) -> str {
    return name
}

pub fn main() -> i32 {
    let text = "hi"
    println(describe(text))
    let rows = [1, 2]
    let mut i: usize = 0
    while i < rows.len() {
        i = i + 1
    }
    println(rows.len())
    return 0
}
"#;
    let out = compile_and_emit(src);
    assert!(
        out.contains("size_t _rf = astra_gc_frame_enter(1);"),
        "expected a one-slot frame for the str parameter:\n{out}"
    );
    assert!(
        out.contains("astra_gc_publish(_rf + 0, (void*)((v_name).data));"),
        "expected the managed parameter to be published:\n{out}"
    );
    assert!(
        out.contains("astra_gc_publish(_rf + 0, (void*)((v_text).data));")
            && out.contains("astra_gc_publish(_rf + 1, (void*)((v_rows).data));"),
        "expected managed locals to be published in declaration order:\n{out}"
    );
    assert!(
        out.matches("astra_gc_maybe_collect();").count() >= 2,
        "expected an entry safepoint and a loop back-edge safepoint:\n{out}"
    );
    assert!(
        out.contains("astra_gc_frame_exit(_rf);"),
        "expected frame exits before returns:\n{out}"
    );
    assert_clang_ok(&out);
    let Some((ok, stdout, stderr)) = hosted_build_and_run(&out) else {
        eprintln!(
            "skipping frame_roots_are_emitted_for_parameters_locals_and_loops: no hosted compiler"
        );
        return;
    };
    assert!(ok, "program failed:\n{stderr}");
    assert_eq!(stdout.lines().collect::<Vec<_>>(), vec!["hi", "2"]);
}

/// GC-001 Phase B stress mode (Ã‚Â§5.4 amendment, Ã‚Â§8.1): with
/// `ASTRA_GC_STRESS=1` a collection runs before every managed allocation and at
/// every safepoint. A loop that grows a live array and allocates a scratch
/// array per iteration must keep the live array intact, including across the
/// push growth that moves its buffer.
/// Regression for the macOS run-25 failure: `astra_map_set` grows the key and
/// value buffers with two managed allocations. Under stress the second
/// allocation collected the freshly grown key buffer, because the map's root
/// slots still held the pre-growth (null) pointers. The helper now roots the
/// key buffer across the value allocation; the live count proves both buffers
/// exist and the lookup proves they were not recycled.
#[test]
fn map_growth_keeps_the_key_buffer_across_the_value_allocation() {
    let harness = r#"
#include <stdio.h>
#include <stddef.h>
#include <stdint.h>
#include <stdbool.h>
typedef struct NS_Gc_Shape NS_Gc_Shape;
typedef struct {
    void* keys;
    void* values;
    size_t len;
    size_t cap;
    size_t key_size;
    size_t val_size;
    bool key_is_str;
    const NS_Gc_Shape* key_shape;
    const NS_Gc_Shape* val_shape;
} NS_Map;
extern const NS_Gc_Shape NS_SHAPE_LEAF;
extern NS_Map astra_map_new(size_t key_size, size_t val_size, bool key_is_str, const NS_Gc_Shape* key_shape, const NS_Gc_Shape* val_shape);
extern void astra_map_set(NS_Map* m, const void* key, const void* value);
extern void* astra_map_get(const NS_Map* m, const void* key);
extern size_t astra_arena_live_count(void);
extern size_t astra_gc_frame_enter(size_t slots);
extern void astra_gc_publish(size_t index, void* payload);
int main(void) {
    NS_Map map = astra_map_new(sizeof(int32_t), sizeof(int32_t), false, &NS_SHAPE_LEAF, &NS_SHAPE_LEAF);
    size_t rf = astra_gc_frame_enter(2);
    astra_gc_publish(rf + 0, map.keys);
    astra_gc_publish(rf + 1, map.values);
    int32_t key = 7;
    int32_t value = 70;
    astra_map_set(&map, &key, &value);
    /* key buffer + value buffer: neither was collected mid-growth. */
    if (astra_arena_live_count() != 2) { printf("MAP_BLOCKS_FAIL\n"); return 1; }
    int32_t* found = (int32_t*)astra_map_get(&map, &key);
    if (!found || *found != 70) { printf("MAP_VALUE_FAIL\n"); return 2; }
    printf("MAP_OK\n");
    return 0;
}
"#;
    let Some((ok, stdout, stderr)) =
        hosted_build_and_run_with_env(harness, &[("ASTRA_GC_STRESS", "1")])
    else {
        eprintln!(
            "skipping map_growth_keeps_the_key_buffer_across_the_value_allocation: no hosted compiler"
        );
        return;
    };
    assert!(ok, "map harness did not run:\n{stderr}");
    assert!(
        stdout.contains("MAP_OK"),
        "map growth lost its key buffer: {stdout}"
    );
}

/// GC-001 Â§8.2 poison oracle: freed managed payloads are filled with 0xDD in
/// debug builds. Reading freed memory back is not portable (macOS reclaims
/// freed pages and returns them zero-filled - run 31 - or unmaps them - run
/// 30), so the test verifies the two things that are portable: the fill
/// itself on a still-owned block (pattern and full payload extent), and that
/// both free paths (explicit `astra_gc_free` and the collector's sweep) run
/// that fill, via the poison counter.
#[test]
fn swept_payloads_are_poisoned_for_the_use_after_free_oracle() {
    let harness = r#"
#include <stdio.h>
#include <stddef.h>
#include <stdint.h>
typedef struct NS_Gc_Shape NS_Gc_Shape;
extern const NS_Gc_Shape NS_SHAPE_LEAF;
extern void* astra_gc_alloc(const NS_Gc_Shape* shape, size_t n);
extern void astra_gc_free(void* p);
extern void astra_gc_collect(void);
extern void astra_gc_poison_payload(void* p);
extern size_t astra_gc_poison_count(void);
extern size_t astra_gc_frame_enter(size_t slots);
extern void astra_gc_publish(size_t index, void* payload);
int main(void) {
    size_t rf = astra_gc_frame_enter(2);
    unsigned char* g1 = (unsigned char*)astra_gc_alloc(&NS_SHAPE_LEAF, 256);
    astra_gc_publish(rf + 0, g1);
    unsigned char* g2 = (unsigned char*)astra_gc_alloc(&NS_SHAPE_LEAF, 256);
    astra_gc_publish(rf + 1, g2);
    /* The fill itself, on a still-owned block: pattern and full extent. */
    unsigned char* live = (unsigned char*)astra_gc_alloc(&NS_SHAPE_LEAF, 256);
    for (size_t i = 0; i < 256; i++) { live[i] = (unsigned char)(i & 0x7F); }
    astra_gc_poison_payload(live);
    for (size_t i = 0; i < 256; i++) {
        if (live[i] != 0xDD) { fprintf(stderr, "POISON_FILL_FAIL at %zu: %02X\n", i, live[i]); return 1; }
    }
    /* The explicit free path must run the same fill. */
    size_t before = astra_gc_poison_count();
    astra_gc_free(live);
    if (astra_gc_poison_count() != before + 1) { fprintf(stderr, "POISON_FREE_COUNT_FAIL\n"); return 2; }
    /* No root publishes `stale`, so the sweep frees and poisons exactly it. */
    unsigned char* stale = (unsigned char*)astra_gc_alloc(&NS_SHAPE_LEAF, 256);
    for (size_t i = 0; i < 256; i++) { stale[i] = (unsigned char)(i & 0x7F); }
    before = astra_gc_poison_count();
    astra_gc_collect();
    if (astra_gc_poison_count() != before + 1) { fprintf(stderr, "POISON_SWEEP_COUNT_FAIL\n"); return 3; }
    printf("POISON_OK\n");
    return 0;
}
"#;
    let Some((ok, stdout, stderr)) =
        hosted_build_and_run_with_env(harness, &[("ASTRA_GC_STRESS", "1")])
    else {
        eprintln!(
            "skipping swept_payloads_are_poisoned_for_the_use_after_free_oracle: no hosted compiler"
        );
        return;
    };
    assert!(
        ok,
        "poison harness did not run: stdout={stdout} stderr={stderr}"
    );
    assert!(
        stdout.contains("POISON_OK"),
        "freed payload was not poisoned: stdout={stdout} stderr={stderr}"
    );
}

/// Phase C (GC-001): collection is on by default - a safepoint collects once
/// ASTRA_GC_DEFAULT_THRESHOLD (1 MiB) managed bytes have been allocated since
/// the last collection. The harness allocates in a loop and calls the
/// safepoint hook where generated code does, then asserts (a) nothing
/// collects below the threshold, (b) the live-block peak stays bounded while
/// the total keeps growing - the Â§8.3 proof without stress mode, and the
/// assertion that fails against the old arena, where live could never fall -
/// and (c) the one rooted survivor is untouched. The stress leg skips the
/// threshold-gating phase (there every safepoint collects).
#[test]
fn default_collection_keeps_the_live_set_bounded() {
    let harness = r#"
#include <stdio.h>
#include <stdlib.h>
#include <stddef.h>
#include <stdint.h>
typedef struct NS_Gc_Shape NS_Gc_Shape;
extern const NS_Gc_Shape NS_SHAPE_LEAF;
extern void* astra_gc_alloc(const NS_Gc_Shape* shape, size_t n);
extern void astra_gc_maybe_collect(void);
extern size_t astra_gc_collected_count(void);
extern size_t astra_arena_live_count(void);
extern size_t astra_arena_total_count(void);
extern size_t astra_gc_frame_enter(size_t slots);
extern void astra_gc_publish(size_t index, void* payload);
int main(void) {
    const char* stress = getenv("ASTRA_GC_STRESS");
    int is_stress = (stress && stress[0] == '1' && stress[1] == '\0');
    size_t rf = astra_gc_frame_enter(1);
    unsigned char* keep = (unsigned char*)astra_gc_alloc(&NS_SHAPE_LEAF, 256);
    keep[0] = 7;
    astra_gc_publish(rf + 0, keep);
    if (!is_stress) {
        size_t before = astra_gc_collected_count();
        for (int i = 0; i < 16; i++) {
            unsigned char* t = (unsigned char*)astra_gc_alloc(&NS_SHAPE_LEAF, 4096);
            t[0] = 1;
            astra_gc_maybe_collect();
        }
        if (astra_gc_collected_count() != before) { printf("EARLY_COLLECT_FAIL\n"); return 1; }
    }
    for (int i = 0; i < 2000; i++) {
        unsigned char* t = (unsigned char*)astra_gc_alloc(&NS_SHAPE_LEAF, 4096);
        t[0] = (unsigned char)i;
        astra_gc_maybe_collect();
    }
    if (astra_arena_total_count() < 1500) { printf("TOTAL_FAIL\n"); return 2; }
    if (astra_arena_live_count() > 500) { printf("UNBOUNDED_FAIL\n"); return 3; }
    if (astra_gc_collected_count() == 0) { printf("NO_COLLECTION_FAIL\n"); return 4; }
    if (keep[0] != 7) { printf("SURVIVOR_FAIL\n"); return 5; }
    printf("DEFAULT_BOUNDED_OK\n");
    return 0;
}
"#;
    let Some((ok, stdout, stderr)) = hosted_build_and_run(harness) else {
        eprintln!("skipping default_collection_keeps_the_live_set_bounded: no hosted compiler");
        return;
    };
    assert!(ok, "default-collection harness did not run:\n{stderr}");
    assert!(
        stdout.contains("DEFAULT_BOUNDED_OK"),
        "default collection did not bound the live set: {stdout}"
    );
}

#[test]
fn roots_survive_stress_collection_at_every_allocation() {
    let src = r#"
pub fn main() -> i32 {
    let mut keep = [3, 1, 4]
    let mut i = 0
    while i < 4 {
        let scratch = [i, i + 1]
        keep.push(scratch[1])
        i = i + 1
    }
    println(keep.len())
    println(keep[0])
    println(keep[6])
    return 0
}
"#;
    let out = compile_and_emit(src);
    assert_clang_ok(&out);
    let Some((ok, stdout, stderr)) =
        hosted_build_and_run_with_env(&out, &[("ASTRA_GC_STRESS", "1")])
    else {
        eprintln!(
            "skipping roots_survive_stress_collection_at_every_allocation: no hosted compiler"
        );
        return;
    };
    assert!(ok, "stress program failed:\n{stderr}");
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec!["7", "3", "4"],
        "a live root was collected under stress"
    );
}

/// GC-001 Phase B Â§5.3: a managed argument is materialised into a published
/// temporary before a later argument (or the call) can allocate. Without the
/// hoist, the first array literal would be unreachable while the second one is
/// built and would be collected under stress.
#[test]
fn managed_arguments_are_materialised_before_calls() {
    let src = r#"
fn take(first: [i32], second: [i32]) -> usize {
    return first.len() + second.len()
}

pub fn main() -> i32 {
    println(take([1, 2], [3, 4]))
    let seed = [5]
    println(take(seed, [6, 7, 8]))
    return 0
}
"#;
    let out = compile_and_emit(src);
    assert!(
        out.contains("__arg") && out.contains("astra_gc_publish(_rf + "),
        "expected managed arguments to be hoisted into published temporaries:\n{out}"
    );
    // Scalars are not hoisted.
    assert!(
        !out.contains("int32_t __arg"),
        "scalar arguments must not be materialised:\n{out}"
    );
    assert_clang_ok(&out);
    let Some((ok, stdout, stderr)) =
        hosted_build_and_run_with_env(&out, &[("ASTRA_GC_STRESS", "1")])
    else {
        eprintln!("skipping managed_arguments_are_materialised_before_calls: no hosted compiler");
        return;
    };
    assert!(ok, "stress program failed:\n{stderr}");
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec!["4", "4"],
        "an argument temporary was collected under stress"
    );
}

/// GC-001 Â§8.3: the first proof that collection actually happens - a loop that
/// allocates without publishing keeps the live count bounded while the total
/// grows. Against the pre-GC arena the live count would equal the total.
#[test]
fn stress_collection_keeps_the_live_set_bounded() {
    let harness = r#"
#include <stdio.h>
#include <stddef.h>
#include <stdint.h>
typedef struct NS_Gc_Shape NS_Gc_Shape;
extern const NS_Gc_Shape NS_SHAPE_LEAF;
extern void* astra_gc_alloc(const NS_Gc_Shape* shape, size_t n);
extern size_t astra_arena_live_count(void);
extern size_t astra_arena_total_count(void);
extern size_t astra_gc_collected_count(void);
int main(void) {
    for (int i = 0; i < 64; i++) {
        void* block = astra_gc_alloc(&NS_SHAPE_LEAF, 32);
        if (!block) { printf("ALLOC_FAIL\n"); return 1; }
    }
    if (astra_arena_total_count() != 64) { printf("TOTAL_FAIL\n"); return 2; }
    if (astra_arena_live_count() != 1) { printf("LIVE_FAIL\n"); return 3; }
    if (astra_gc_collected_count() != 64) { printf("COLLECT_FAIL\n"); return 4; }
    printf("BOUNDED_OK\n");
    return 0;
}
"#;
    let Some((ok, stdout, stderr)) =
        hosted_build_and_run_with_env(harness, &[("ASTRA_GC_STRESS", "1")])
    else {
        eprintln!("skipping stress_collection_keeps_the_live_set_bounded: no hosted compiler");
        return;
    };
    assert!(ok, "bounded harness did not run:\n{stderr}");
    assert!(
        stdout.contains("BOUNDED_OK"),
        "collection did not bound the live set: {stdout}"
    );
}

/// GC-001 Â§8.5: a `bytes` slice is an interior pointer. Once the owning local
/// is reassigned, only the slice keeps the block alive; the directory resolves
/// the interior pointer on every collection, so the view stays readable.
#[test]
fn interior_slice_keeps_its_block_alive_under_stress() {
    let src = r#"
pub fn main() -> i32 {
    let mut buffer = bytes.new(4)
    buffer[0] = 65
    buffer[1] = 66
    buffer[2] = 67
    let part = buffer.slice(1, 3)
    buffer = bytes.new(1)
    let scratch = bytes.new(8)
    println(part[0])
    println(part.len())
    println(scratch.len())
    return 0
}
"#;
    let out = compile_and_emit(src);
    assert_clang_ok(&out);
    let Some((ok, stdout, stderr)) =
        hosted_build_and_run_with_env(&out, &[("ASTRA_GC_STRESS", "1")])
    else {
        eprintln!("skipping interior_slice_keeps_its_block_alive_under_stress: no hosted compiler");
        return;
    };
    assert!(ok, "stress program failed:\n{stderr}");
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec!["66", "2", "8"],
        "an interior slice lost its block under stress"
    );
}

/// Array growth must route its old buffer through the managed family
/// (`astra_gc_realloc`/`astra_gc_free`), not bare `free`, so the tracker stays
/// in sync across a growth pattern.
#[test]
fn allocation_heavy_program_runs_clean_after_shutdown() {
    let src = r#"
pub fn main() -> i32 {
    let mut totals = [0]
    let mut i: i32 = 1
    while i < 200 {
        totals.push(i)
        i = i + 1
    }
    println(totals.len())
    return 0
}
"#;
    let Some((ok, stdout, stderr)) = hosted_build_and_run(&compile_and_emit(src)) else {
        eprintln!(
            "skipping allocation_heavy_program_runs_clean_after_shutdown: no hosted compiler"
        );
        return;
    };
    assert!(ok, "program failed:\n{stderr}");
    assert_eq!(stdout.trim(), "200");
}

#[test]
fn defer_runs_in_lifo_order() {
    let src = r#"
module test.defer_order

pub fn main() {
    println("start")
    defer println("defer-1")
    defer println("defer-2")
    println("end")
}
"#;
    let out = compile_and_emit(src);
    assert_clang_ok(&out);
    let pos_start = out.find("\"start\"").expect("start present");
    let pos_end = out.find("\"end\"").expect("end present");
    let pos_def2 = out.find("\"defer-2\"").expect("defer-2 present");
    let pos_def1 = out.find("\"defer-1\"").expect("defer-1 present");
    assert!(
        pos_start < pos_end && pos_end < pos_def2 && pos_def2 < pos_def1,
        "expected LIFO defer ordering in generated C"
    );
    if let Some((ok, stdout, stderr)) = hosted_build_and_run(&out) {
        assert!(ok, "execution failed:\nstderr:\n{stderr}");
        let lines: Vec<&str> = stdout.lines().collect();
        assert_eq!(lines, vec!["start", "end", "defer-2", "defer-1"]);
    }
}

#[test]
fn defer_runs_on_early_return() {
    let src = r#"
module test.defer_return

fn check(x: i32) -> i32 {
    defer println("cleanup")
    if x > 0 {
        return x * 2
    }
    return 0
}

pub fn main() {
    let v = check(5)
    println(v)
}
"#;
    let out = compile_and_emit(src);
    assert_clang_ok(&out);
    let fn_body =
        &out[out.find("ns_check").unwrap()..out.find("int main(void)").unwrap_or(out.len())];
    let pos_cleanup = fn_body.find("\"cleanup\"").expect("cleanup present");
    let pos_ret = fn_body
        .find("return v_x * 2")
        .or_else(|| fn_body.find("return astra_mul"))
        .expect("return present");
    assert!(
        pos_cleanup < pos_ret,
        "expected cleanup before return in generated C"
    );
    if let Some((ok, stdout, stderr)) = hosted_build_and_run(&out) {
        assert!(ok, "execution failed:\nstderr:\n{stderr}");
        let lines: Vec<&str> = stdout.lines().collect();
        assert_eq!(lines, vec!["cleanup", "10"]);
    }
}

#[test]
fn end_to_end_native_execution() {
    let src = r#"
module test.e2e

struct Point { x: i32, y: i32 }

fn add_points(a: Point, b: Point) -> Point {
    return Point { x: a.x + b.x, y: a.y + b.y }
}

pub fn main() {
    let p1 = Point { x: 10, y: 20 }
    let p2 = Point { x: 30, y: 40 }
    let p3 = add_points(p1, p2)
    assert(p3.x == 40)
    assert(p3.y == 60)
    println(p3.x)
    println(p3.y)
}
"#;
    let out = compile_and_emit(src);
    assert!(out.contains("NS_Point"), "{out}");
    assert!(out.contains("ns_add_points"), "{out}");
    assert!(out.contains("int main(void)"), "{out}");
    assert_clang_ok(&out);
    if let Some((ok, stdout, stderr)) = hosted_build_and_run(&out) {
        assert!(ok, "execution failed:\nstderr:\n{stderr}");
        let lines: Vec<&str> = stdout.lines().collect();
        assert_eq!(lines, vec!["40", "60"]);
    }
}

/// Regression: arm bodies are emitted through the `pre` side buffer. A pending
/// `pre` flush used to escape the arm it belonged to, so `99 => { break }` ran
/// in the wildcard branch and the accumulator never updated (the `early_exit`
/// conformance case printed `-1` instead of `3`).
#[test]
fn match_arm_statements_stay_inside_their_branch() {
    let src = r#"
fn summarize(values: [i32]) -> i32 {
    let mut total = 0
    for value in values {
        if value < 0 {
            continue
        }
        match value {
            99 => { break }
            _ => { total = total + value }
        }
    }
    if total == 0 {
        return -1
    }
    return total
}

pub fn main() -> i32 {
    println(summarize([-5, 1, 2, 99, 3]))
    println(summarize([0]))
    println(summarize([]))
    return 0
}
"#;
    let out = compile_and_emit(src);
    assert_clang_ok(&out);

    let if_pos = out
        .find("if (v_value == 99)")
        .unwrap_or_else(|| panic!("literal arm missing:\n{out}"));
    let else_pos = if_pos
        + out[if_pos..]
            .find("} else {")
            .unwrap_or_else(|| panic!("wildcard arm missing:\n{out}"));
    let break_pos = if_pos
        + out[if_pos..]
            .find("break;")
            .unwrap_or_else(|| panic!("break missing:\n{out}"));
    let add_pos = else_pos
        + out[else_pos..]
            .find("v_total = astra_add_i32")
            .unwrap_or_else(|| panic!("accumulator update missing:\n{out}"));

    assert!(
        if_pos < break_pos && break_pos < else_pos,
        "`break` must stay inside the literal arm:\n{out}"
    );
    assert!(
        else_pos < add_pos,
        "accumulator update must stay inside the wildcard arm:\n{out}"
    );

    if let Some((ok, stdout, stderr)) = hosted_build_and_run(&out) {
        assert!(ok, "execution failed:\nstderr:\n{stderr}");
        let lines: Vec<&str> = stdout.lines().collect();
        assert_eq!(lines, vec!["3", "-1", "-1"]);
    }
}

/// `Array<T>.get(i)` was implemented by the checker but not by the C emitter.
/// It must return `Option<T>` and stay in bounds instead of using the panicking
/// index path.
#[test]
fn array_get_returns_bounded_option() {
    let src = r#"
pub fn main() -> i32 {
    let xs = [10, 20, 30]
    println(xs.get(1).unwrap_or(0))
    println(xs.get(9).unwrap_or(-1))
    println(xs.get(0).is_some())
    return 0
}
"#;
    let out = compile_and_emit(src);
    assert!(
        out.contains("astra_array_index"),
        "expected the array runtime helper:\n{out}"
    );
    assert!(
        out.contains("NS_Option_i32"),
        "expected an Option<i32> result:\n{out}"
    );
    assert_clang_ok(&out);
    if let Some((ok, stdout, stderr)) = hosted_build_and_run(&out) {
        assert!(ok, "execution failed:\nstderr:\n{stderr}");
        let lines: Vec<&str> = stdout.lines().collect();
        assert_eq!(lines, vec!["20", "-1", "true"]);
    }
}

#[test]
fn library_emission_omits_main_and_exports_public_functions() {
    let modules = &[(
        "src/lib.ns",
        "module demo.lib\n\npub fn add(a: i32, b: i32) -> i32 { return a + b }\n\npub fn main() -> i32 { return add(20, 22) }\n",
    )];
    let executable =
        try_compile_project_kind(modules, EmitKind::Executable).expect("executable emission");
    let library = try_compile_project_kind(modules, EmitKind::Library).expect("library emission");

    let exe_src = project_source(&executable, "src/lib.ns");
    let lib_src = project_source(&library, "src/lib.ns");
    assert!(
        exe_src.contains("int main(void)"),
        "executable emission must keep the entry wrapper:\n{exe_src}"
    );
    assert!(
        !lib_src.contains("int main(void)"),
        "library emission must not emit an entry wrapper:\n{lib_src}"
    );
    assert!(
        lib_src.contains("ns_src_lib_add"),
        "library function must stay external:\n{lib_src}"
    );
    assert!(
        project_header(&library, "src/lib.ns").contains("ns_src_lib_add"),
        "library header must expose the public symbol"
    );
    assert_clang_ok(lib_src);
}

/// `@export_as` (spec Â§11.5): each listed instantiation is emitted as a
/// concrete, externally visible function under the author-chosen symbol, the
/// header exposes it, and a hand-written C consumer can call it.
#[test]
fn export_as_emits_named_instantiations_callable_from_c() {
    let modules = &[(
        "src/lib.ns",
        r#"module demo.lib

@export_as("ns_demo_identity_i32", T = i32)
@export_as("ns_demo_identity_str", T = str)
pub fn identity<T>(value: T) -> T {
    return value
}
"#,
    )];
    let library = try_compile_project_kind(modules, EmitKind::Library).expect("library emission");
    let src = project_source(&library, "src/lib.ns");
    let header = project_header(&library, "src/lib.ns");

    assert!(
        src.contains("ns_demo_identity_i32"),
        "the i32 instantiation must be emitted under the author symbol:\n{src}"
    );
    assert!(
        src.contains("ns_demo_identity_str"),
        "the str instantiation must be emitted under the author symbol:\n{src}"
    );
    assert!(
        header.contains("ns_demo_identity_i32") && header.contains("ns_demo_identity_str"),
        "the header must expose both instantiation symbols:\n{header}"
    );
    assert_clang_ok(src);

    // A hand-written consumer calls the exported instantiation.
    let consumer =
        format!("{src}\nint main(void) {{ return ns_demo_identity_i32(41) == 41 ? 0 : 1; }}\n");
    if let Some((ok, _stdout, stderr)) = hosted_build_and_run(&consumer) {
        assert!(ok, "consumer failed to link or run:\n{stderr}");
    }
}
/// GC-001 Â§5.8: a managed value returned across the C ABI is pinned for the
/// run, so it survives a collection while the foreign module still holds it.
#[test]
fn library_pins_values_returned_across_the_c_boundary() {
    let modules = &[(
        "src/lib.ns",
        r#"module demo.lib

pub fn numbers() -> [i32] {
    return [10, 20, 30]
}

pub fn first(xs: [i32]) -> i32 {
    return xs.get(0).unwrap_or(-1)
}
"#,
    )];
    let library = try_compile_project_kind(modules, EmitKind::Library).expect("library emission");
    let src = project_source(&library, "src/lib.ns");
    assert_eq!(
        src.matches("    astra_gc_pin(").count(),
        1,
        "only the exported managed return may pin:\n{src}"
    );
    assert_clang_ok(src);

    let consumer = r#"#include <stdio.h>
#include "src_lib.h"

int main(void) {
    NS_Array xs = ns_src_lib_numbers();
    astra_gc_collect();
    const int32_t* items = (const int32_t*)xs.data;
    printf("%zu %d %d %d\n", xs.len, items[0], items[1], items[2]);
    printf("%zu\n", astra_gc_pin_count());
    /* Borrowed by the foreign module: passing the value back in is not a
       return and must not add another pin. */
    size_t before = astra_gc_pin_count();
    printf("%d\n", ns_src_lib_first(xs));
    printf("%zu\n", astra_gc_pin_count() - before);
    astra_runtime_shutdown();
    return 0;
}
"#;
    let Some((ok, stdout, stderr)) =
        hosted_build_library_and_consumer(&library, "src/lib.ns", consumer)
    else {
        return;
    };
    assert!(ok, "consumer failed:\n{stderr}");
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines, vec!["3 10 20 30", "1", "10", "0"]);
}

/// GC-001 Â§5.8: pinning is a library-ABI rule. Executable builds and private
/// helpers return values that never cross the boundary, so they never pin;
/// every exported managed return â€” including a constructed `Err` payload â€” does.
#[test]
fn only_library_exports_pin_managed_returns() {
    let modules = &[(
        "src/lib.ns",
        r#"module demo.lib

pub struct Bad(str)

fn helper() -> [i32] {
    return [1]
}

pub fn exported() -> [i32] {
    return helper()
}

pub fn reject() -> i32 ! Bad {
    return !Bad("boom")
}
"#,
    )];
    let library = try_compile_project_kind(modules, EmitKind::Library).expect("library emission");
    let executable =
        try_compile_project_kind(modules, EmitKind::Executable).expect("executable emission");
    let lib_src = project_source(&library, "src/lib.ns");
    let exe_src = project_source(&executable, "src/lib.ns");
    // `exported` pins its array; `reject` pins the managed `str` in its error.
    // `helper` is private and pins nothing.
    assert_eq!(
        lib_src.matches("    astra_gc_pin(").count(),
        2,
        "expected one pin for the exported return and one for the error:\n{lib_src}"
    );
    assert!(
        !exe_src.contains("    astra_gc_pin("),
        "executable builds have no C ABI, so nothing may pin:\n{exe_src}"
    );
    assert_clang_ok(lib_src);

    let consumer = r#"#include <stdio.h>
#include "src_lib.h"

int main(void) {
    NS_Result_i32_src_lib_Bad r = ns_src_lib_reject();
    astra_gc_collect();
    printf("%d %.*s\n", r.ok, (int)r.error._0.len, r.error._0.data);
    printf("%zu\n", astra_gc_pin_count());
    astra_runtime_shutdown();
    return 0;
}
"#;
    let Some((ok, stdout, stderr)) =
        hosted_build_library_and_consumer(&library, "src/lib.ns", consumer)
    else {
        return;
    };
    assert!(ok, "consumer failed:\n{stderr}");
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines, vec!["0 boom", "1"]);
}

/// CONC-001 A2/B3: a thread-per-spawn task sends into a bounded channel while
/// the parent parks in `receive`.
#[test]
fn channels_and_threaded_spawn_run_the_corpus_semantics() {
    let src = r#"
fn produce(channel: Channel<str>) -> () ! ChannelError {
    channel.send("hello")!
    channel.send("world")!
}

pub fn main() -> i32 {
    let channel = Channel.create<str>()
    spawn || {
        match produce(channel) {
            Ok(value) => (),
            Err(error) => println("send failed"),
        }
    }
    match channel.receive() {
        Ok(message) => println(message),
        Err(error) => println("closed"),
    }
    match channel.receive() {
        Ok(message) => println(message),
        Err(error) => println("closed"),
    }
    channel.close()
    match channel.send("late") {
        Ok(value) => println("sent late"),
        Err(error) => println("closed send"),
    }
    return 0
}
"#;
    let out = compile_and_emit(src);
    for needle in [
        "astra_channel_new",
        "astra_channel_send",
        "astra_channel_receive",
        "astra_channel_close",
        "NS_ChannelError",
        "NS_Task_Unit",
    ] {
        assert!(out.contains(needle), "missing {needle}:\n{out}");
    }
    // A fallible call in a match scrutinee runs once, not once per dispatch
    // read (the child would otherwise send every message twice).
    assert_eq!(
        out.matches("ns_produce(v_channel)").count(),
        1,
        "fallible scrutinee was evaluated more than once:\n{out}"
    );
    assert_clang_ok(&out);
    if let Some((ok, stdout, stderr)) = hosted_build_and_run(&out) {
        assert!(ok, "execution failed:\nstderr:\n{stderr}");
        let lines: Vec<&str> = stdout.lines().collect();
        assert_eq!(lines, vec!["hello", "world", "closed send"]);
    }
    // Same program with a collection at every managed allocation. Channel state
    // lives in the shared heap, which is never a collection target; messages
    // still cross the task heaps correctly.
    if let Some((ok, stdout, stderr)) =
        hosted_build_and_run_with_env(&out, &[("ASTRA_GC_STRESS", "1")])
    {
        assert!(ok, "stress execution failed:\nstderr:\n{stderr}");
        let lines: Vec<&str> = stdout.lines().collect();
        assert_eq!(
            lines,
            vec!["hello", "world", "closed send"],
            "channel state was collected under stress"
        );
    }
}

/// CONC-001 9.3: a managed message is deep-copied into the shared channel heap
/// on send, so receiving it still works after the sender's heap is released by
/// an explicit join.
#[test]
fn channel_message_survives_the_sender_heap_after_join() {
    let src = r#"
fn show(message: bytes) -> () {
    println(message.len())
    println(message[0])
    println(message[1])
    println(message[2])
}

pub fn main() -> i32 {
    let channel = Channel.create<bytes>()
    let task = spawn || {
        let mut buffer = bytes.new(3)
        buffer[0] = 65
        buffer[1] = 66
        buffer[2] = 67
        match channel.send(buffer) {
            Ok(value) => (),
            Err(error) => println("send failed"),
        }
    }
    task.join()
    match channel.receive() {
        Ok(message) => show(message),
        Err(error) => println("closed"),
    }
    return 0
}
"#;
    let out = compile_and_emit(src);
    assert_clang_ok(&out);
    for env in [None, Some([("ASTRA_GC_STRESS", "1")])] {
        let run = match env {
            None => hosted_build_and_run(&out),
            Some(env) => hosted_build_and_run_with_env(&out, &env),
        };
        let Some((ok, stdout, stderr)) = run else {
            return;
        };
        assert!(ok, "execution failed:\nstderr:\n{stderr}");
        assert_eq!(
            stdout.lines().collect::<Vec<_>>(),
            vec!["3", "65", "66", "67"],
            "message did not survive the sender heap release"
        );
    }
}

/// CONC-001 A2/C2: a captured managed value is copied into the child heap, so
/// the child can read a nested array while the parent keeps its own copy.
#[test]
fn spawn_copies_managed_captures_into_its_own_heap() {
    let src = r#"
pub fn main() -> i32 {
    let values = [[1, 2], [3, 4]]
    let task = spawn || { values[0][1] + values[1][0] }
    let sum = task.join()
    println(sum + values[1][1])
    return 0
}
"#;
    let out = compile_and_emit(src);
    assert!(out.contains("astra_gc_copy_into"), "{out}");
    assert_clang_ok(&out);
    for env in [None, Some([("ASTRA_GC_STRESS", "1")])] {
        let run = match env {
            None => hosted_build_and_run(&out),
            Some(env) => hosted_build_and_run_with_env(&out, &env),
        };
        let Some((ok, stdout, stderr)) = run else {
            return;
        };
        assert!(ok, "execution failed:\nstderr:\n{stderr}");
        assert_eq!(stdout.lines().collect::<Vec<_>>(), vec!["9"]);
    }
}

/// CONC-001 A2/C2: a managed result is copied out of the child heap before the
/// heap is released, so the parent can keep using it after the join.
#[test]
fn spawn_result_is_copied_out_before_the_child_heap_is_released() {
    let src = r#"
pub fn main() -> i32 {
    let task = spawn || {
        let inner = [[5, 6], [7, 8]]
        inner
    }
    let values = task.join()
    println(values[0][1] + values[1][0])
    return 0
}
"#;
    let out = compile_and_emit(src);
    assert_clang_ok(&out);
    for env in [None, Some([("ASTRA_GC_STRESS", "1")])] {
        let run = match env {
            None => hosted_build_and_run(&out),
            Some(env) => hosted_build_and_run_with_env(&out, &env),
        };
        let Some((ok, stdout, stderr)) = run else {
            return;
        };
        assert!(ok, "execution failed:\nstderr:\n{stderr}");
        assert_eq!(stdout.lines().collect::<Vec<_>>(), vec!["13"]);
    }
}

/// A task is owned by its enclosing block: the `if` block waits before the
/// parent prints, so the child's line is always first.
#[test]
fn spawn_is_joined_when_its_enclosing_block_exits() {
    let src = r#"
pub fn main() -> i32 {
    let mut once = 0
    while once == 0 {
        once = 1
        spawn || { println("child") }
    }
    println("parent")
    return 0
}
"#;
    let out = compile_and_emit(src);
    assert!(out.contains("astra_task_join"), "{out}");
    assert_clang_ok(&out);
    for env in [None, Some([("ASTRA_GC_STRESS", "1")])] {
        let run = match env {
            None => hosted_build_and_run(&out),
            Some(env) => hosted_build_and_run_with_env(&out, &env),
        };
        let Some((ok, stdout, stderr)) = run else {
            return;
        };
        assert!(ok, "execution failed:\nstderr:\n{stderr}");
        assert_eq!(stdout.lines().collect::<Vec<_>>(), vec!["child", "parent"]);
    }
}

/// Captures are copied, so a mutation inside the task is not shared with the
/// parent (the portable core forbids shared mutable state).
#[test]
fn spawn_capture_is_isolated_from_the_parent() {
    let src = r#"
pub fn main() -> i32 {
    let mut x = 1
    let task = spawn || {
        x = x + 10
        x
    }
    let value = task.join()
    println(x)
    println(value)
    return 0
}
"#;
    let out = compile_and_emit(src);
    assert_clang_ok(&out);
    let Some((ok, stdout, stderr)) = hosted_build_and_run(&out) else {
        return;
    };
    assert!(ok, "execution failed:\nstderr:\n{stderr}");
    assert_eq!(stdout.lines().collect::<Vec<_>>(), vec!["1", "11"]);
}

/// TaskError option 1: a child panic observed at `join` fails the joining task
/// with the structured `TaskError`, not the raw child panic.
#[test]
fn joined_task_panic_is_a_task_error() {
    let src = r#"
pub fn main() -> i32 {
    let task = spawn || {
        panic("task boom")
        0
    }
    task.join()
    println("after")
    return 0
}
"#;
    let out = compile_and_emit(src);
    assert_clang_ok(&out);
    let Some((ok, _stdout, stderr)) = hosted_build_and_run(&out) else {
        return;
    };
    assert!(!ok, "a joined child panic must fail the parent task");
    assert!(
        stderr.contains("panic: TaskError: task boom"),
        "expected a structured TaskError, got:\n{stderr}"
    );
}

/// TaskError option 1: `canceled()` reports cancellation state without
/// joining; a request after completion is a no-op.
#[test]
fn task_canceled_exposes_completion_state() {
    let src = r#"
pub fn main() -> i32 {
    let task = spawn || { 42 }
    let value = task.join()
    task.cancel()
    println(task.canceled())
    println(value)
    return 0
}
"#;
    let out = compile_and_emit(src);
    assert!(out.contains("astra_task_canceled"), "{out}");
    assert_clang_ok(&out);
    let Some((ok, stdout, stderr)) = hosted_build_and_run(&out) else {
        return;
    };
    assert!(ok, "execution failed:\nstderr:\n{stderr}");
    assert_eq!(stdout.lines().collect::<Vec<_>>(), vec!["false", "42"]);
}

/// D28/CONC-001: a spawn resolves free names from the scope active at the
/// spawn site. A shadowed binding in an earlier block or loop is out of scope
/// and must not supply the capture's type (it would otherwise emit a closure
/// field of the shadow's type).
#[test]
fn spawn_capture_ignores_shadowed_block_and_loop_bindings() {
    let src = r#"
pub fn main() -> i32 {
    let value = 1
    {
        let value = "block"
        println(value)
    }
    for value in ["loop"] {
        println(value)
    }
    let task = spawn || { value }
    let captured = task.join()
    println(captured)
    return 0
}
"#;
    let out = compile_and_emit(src);
    assert_clang_ok(&out);
    let Some((ok, stdout, stderr)) = hosted_build_and_run(&out) else {
        return;
    };
    assert!(ok, "execution failed:\nstderr:\n{stderr}");
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec!["block", "loop", "1"]
    );
}

/// A match arm's pattern binding is scoped to that arm. A spawn after the
/// match must capture the enclosing binding, not the arm's shadow.
#[test]
fn spawn_capture_ignores_shadowed_match_arm_bindings() {
    let src = r#"
fn shadow() -> Option<str> {
    return Some("match")
}

pub fn main() -> i32 {
    let value = 1
    match shadow() {
        Some(value) => println(value),
        _ => {},
    }
    let task = spawn || { value }
    let captured = task.join()
    println(captured)
    return 0
}
"#;
    let out = compile_and_emit(src);
    assert_clang_ok(&out);
    let Some((ok, stdout, stderr)) = hosted_build_and_run(&out) else {
        return;
    };
    assert!(ok, "execution failed:\nstderr:\n{stderr}");
    assert_eq!(stdout.lines().collect::<Vec<_>>(), vec!["match", "1"]);
}

/// A panic in a task fails the parent's run: the process exits non-zero with
/// the child's panic message instead of the parent silently joining.
#[test]
fn a_child_panic_fails_the_run() {
    let src = r#"
pub fn main() {
    let task = spawn || {
        panic("child boom")
        0
    }
    task.join()
}
"#;
    let out = compile_and_emit(src);
    assert_clang_ok(&out);
    let Some((ok, _stdout, stderr)) = hosted_build_and_run(&out) else {
        return;
    };
    assert!(!ok, "a child panic must fail the process");
    assert!(stderr.contains("child boom"), "stderr:\n{stderr}");
}

/// B3: a receive that waits past the watchdog is a structured deadlock, not a
/// spin. The environment override keeps the test quick.
#[test]
fn an_empty_channel_receive_times_out_into_a_deadlock_panic() {
    let src = r#"
pub fn main() {
    let channel = Channel.create<i32>()
    match channel.receive() {
        Ok(value) => (),
        Err(error) => (),
    }
}
"#;
    let out = compile_and_emit(src);
    assert_clang_ok(&out);
    let Some((ok, _stdout, stderr)) =
        hosted_build_and_run_with_env(&out, &[("ASTRA_CHANNEL_DEADLOCK_TIMEOUT", "0.05")])
    else {
        return;
    };
    assert!(!ok, "an empty receive must fail after the watchdog");
    assert!(stderr.contains("channel deadlock"), "stderr:\n{stderr}");
}

/// B3: a bounded channel applies backpressure. The seventeenth send on the
/// default 16-slot buffer waits, then fails the watchdog.
#[test]
fn a_full_channel_send_times_out_into_a_deadlock_panic() {
    let src = r#"
pub fn main() {
    let channel = Channel.create<i32>()
    let mut i = 0
    while i < 20 {
        match channel.send(i) {
            Ok(value) => (),
            Err(error) => (),
        }
        i = i + 1
    }
}
"#;
    let out = compile_and_emit(src);
    assert_clang_ok(&out);
    let Some((ok, _stdout, stderr)) =
        hosted_build_and_run_with_env(&out, &[("ASTRA_CHANNEL_DEADLOCK_TIMEOUT", "0.05")])
    else {
        return;
    };
    assert!(!ok, "a full send must fail after the watchdog");
    assert!(stderr.contains("channel deadlock"), "stderr:\n{stderr}");
}

/// D1: cancellation is polled at managed allocations and GC safepoints. The
/// child reports readiness, then allocates in a long loop; the parent cancels
/// and joins. The loop never stages a value, so the join raises the structured
/// cancellation `TaskError` instead of waiting for the loop.
#[test]
fn a_cancelled_task_stops_at_the_next_allocation() {
    let src = r#"
pub fn main() {
    let ready = Channel.create<i32>()
    let task = spawn || {
        match ready.send(1) {
            Ok(value) => (),
            Err(error) => (),
        }
        let mut i = 0
        while i < 1000000000 {
            let block = [i, i + 1]
            i = i + 1
        }
        i
    }
    match ready.receive() {
        Ok(value) => (),
        Err(error) => (),
    }
    task.cancel()
    println(task.join())
}
"#;
    let out = compile_and_emit(src);
    assert_clang_ok(&out);
    let Some((ok, stdout, stderr)) = hosted_build_and_run(&out) else {
        return;
    };
    assert!(!ok, "a cancelled join must raise TaskError");
    assert_eq!(stdout, "", "the join must not return a value");
    assert!(
        stderr.contains("panic: TaskError: task was cancelled"),
        "expected a cancellation TaskError; stderr:\n{stderr}"
    );
}

/// D1: cancellation interrupts a blocked channel operation via the sliced
/// wait, not the watchdog. A short watchdog makes the distinction observable:
/// if cancellation fails, the child panics at the deadline with the deadlock
/// message instead of the cancellation `TaskError`.
#[test]
fn cancelling_a_blocked_receive_interrupts_the_wait() {
    let src = r#"
pub fn main() {
    let ready = Channel.create<i32>()
    let task = spawn || {
        match ready.send(1) {
            Ok(value) => (),
            Err(error) => (),
        }
        let empty = Channel.create<i32>()
        match empty.receive() {
            Ok(value) => (),
            Err(error) => (),
        }
    }
    match ready.receive() {
        Ok(value) => (),
        Err(error) => (),
    }
    task.cancel()
    task.join()
    println("done")
}
"#;
    let out = compile_and_emit(src);
    assert_clang_ok(&out);
    let Some((ok, stdout, stderr)) =
        hosted_build_and_run_with_env(&out, &[("ASTRA_CHANNEL_DEADLOCK_TIMEOUT", "1")])
    else {
        return;
    };
    assert!(
        !ok,
        "a cancelled join must raise TaskError before the watchdog"
    );
    assert_eq!(stdout, "", "the join must not reach the next statement");
    assert!(
        stderr.contains("panic: TaskError: task was cancelled"),
        "expected a cancellation TaskError; stderr:\n{stderr}"
    );
    assert!(
        !stderr.contains("deadlock"),
        "cancellation must interrupt the wait, not wait for the watchdog; stderr:\n{stderr}"
    );
}

/// Cancelling a task that already finished (and was joined) is a no-op: a
/// second join still returns the stored value.
#[test]
fn cancelling_a_finished_task_is_a_no_op() {
    let src = r#"
pub fn main() {
    let task = spawn || {
        7
    }
    println(task.join())
    task.cancel()
    println(task.join())
}
"#;
    let out = compile_and_emit(src);
    assert_clang_ok(&out);
    let Some((ok, stdout, stderr)) = hosted_build_and_run(&out) else {
        return;
    };
    assert!(
        ok,
        "cancelling a finished task must not fail; stderr:\n{stderr}"
    );
    assert_eq!(stdout.replace("\r\n", "\n"), "7\n7\n");
}

/// CONC-001 C2: channel handles and queued messages live in the shared channel
/// heap, not in the creating task's heap. The live count proves both blocks
/// exist there, and the round-trip proves the handle is usable.
#[test]
fn channel_state_lives_in_the_shared_heap() {
    let harness = r#"
#include <stdio.h>
#include <stddef.h>
#include <stdint.h>
#include <stdbool.h>
typedef struct NS_Gc_Shape NS_Gc_Shape;
extern const NS_Gc_Shape NS_SHAPE_LEAF;
extern void* astra_channel_new(size_t elem_size, const NS_Gc_Shape* elem_shape, const NS_Gc_Shape* handle_shape, const NS_Gc_Shape* data_shape);
extern bool astra_channel_send(void* channel, const void* value);
extern bool astra_channel_receive(void* channel, void* out);
extern size_t astra_channel_heap_live_count(void);
extern void astra_runtime_shutdown(void);
int main(void) {
    void* channel = astra_channel_new(sizeof(int32_t), &NS_SHAPE_LEAF, &NS_SHAPE_LEAF, &NS_SHAPE_LEAF);
    /* handle + message buffer, both in the shared heap. */
    if (astra_channel_heap_live_count() != 2) {
        printf("CHANNEL_BLOCKS_FAIL\n");
        return 1;
    }
    int32_t value = 42;
    if (!astra_channel_send(channel, &value)) { printf("SEND_FAIL\n"); return 2; }
    int32_t out = 0;
    if (!astra_channel_receive(channel, &out)) { printf("RECEIVE_FAIL\n"); return 3; }
    if (out != 42) { printf("VALUE_FAIL\n"); return 4; }
    printf("CHANNEL_OK\n");
    astra_runtime_shutdown();
    return 0;
}
"#;
    let Some((ok, stdout, stderr)) =
        hosted_build_and_run_with_env(harness, &[("ASTRA_GC_STRESS", "1")])
    else {
        eprintln!("skipping channel_state_lives_in_the_shared_heap: no hosted compiler");
        return;
    };
    assert!(ok, "channel harness did not run:\n{stderr}");
    assert!(
        stdout.contains("CHANNEL_OK"),
        "channel state was not usable: {stdout}"
    );
}

/// Each received message reclaims its shared-heap copy, so a long-lived channel
/// with a bounded queue does not grow the shared heap without bound.
#[test]
fn channel_messages_are_reclaimed_on_receive() {
    let harness = r#"
#include <stdio.h>
#include <stddef.h>
#include <stdint.h>
#include <stdbool.h>
typedef struct NS_Gc_Shape NS_Gc_Shape;
typedef struct { const uint8_t* data; size_t len; } NS_Bytes;
extern const NS_Gc_Shape NS_SHAPE_LEAF;
extern const NS_Gc_Shape NS_SHAPE_STR;
extern void* astra_channel_new(size_t elem_size, const NS_Gc_Shape* elem_shape, const NS_Gc_Shape* handle_shape, const NS_Gc_Shape* data_shape);
extern bool astra_channel_send(void* channel, const void* value);
extern bool astra_channel_receive(void* channel, void* out);
extern size_t astra_channel_heap_live_count(void);
extern void* astra_gc_alloc(const NS_Gc_Shape* shape, size_t n);
extern void astra_runtime_shutdown(void);
int main(void) {
    void* channel = astra_channel_new(sizeof(NS_Bytes), &NS_SHAPE_STR, &NS_SHAPE_LEAF, &NS_SHAPE_LEAF);
    size_t base = astra_channel_heap_live_count();
    for (int i = 0; i < 64; i++) {
        NS_Bytes message;
        message.data = (const uint8_t*)astra_gc_alloc(&NS_SHAPE_LEAF, 4);
        message.len = 4;
        ((uint8_t*)message.data)[0] = (uint8_t)i;
        if (!astra_channel_send(channel, &message)) { printf("SEND_FAIL\n"); return 1; }
        NS_Bytes out;
        if (!astra_channel_receive(channel, &out)) { printf("RECEIVE_FAIL\n"); return 2; }
        if (out.len != 4 || out.data[0] != (uint8_t)i) {
            printf("MESSAGE_FAIL\n");
            return 3;
        }
    }
    if (astra_channel_heap_live_count() != base) {
        printf("CHANNEL_LEAK_FAIL\n");
        return 4;
    }
    printf("CHANNEL_RECLAIM_OK\n");
    astra_runtime_shutdown();
    return 0;
}
"#;
    let Some((ok, stdout, stderr)) = hosted_build_and_run(harness) else {
        eprintln!("skipping channel_messages_are_reclaimed_on_receive: no hosted compiler");
        return;
    };
    assert!(ok, "reclaim harness did not run:\n{stderr}");
    assert!(
        stdout.contains("CHANNEL_RECLAIM_OK"),
        "messages grew the shared heap: {stdout}"
    );
}

#[test]
fn spawn_runs_on_a_thread_and_joins() {
    let src = r#"
pub fn main() {
    let task = spawn || { 21 + 21 }
    println(task.join())
}
"#;
    let out = compile_and_emit(src);
    assert!(out.contains("NS_Task_i32"), "{out}");
    assert!(out.contains("astra_task_start"), "{out}");
    assert!(out.contains("astra_task_join"), "{out}");
    assert_clang_ok(&out);
    if let Some((ok, stdout, stderr)) = hosted_build_and_run(&out) {
        assert!(ok, "execution failed:\nstderr:\n{stderr}");
        assert_eq!(stdout.lines().collect::<Vec<_>>(), vec!["42"]);
    }
}

// Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬ Map literal emission Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬

#[test]
fn test_map_literal_emits_map_new_and_set() {
    let src = r#"
module test.map_lit

fn get_len(m: {str: i32}) -> usize {
    return m.len()
}
"#;
    let out = compile_and_emit(src);
    // Map len call must appear.
    assert!(
        out.contains("astra_map_len"),
        "expected astra_map_len:\n{out}"
    );
    assert_clang_ok(&out);
}

#[test]
fn test_map_literal_construction() {
    let src = r#"
module test.map_construct

pub fn main() {
    let m: {str: i32} = { "alice": 10, "bob": 20 }
    let n = m.len()
}
"#;
    let out = compile_and_emit(src);
    assert!(
        out.contains("astra_map_new"),
        "expected astra_map_new:\n{out}"
    );
    assert!(
        out.contains("astra_map_set"),
        "expected astra_map_set:\n{out}"
    );
    assert!(
        out.contains("astra_map_len"),
        "expected astra_map_len:\n{out}"
    );
    assert_clang_ok(&out);
}

#[test]
fn test_map_contains_method() {
    let src = r#"
module test.map_contains

fn check(m: {str: i32}) -> bool {
    return m.contains("hello")
}
"#;
    let out = compile_and_emit(src);
    assert!(
        out.contains("astra_map_contains"),
        "expected astra_map_contains:\n{out}"
    );
    assert_clang_ok(&out);
}

#[test]
fn test_map_get_returns_option() {
    let src = r#"
module test.map_get

fn lookup(m: {str: i32}) -> Option<i32> {
    return m.get("x")
}
"#;
    let out = compile_and_emit(src);
    assert!(
        out.contains("astra_map_get"),
        "expected astra_map_get:\n{out}"
    );
    // The result should be wrapped in an Option typedef.
    assert!(
        out.contains("NS_Option_i32"),
        "expected NS_Option_i32:\n{out}"
    );
    assert_clang_ok(&out);
}

#[test]
fn test_map_insert_method() {
    let src = r#"
module test.map_insert

fn add_or_update() -> Option<i32> {
    let mut m: {str: i32} = { "initial": 1 }
    return m.insert("count", 99)
}
"#;
    let out = compile_and_emit(src);
    assert!(
        out.contains("astra_map_set"),
        "expected astra_map_set:\n{out}"
    );
    assert!(
        out.contains("astra_map_get"),
        "expected astra_map_get:\n{out}"
    );
    assert!(
        out.contains("NS_Option_i32"),
        "expected NS_Option_i32:\n{out}"
    );
    assert_clang_ok(&out);
}

#[test]
fn test_for_over_map() {
    let src = r#"
module test.for_map

fn iterate_map() {
    let m: {str: i32} = { "a": 1, "b": 2 }
    for k in m {
        let copy = k
    }
}
"#;
    let out = compile_and_emit(src);
    assert!(
        out.contains("astra_map_key_at"),
        "expected astra_map_key_at:\n{out}"
    );
    assert_clang_ok(&out);
}

#[test]
fn test_for_over_array() {
    let src = r#"
module test.for_array

fn iterate_array() {
    let arr = [10, 20, 30]
    for x in arr {
        let copy = x
    }
}
"#;
    let out = compile_and_emit(src);
    assert!(
        out.contains("astra_array_index"),
        "expected astra_array_index:\n{out}"
    );
    assert_clang_ok(&out);
}

// Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬ Byte literals Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬

#[test]
fn test_bytes_literal_emits_ns_bytes() {
    // NS byte literals don't support \x escapes; use plain ASCII bytes.
    let src = r#"
module test.bytes_lit

fn data() -> bytes {
    return b"abc"
}
"#;
    let out = compile_and_emit(src);
    assert!(out.contains("NS_Bytes"), "expected NS_Bytes:\n{out}");
    // The hex-encoded byte values must appear (a=0x61, b=0x62, c=0x63).
    assert!(
        out.contains("0x61"),
        "expected 0x61 in bytes literal:\n{out}"
    );
    assert!(
        out.contains("0x62"),
        "expected 0x62 in bytes literal:\n{out}"
    );
    assert!(
        out.contains("0x63"),
        "expected 0x63 in bytes literal:\n{out}"
    );
    assert_clang_ok(&out);
}

#[test]
fn test_bytes_empty_literal() {
    let src = r#"
module test.bytes_empty

fn empty() -> bytes {
    return b""
}
"#;
    let out = compile_and_emit(src);
    assert!(out.contains("NS_Bytes"), "expected NS_Bytes:\n{out}");
    // Empty bytes uses the zero-length sentinel.
    assert!(out.contains(".len = 0"), "expected .len = 0:\n{out}");
    assert_clang_ok(&out);
}

#[test]
fn test_bytes_indexing_and_methods() {
    let src = r#"
module test.bytes_ops

fn process(b: bytes) -> u8 {
    let l = b.len()
    let empty = b.is_empty()
    let sub = b.slice(1, 3)
    return b[0]
}

fn write() -> u8 {
    let mut buffer = bytes.new(4)
    buffer[0] = 255
    return buffer[0]
}
"#;
    let out = compile_and_emit(src);
    assert!(
        out.contains("astra_bytes_get"),
        "expected astra_bytes_get:\n{out}"
    );
    // `slice(start, end)` lowers to the end-offset runtime helper, not a
    // length: `1, 3` selects bytes [1, 3).
    assert!(
        out.contains("astra_bytes_slice(v_b, (size_t)(1), (size_t)(3))"),
        "expected end-offset astra_bytes_slice:\n{out}"
    );
    // Writes are bounds-checked through the runtime setter, and `bytes.new`
    // allocates a zero-filled buffer.
    assert!(
        out.contains("astra_bytes_set(&(v_buffer), 0, (uint8_t)(255))"),
        "expected a bounds-checked byte write:\n{out}"
    );
    assert!(
        out.contains("astra_bytes_new((size_t)(4))"),
        "expected the bytes allocation helper:\n{out}"
    );
    assert_clang_ok(&out);
}

#[test]
fn str_slice_lowers_to_result_with_bounds_check() {
    // `str.slice` is fallible (spec Ã‚Â§6.2): it lowers to the bounds-checking
    // runtime helper and a `Result<str, SliceError>` built at the call site Ã¢â‚¬â€
    // never a bare substring and never a rejected `SliceError` type.
    let src = r#"
fn take(s: str) -> bool {
    return match s.slice(1, 3) {
        Ok(piece) => piece == "ÃƒÂ©",
        Err(_) => false,
    }
}

fn failure(s: str) -> bool {
    return match s.slice(0, 99) {
        Ok(_) => false,
        Err(error) => true,
    }
}
"#;
    let out = compile_and_emit(src);
    assert!(
        out.contains("NS_Result_Str_SliceError"),
        "expected the shared Result typedef name:\n{out}"
    );
    assert!(
        out.contains("astra_str_slice_try(v_s, (size_t)(1), (size_t)(3)"),
        "expected the bounds-checking helper with end offsets:\n{out}"
    );
    assert!(
        out.contains(".ok = true, .value ="),
        "expected a constructed ok Result:\n{out}"
    );
    assert!(
        out.contains("(NS_SliceError)"),
        "expected the shared SliceError payload:\n{out}"
    );
    assert!(
        !out.contains("astra_str_slice("),
        "the old infallible helper must be gone:\n{out}"
    );
    // The canonical consumption is a Result match: the scrutinee is the
    // constructed Result and the arms dispatch on its `ok` tag.
    assert!(
        out.contains(".ok) {"),
        "expected a Result match over the slice result:\n{out}"
    );
    assert_clang_ok(&out);
}

#[test]
fn propagate_materializes_fallible_builtin_results() {
    // `expr!` on a fallible builtin call: the checker annotates the call with
    // its base type, so propagation must materialize `Result<base, E>` before
    // reading `.ok`/`.error` Ã¢â‚¬â€ including when the enclosing function's own
    // Result wraps a different base type.
    let src = r#"
fn count(s: str) -> i32 ! SliceError {
    let part = s.slice(0, 1)!
    return 1
}
"#;
    let out = compile_and_emit(src);
    assert!(
        out.contains("NS_Result_Str_SliceError"),
        "expected the inner Result materialized with the slice error:\n{out}"
    );
    assert!(
        out.contains("if (!"),
        "expected a propagation early return:\n{out}"
    );
    assert_clang_ok(&out);
}

#[test]
fn str_to_int_and_integer_checked_arithmetic_lower_to_results() {
    // Spec Ã‚Â§6.2 `to_int` and Ã‚Â§6.1 `checked_*`: fallible builtins lower to a
    // Result at the call site (strict decimal parse / overflow verdicts), and
    // wrapping arithmetic stays infallible.
    let src = r#"
fn parse(s: str) -> i32 {
    return match s.to_int() {
        Ok(value) => value,
        Err(_) => 0,
    }
}

fn add(a: i32, b: i32) -> i32 {
    return match a.checked_add(b) {
        Ok(value) => value,
        Err(_) => 0,
    }
}

fn divide(a: i32, b: i32) -> i32 {
    return match a.checked_div(b) {
        Ok(value) => value,
        Err(_) => 0,
    }
}

fn wrap(a: i8, b: i8) -> i8 {
    return a.wrapping_add(b)
}
"#;
    let out = compile_and_emit(src);
    assert!(
        out.contains("astra_str_to_int_try"),
        "expected the strict decimal parser:\n{out}"
    );
    assert!(
        out.contains("NS_Result_i32_ParseIntError"),
        "expected the ParseIntError Result:\n{out}"
    );
    assert!(
        out.contains("NS_Result_i32_OverflowError"),
        "expected the OverflowError Result:\n{out}"
    );
    assert!(
        out.contains("__builtin_add_overflow"),
        "expected the checked addition builtin:\n{out}"
    );
    assert!(
        out.contains("INT32_MIN") && out.contains("division by zero"),
        "expected the division guards:\n{out}"
    );
    assert!(
        out.contains("astra_add_i8"),
        "expected the signed wrap helper:\n{out}"
    );
    assert_clang_ok(&out);
}

#[test]
fn str_scalar_and_sequence_methods_lower_to_runtime_helpers() {
    // Spec Ã‚Â§6.2: byte/scalar indexing, scalar counting, and the byte/char
    // sequence views all lower to the UTF-8-aware runtime helpers.
    let src = r#"
fn inspect(text: str) -> bool {
    let first = match text.byte_at(1) {
        Some(byte) => byte == 195,
        None => false,
    }
    let second = match text.char_at(1) {
        Some(character) => character == "ÃƒÂ©",
        None => false,
    }
    let count = text.char_count()
    let raw = text.bytes()
    let parts = text.chars()
    return first && second && count == 5 && raw.len() == 6 && parts.len() == 5
}

fn missing(text: str) -> i32 {
    return match text.byte_at(9) {
        Some(_) => 1,
        None => 0,
    }
}

fn fresh(n: usize) -> bytes {
    return bytes.new(n)
}
"#;
    let out = compile_and_emit(src);
    assert!(
        out.contains("astra_str_char_at"),
        "expected the scalar indexing helper:\n{out}"
    );
    assert!(
        out.contains("astra_str_char_count"),
        "expected the scalar counting helper:\n{out}"
    );
    assert!(
        out.contains("astra_str_bytes"),
        "expected the byte-view helper:\n{out}"
    );
    assert!(
        out.contains("astra_str_chars"),
        "expected the char-view helper:\n{out}"
    );
    assert!(
        out.contains("NS_Option_u8"),
        "expected the byte Option type:\n{out}"
    );
    assert!(
        out.contains("NS_Option_Str"),
        "expected the scalar Option type:\n{out}"
    );
    assert!(
        out.contains("astra_bytes_new"),
        "expected the bytes allocation helper:\n{out}"
    );
    assert_clang_ok(&out);
}

#[test]
fn option_and_result_accessors_lower_to_checked_reads() {
    // `unwrap`/`unwrap_or`/`error` evaluate the payload once and panic on the
    // wrong shape; `unwrap_or` keeps its fallback in the branch so it is only
    // evaluated when needed.
    let src = r#"
fn unwrap_option(maybe: Option<i32>) -> i32 {
    return maybe.unwrap()
}

fn or_default(maybe: Option<i32>) -> i32 {
    return maybe.unwrap_or(7)
}

fn unwrap_result(r: Result<i32, i32>) -> i32 {
    return r.unwrap()
}

fn result_error(r: Result<i32, i32>) -> i32 {
    return r.error()
}

fn result_or(r: Result<i32, i32>) -> i32 {
    return r.unwrap_or(3)
}

fn flags(r: Result<i32, i32>) -> bool {
    return r.is_ok() && not r.is_err()
}
"#;
    let out = compile_and_emit(src);
    assert!(
        out.contains("called unwrap() on None"),
        "expected the Option unwrap guard:\n{out}"
    );
    assert!(
        out.contains("called unwrap() on Err"),
        "expected the Result unwrap guard:\n{out}"
    );
    assert!(
        out.contains("called error() on Ok"),
        "expected the Result error guard:\n{out}"
    );
    assert!(
        out.contains(".some ? ") && out.contains(".ok ? "),
        "expected the conditional fallbacks:\n{out}"
    );
    assert_clang_ok(&out);
}

#[test]
fn generic_functions_monomorphize_per_instantiation() {
    // One specialized copy per distinct type-argument set, with the mangled
    // symbol and substituted signature; call sites refer to the copy.
    let src = r#"
fn identity<T>(value: T) -> T {
    return value
}

fn forward<T>(value: T) -> T {
    return identity(value)
}

pub fn main() -> i32 {
    println(identity(7))
    println(identity("ok"))
    println(identity(true))
    println(forward(9))
    return 0
}
"#;
    let out = compile_and_emit(src);
    assert!(
        out.contains("ns_identity_i32"),
        "expected the i32 instantiation:\n{out}"
    );
    assert!(
        out.contains("ns_identity_Str"),
        "expected the str instantiation:\n{out}"
    );
    assert!(
        out.contains("ns_identity_bool"),
        "expected the bool instantiation:\n{out}"
    );
    // A generic-to-generic call instantiates the callee with the caller's
    // concrete substitution.
    assert!(
        out.contains("ns_forward_i32") && out.contains("ns_identity_i32(v_value)"),
        "expected the forwarded instantiation to call the i32 copy:\n{out}"
    );
    // Specialized bodies (not just prototypes) must be emitted.
    assert!(
        out.contains("ns_identity_i32(int32_t v_value) {"),
        "expected the i32 body:\n{out}"
    );
    assert_clang_ok(&out);
}

#[test]
fn test_bytes_and_str_comparison() {
    let src = r#"
module test.comparisons

fn cmp_bytes(a: bytes, b: bytes) -> bool {
    let eq = a == b
    let ne = a != b
    let lt = a < b
    return eq && not ne && lt
}

fn cmp_str(a: str, b: str) -> bool {
    let eq = a == b
    let gt = a > b
    return eq || gt
}
"#;
    let out = compile_and_emit(src);
    assert!(
        out.contains("astra_bytes_eq"),
        "expected astra_bytes_eq:\n{out}"
    );
    assert!(
        out.contains("astra_bytes_cmp"),
        "expected astra_bytes_cmp:\n{out}"
    );
    assert!(
        out.contains("astra_str_eq"),
        "expected astra_str_eq:\n{out}"
    );
    assert!(
        out.contains("astra_str_cmp"),
        "expected astra_str_cmp:\n{out}"
    );
    assert_clang_ok(&out);
}

#[test]
fn test_for_over_bytes() {
    let src = r#"
module test.for_bytes

fn count_bytes(b: bytes) {
    for byte in b {
        let copy = byte
    }
}
"#;
    let out = compile_and_emit(src);
    assert!(
        out.contains("astra_bytes_get"),
        "expected astra_bytes_get in loop:\n{out}"
    );
    assert_clang_ok(&out);
}

#[test]
fn test_match_on_str() {
    let src = r#"
module test.match_str

fn evaluate(s: str) -> i32 {
    return match s {
        "apple" => 1,
        "banana" => 2,
        other => 0,
    }
}
"#;
    let out = compile_and_emit(src);
    assert!(
        out.contains("astra_str_eq"),
        "expected astra_str_eq in match:\n{out}"
    );
    assert_clang_ok(&out);
}

#[test]
fn test_match_on_bytes() {
    let src = r#"
module test.match_bytes

fn evaluate_bytes(b: bytes) -> i32 {
    return match b {
        b"ok" => 200,
        b"err" => 500,
        _ => 0,
    }
}
"#;
    let out = compile_and_emit(src);
    assert!(
        out.contains("astra_bytes_eq"),
        "expected astra_bytes_eq in match:\n{out}"
    );
    assert_clang_ok(&out);
}

#[test]
fn test_script_c_emission() {
    let src = r#"
module test.script_c

{@script:c as math;
    @mode(system)
    @exports {
        fn mul(a: i32, b: i32) -> i32
    }

    @impl
    int32_t ns_test_script_c_script_math_mul(int32_t a, int32_t b) {
        return a * b;
    }
@end
}

fn calculate(x: i32, y: i32) -> i32 {
    return math.mul(x, y)
}
"#;
    let module = parse(src).expect("parse failed");
    let resolved = resolve_module(&module).expect("resolve failed");
    let checked = check_resolved(&module, &resolved, CheckOptions::new(Mode::System))
        .expect("type check failed");
    let c_module = CModule {
        name: checked.module.name.clone(),
        ast: module,
        hir: checked.module,
        annotations: checked.annotations,
        manual_memory_scopes: checked.manual_memory_scopes,
        integer_policy: IntegerPolicy::Wrapping,
    };
    let generated = generate(&c_module).expect("C generation failed");
    assert!(
        generated
            .source
            .contains("int32_t ns_test_script_c_script_math_mul(int32_t a, int32_t b);"),
        "missing qualified proto in:\n{}",
        generated.source
    );
    assert!(
        generated
            .source
            .contains("ns_test_script_c_script_math_mul(v_x, v_y)"),
        "missing qualified call in:\n{}",
        generated.source
    );
    assert!(
        !generated.source.contains("= astra_gc_scope_enter();"),
        "a scalar-argument script call must not open a root scope:\n{}",
        generated.source
    );
    assert_eq!(generated.script_sources.len(), 1);
    let (filename, content) = &generated.script_sources[0];
    assert_eq!(filename, "script_test_script_c_math.c");
    assert!(content.contains("int32_t ns_test_script_c_script_math_mul(int32_t a, int32_t b);"));
    assert!(content.contains("int32_t ns_test_script_c_script_math_mul(int32_t a, int32_t b) {"));
    assert_clang_ok(&generated.source);
}

#[test]
fn test_script_c_scope_registration_for_managed_arg() {
    let src = r#"
module test.script_c_scope

{@script:c as math;
    @mode(system)
    @exports {
        fn echo(s: str) -> str
    }

    @impl
    NS_Str ns_test_script_c_scope_script_math_echo(NS_Str s) {
        return s;
    }
@end
}

fn run(s: str) -> str {
    return math.echo(s)
}
"#;
    let module = parse(src).expect("parse failed");
    let resolved = resolve_module(&module).expect("resolve failed");
    let checked = check_resolved(&module, &resolved, CheckOptions::new(Mode::System))
        .expect("type check failed");
    let c_module = CModule {
        name: checked.module.name.clone(),
        ast: module,
        hir: checked.module,
        annotations: checked.annotations,
        manual_memory_scopes: checked.manual_memory_scopes,
        integer_policy: IntegerPolicy::Wrapping,
    };
    let generated = generate(&c_module).expect("C generation failed");
    assert!(
        generated.source.contains("astra_gc_scope_enter()"),
        "missing scope_enter in:\n{}",
        generated.source
    );
    assert!(
        generated.source.contains("astra_gc_root("),
        "missing gc_root in:\n{}",
        generated.source
    );
    let src_text = &generated.source;
    let i_enter = src_text.find("astra_gc_scope_enter()").expect("enter");
    let i_root = src_text[i_enter..].find("astra_gc_root(").expect("root") + i_enter;
    let i_call = src_text[i_enter..]
        .find("ns_test_script_c_scope_script_math_echo(")
        .expect("call")
        + i_enter;
    let i_exit = src_text[i_enter..]
        .find("astra_gc_scope_exit(")
        .expect("exit")
        + i_enter;
    assert!(i_enter < i_root && i_root < i_call && i_call < i_exit);
    assert_clang_ok(&generated.source);
}

#[test]
fn test_script_cpp_emission() {
    let src = r#"
module test.script_cpp

{@script:cpp as native_calc;
    @mode(system)
    @exports {
        fn add(a: i32, b: i32) -> i32
    }

    @impl
    int32_t ns_test_script_cpp_script_native_calc_add(int32_t a, int32_t b) {
        return a + b;
    }
@end
}

fn calculate(x: i32, y: i32) -> i32 {
    return native_calc.add(x, y)
}
"#;
    let module = parse(src).expect("parse failed");
    let resolved = resolve_module(&module).expect("resolve failed");
    let checked = check_resolved(&module, &resolved, CheckOptions::new(Mode::System))
        .expect("type check failed");
    let c_module = CModule {
        name: checked.module.name.clone(),
        ast: module,
        hir: checked.module,
        annotations: checked.annotations,
        manual_memory_scopes: checked.manual_memory_scopes,
        integer_policy: IntegerPolicy::Wrapping,
    };
    let generated = generate(&c_module).expect("C generation failed");
    assert!(
        generated
            .source
            .contains("int32_t ns_test_script_cpp_script_native_calc_add(int32_t a, int32_t b);"),
        "missing qualified proto in:\n{}",
        generated.source
    );
    assert!(
        generated
            .source
            .contains("ns_test_script_cpp_script_native_calc_add(v_x, v_y)"),
        "missing qualified call in:\n{}",
        generated.source
    );
    assert_eq!(generated.script_sources.len(), 1);
    let (filename, content) = &generated.script_sources[0];
    assert_eq!(filename, "script_test_script_cpp_native_calc.cpp");
    assert!(content.contains("extern \"C\""));
    assert!(
        content
            .contains("int32_t ns_test_script_cpp_script_native_calc_add(int32_t a, int32_t b);")
    );
    assert_clang_ok(&generated.source);
}

#[test]
fn test_script_js_rejected_on_c_backend() {
    let src = r#"
module test.script_js

{@script:js as math;
    @mode(core)
    @exports {
        fn add(a: i32, b: i32) -> i32
    }

    @impl
    export function add(a, b) { return a + b; }
@end
}
"#;
    let module = parse(src).expect("parse failed");
    let resolved = resolve_module(&module).expect("resolve failed");
    let checked = check_resolved(&module, &resolved, CheckOptions::new(Mode::Core))
        .expect("type check failed");
    let c_module = CModule {
        name: checked.module.name.clone(),
        ast: module,
        hir: checked.module,
        annotations: checked.annotations,
        manual_memory_scopes: checked.manual_memory_scopes,
        integer_policy: IntegerPolicy::Wrapping,
    };
    let err = generate(&c_module).expect_err("should reject js script on c target");
    assert_eq!(err.code, "NS7002");
}

// Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬ multi-module (linked) project emission Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬Ã¢â€â‚¬

#[test]
fn project_resolves_cross_module_call_to_dependency_symbol() {
    let emitted = compile_project_and_emit(&[
        (
            "lib",
            "pub fn add(a: i32, b: i32) -> i32 { return a + b }\n",
        ),
        (
            "app/main",
            "import { add } from \"lib\"\npub fn main() -> i32 { return add(1, 2) }\n",
        ),
    ]);
    let main = project_source(&emitted, "app/main");
    // The call must target the dependency's qualified symbol, not a local one.
    assert!(
        main.contains("ns_lib_add(v_1, v_2)") || main.contains("ns_lib_add("),
        "cross-module call not resolved in:\n{main}"
    );
    assert!(
        !main.contains("ns_app_main_add"),
        "call resolved to the wrong module symbol in:\n{main}"
    );
    // The dependency header must be included so the prototype is visible.
    assert!(
        main.contains("#include \"lib.h\""),
        "missing dep header:\n{main}"
    );
    assert_project_compiles(&emitted);
}

#[test]
fn project_module_qualifies_symbols_to_avoid_collision() {
    // Two modules each independently declare `helper`. Without module
    // qualification both would emit `ns_helper` with external linkage and
    // collide at link time. `app/main` imports a *different* function (`add`)
    // to establish the link dependency while defining its own `helper`.
    let emitted = compile_project_and_emit(&[
        (
            "lib",
            "pub fn helper() -> i32 { return 1 }\npub fn add(a: i32, b: i32) -> i32 { return a + b }\n",
        ),
        (
            "app/main",
            "import { add } from \"lib\"\nfn helper() -> i32 { return 2 }\npub fn main() -> i32 { return helper() + add(1, 2) }\n",
        ),
    ]);
    let lib = project_source(&emitted, "lib");
    let main = project_source(&emitted, "app/main");
    assert!(
        lib.contains("ns_lib_helper"),
        "lib symbol not qualified:\n{lib}"
    );
    // The local `helper` in main is qualified with main's stem, and the call
    // to the imported `add` targets lib's symbol.
    assert!(
        main.contains("ns_app_main_helper"),
        "main local symbol not qualified:\n{main}"
    );
    assert!(main.contains("ns_lib_add("), "call not qualified:\n{main}");
    // Neither module emits an unqualified `ns_helper`.
    assert!(
        !lib.contains("ns_helper("),
        "lib emitted bare symbol:\n{lib}"
    );
    assert!(
        !main.contains("ns_helper("),
        "main emitted bare symbol:\n{main}"
    );
}

#[test]
fn project_header_exports_qualified_prototypes() {
    let emitted = compile_project_and_emit(&[
        (
            "lib",
            "pub fn add(a: i32, b: i32) -> i32 { return a + b }\n",
        ),
        (
            "app/main",
            "import { add } from \"lib\"\npub fn main() -> i32 { return add(1, 2) }\n",
        ),
    ]);
    let lib_header = &emitted
        .iter()
        .find(|(k, _, _)| k == "lib")
        .expect("lib missing")
        .2
        .clone()
        .expect("lib header missing");
    assert!(
        lib_header.contains("ns_lib_add(int32_t v_a, int32_t v_b)"),
        "header prototype not qualified:\n{lib_header}"
    );
    assert!(
        lib_header.contains("#define NS_ASTRA_EXPORTED_PROTOTYPES 1"),
        "header is missing the export marker:\n{lib_header}"
    );
    assert!(
        !lib_header.contains("/*") && !lib_header.contains("//"),
        "header must not contain comments:\n{lib_header}"
    );
}

#[test]
fn project_emits_main_wrapper_only_for_entry_module() {
    let emitted = compile_project_and_emit(&[
        ("lib", "pub fn main() -> i32 { return 1 }\n"),
        (
            "app/main",
            "import { main as lib_main } from \"lib\"\npub fn main() -> i32 { return lib_main() }\n",
        ),
    ]);
    let lib = project_source(&emitted, "lib");
    let main = project_source(&emitted, "app/main");
    // Only the entry module gets the `int main(void)` wrapper.
    assert!(
        !lib.contains("int main(void)"),
        "lib should not emit main:\n{lib}"
    );
    assert!(
        main.contains("int main(void)"),
        "entry missing main:\n{main}"
    );
    assert!(
        main.contains("astra_exit_code = (int)ns_app_main_main();"),
        "main wrapper should call the qualified symbol:\n{main}"
    );
    // Managed-mode first step: the entry releases the run arena before exit.
    assert!(
        main.contains("astra_runtime_shutdown();"),
        "main wrapper should release the managed arena:\n{main}"
    );
}

#[test]
fn project_resolves_namespace_import_call() {
    let emitted = compile_project_and_emit(&[
        ("lib", "pub fn triple(n: i32) -> i32 { return n * 3 }\n"),
        (
            "app/main",
            "import * as lib from \"lib\"\npub fn main() -> i32 { return lib.triple(4) }\n",
        ),
    ]);
    let main = project_source(&emitted, "app/main");
    assert!(
        main.contains("ns_lib_triple("),
        "namespace call not resolved in:\n{main}"
    );
}

#[test]
fn project_rejects_cross_module_value_reference() {
    // A cross-module constant used as a bare value cannot link in this slice;
    // it must be rejected with a clear diagnostic, not mis-emitted.
    let err = try_compile_project(&[
        ("lib", "pub const MAX: i32 = 10\n"),
        (
            "app/main",
            "import { MAX } from \"lib\"\npub fn main() -> i32 { return MAX }\n",
        ),
    ])
    .expect_err("cross-module value reference should be rejected");
    assert_eq!(err.code, "NS8034");
    assert!(
        err.message.contains("MAX"),
        "diagnostic should name the symbol: {}",
        err.message
    );
}

#[test]
fn project_emits_cross_module_struct_types() {
    // A struct imported from a dependency lowers to the dependency's qualified
    // typedef (`NS_lib_Point`). The typedef stays in the dependency Ã¢â‚¬â€ its
    // translation unit and header Ã¢â‚¬â€ and this module includes that header.
    let emitted = compile_project_and_emit(&[
        ("lib", "pub struct Point { x: i32, y: i32 }\n"),
        (
            "app/main",
            "import { Point } from \"lib\"\npub fn take(p: Point) -> i32 { return p.x }\npub fn origin() -> Point { return Point { x: 0, y: 0 } }\n",
        ),
    ]);
    let main = project_source(&emitted, "app/main");
    let lib = project_source(&emitted, "lib");
    assert!(
        lib.contains("typedef struct { int32_t x; int32_t y; } NS_lib_Point;"),
        "dependency declares its own typedef:\n{lib}"
    );
    assert!(
        main.contains("#include \"lib.h\""),
        "missing dep header:\n{main}"
    );
    assert!(
        main.contains("NS_lib_Point v_p"),
        "signature not lowered to the dependency's typedef:\n{main}"
    );
    assert!(
        main.contains("(NS_lib_Point){ .x = 0, .y = 0"),
        "literal not constructed with the dependency's type:\n{main}"
    );
    assert!(
        !main.contains("typedef struct { int32_t x; int32_t y; } NS_lib_Point"),
        "the dependency's typedef must not be re-emitted:\n{main}"
    );
    let header = project_header(&emitted, "app/main");
    assert!(
        header.contains("#include \"lib.h\""),
        "header must include dependencies so its signatures resolve:\n{header}"
    );
}

#[test]
fn project_emits_cross_module_enum_construction_and_match() {
    // Constructing and matching an imported enum must use the dependency's tag
    // constants (`NS_lib_Status_TAG_*`) Ã¢â‚¬â€ the exact names its own translation
    // unit declares Ã¢â‚¬â€ and its qualified enum type.
    let emitted = compile_project_and_emit(&[
        ("lib", "pub enum Status { Active, Idle }\n"),
        (
            "app/main",
            "import { Status } from \"lib\"\npub fn main() -> i32 {\n    let s = Status.Active\n    return match s {\n        Status.Active => 1\n        _ => 2\n    }\n}\n",
        ),
    ]);
    let main = project_source(&emitted, "app/main");
    let lib = project_source(&emitted, "lib");
    assert!(
        lib.contains("NS_lib_Status_TAG_Active = 0"),
        "dependency declares tags with its own stem:\n{lib}"
    );
    assert!(
        main.contains("case NS_lib_Status_TAG_Active:"),
        "match case must use the dependency's tag:\n{main}"
    );
    assert!(
        main.contains("(NS_lib_Status){ .tag = NS_lib_Status_TAG_Active }"),
        "unit construction must use the dependency's type and tag:\n{main}"
    );
}

#[test]
fn project_emits_cross_module_tuple_struct_types() {
    let emitted = compile_project_and_emit(&[
        ("lib", "pub struct Pair(i32, i32)\n"),
        (
            "app/main",
            "import { Pair } from \"lib\"\npub fn make() -> Pair { return Pair(1, 2) }\n",
        ),
    ]);
    let main = project_source(&emitted, "app/main");
    assert!(
        main.contains("(NS_lib_Pair){ 1, 2 }"),
        "tuple construction not lowered to the dependency's type:\n{main}"
    );
    assert!(
        main.contains("NS_lib_Pair ns_app_main_make"),
        "signature not lowered to the dependency's typedef:\n{main}"
    );
}

#[test]
fn project_rejects_default_import_call() {
    let err = try_compile_project(&[
        (
            "lib",
            "export default fn add(a: i32, b: i32) -> i32 { return a + b }\n",
        ),
        (
            "app/main",
            "import add from \"lib\"\npub fn main() -> i32 { return add(1, 2) }\n",
        ),
    ])
    .expect_err("default import call should be rejected");
    assert_eq!(err.code, "NS8035");
    assert!(
        err.message.contains("add"),
        "diagnostic should name the symbol: {}",
        err.message
    );
}

#[test]
fn match_block_arm_managed_binding_stays_in_scope() {
    let src = r#"
fn describe(value: Option<str>) -> i32 {
    return match value {
        Some(message) => {
            println(message)
            1
        }
        None => 0,
    }
}
pub fn main() -> i32 { return describe(Some("hello")) }
"#;
    let out = compile_and_emit(src);
    assert_clang_ok(&out);
}

#[test]
fn channel_receive_block_arm_publishes_message_inside_the_arm() {
    let src = r#"
fn produce(channel: Channel<bytes>) -> () ! ChannelError {
    let mut buffer = bytes.new(3)
    buffer[0] = 65
    buffer[1] = 66
    buffer[2] = 67
    channel.send(buffer)!
}

fn show(message: bytes) -> () {
    println(message[0])
}

pub fn main() -> i32 {
    let channel = Channel.create<bytes>()
    let task = spawn || {
        match produce(channel) {
            Ok(value) => (),
            Err(error) => println("send failed"),
        }
    }
    task.join()
    match channel.receive() {
        Ok(message) => {
            show(message)
        }
        Err(error) => println("closed"),
    }
    return 0
}
"#;
    let out = compile_and_emit(src);
    assert_clang_ok(&out);
}

/// Map index syntax reads an existing value and inserts/updates on assignment,
/// matching the interpreter's semantics.
#[test]
fn map_index_reads_and_writes() {
    let src = r#"
pub fn main() -> i32 {
    let mut values = {"a": 1, "b": 2}
    println(values["a"])
    values["b"] = 3
    values["c"] = 4
    println(values["b"])
    println(values["c"])
    return 0
}
"#;
    let out = compile_and_emit(src);
    assert_clang_ok(&out);
    let Some((ok, stdout, stderr)) = hosted_build_and_run(&out) else {
        return;
    };
    assert!(ok, "execution failed:\nstderr:\n{stderr}");
    assert_eq!(stdout.lines().collect::<Vec<_>>(), vec!["1", "3", "4"]);
}

/// A missing map key is a runtime panic, not a zero value or a silent insert.
#[test]
fn map_index_missing_key_panics() {
    let src = r#"
pub fn main() -> i32 {
    let values = {"a": 1}
    println(values["missing"])
    return 0
}
"#;
    let out = compile_and_emit(src);
    assert_clang_ok(&out);
    let Some((ok, _stdout, stderr)) = hosted_build_and_run(&out) else {
        return;
    };
    assert!(!ok, "a missing map key must panic");
    assert!(
        stderr.contains("map key is not present"),
        "expected the map index panic, got:\n{stderr}"
    );
}

#[test]
fn numeric_suffixes_run() {
    let src = r#"
pub fn main() -> i32 {
    println(1i8)
    println(2i16)
    println(3i32)
    println(4i64)
    println(5isize)
    println(6u8)
    println(7u16)
    println(8u32)
    println(9u64)
    println(10usize)
    println(1.5f32)
    println(2.5f64)
    return 0
}
"#;
    let out = compile_and_emit_v02(src);
    assert!(!out.contains("10usize"), "{out}");
    assert_clang_ok(&out);
    let Some((ok, stdout, stderr)) = hosted_build_and_run(&out) else {
        return;
    };
    assert!(ok, "suffix run failed: {stderr}");
    assert_eq!(
        stdout.replace("\r\n", "\n"),
        "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n1.5\n2.5\n"
    );
}

#[test]
fn lambdas_lower_to_blocks() {
    let src = r#"
pub fn main() -> i32 {
    let offset = 10
    let mut total = 0
    println((fn(value) => value * 2)(21))
    println((fn(x: i32, y: i32) => x + y)(1, 2))
    println((fn(value) => value + offset)(5))
    println((fn(value) => { println(value); value + 1 })(8))
    println((fn(value) => { total = total + value; total })(3))
    return 0
}
"#;
    let out = compile_and_emit_v02(src);
    assert_clang_ok(&out);
    let Some((ok, stdout, stderr)) = hosted_build_and_run(&out) else {
        return;
    };
    assert!(ok, "lambda run failed: {stderr}");
    assert_eq!(stdout.replace("\r\n", "\n"), "42\n3\n15\n8\n9\n3\n");
}

#[test]
fn char_literals_print_utf8() {
    let src = r#"
pub fn main() -> i32 {
    println('a')
    println('\u{1F600}')
    let letter = 'a'
    println(match letter { 'a' => "first", _ => "other" })
    return 0
}
"#;
    let out = compile_and_emit_v02(src);
    assert!(out.contains("astra_println_char"), "{out}");
    assert_clang_ok(&out);
    let Some((ok, stdout, stderr)) = hosted_build_and_run(&out) else {
        return;
    };
    assert!(ok, "char run failed: {stderr}");
    assert_eq!(stdout.replace("\r\n", "\n"), "a\n😀\nfirst\n");
}

#[test]
fn bitwise_operators_run() {
    let src = r#"
pub fn main() -> i32 {
    println(0b1100 & 0b1010)
    println(0b1000 | 0b0010)
    println(0b1010 ^ 0b1111)
    println(1 << 4)
    println(256 >> 4)
    return 0
}
"#;
    let out = compile_and_emit_v02(src);
    assert!(out.contains(" << ") && out.contains(" >> "), "{out}");
    assert_clang_ok(&out);
    let Some((ok, stdout, stderr)) = hosted_build_and_run(&out) else {
        return;
    };
    assert!(ok, "bitwise run failed: {stderr}");
    assert_eq!(stdout.replace("\r\n", "\n"), "8\n10\n5\n16\n16\n");
}

#[test]
fn exclusive_range_for_lowers_to_c_loop() {
    let src = r#"
pub fn main() -> i32 {
    let mut total = 0
    for value in 0..3 {
        total = total + value
    }
    return total
}
"#;
    let out = compile_and_emit_v02(src);
    assert!(out.contains("for (int32_t"), "{out}");
    assert!(out.contains("<"), "{out}");
    assert_clang_ok(&out);
}

#[test]
fn array_range_slice_runs() {
    let src = r#"
pub fn main() -> i32 {
    let values = [10, 20, 30, 40]
    println(values[0..2].len())
    println(values[1..=2].len())
    return 0
}
"#;
    let out = compile_and_emit_v02(src);
    assert!(out.contains("astra_array_slice"), "{out}");
    assert_clang_ok(&out);
    let Some((ok, stdout, stderr)) = hosted_build_and_run(&out) else {
        return;
    };
    assert!(ok, "array slice failed: {stderr}");
    assert_eq!(stdout.replace("\r\n", "\n"), "2\n2\n");
}

#[test]
fn inclusive_range_for_lowers_to_less_equal_loop() {
    let src = r#"
pub fn main() -> i32 {
    let mut total = 0
    for value in 0..=3 {
        total = total + value
    }
    return total
}
"#;
    let out = compile_and_emit_v02(src);
    assert!(out.contains("<="), "{out}");
    assert_clang_ok(&out);
}

// ---------------------------------------------------------------------------
// ---------------------------------------------------------------------------
// Fixed-size arrays (`[T; N]`, Backlog-C.md I.1)
//
// `[T; N]` only becomes `Type::FixedArray` when a declared type is in play: the
// checker leaves an unannotated literal as a dynamic `[T]`. So every case below
// annotates, exactly as the language requires.
//
// A fixed-size array lowers to a one-field struct (`typedef struct { T _0[N]; }`)
// rather than a bare C array typedef: C arrays are not assignable and decay to
// pointers when passed by value, both of which would break value semantics.
// Struct assignment copies the array member, so `a = b`, argument passing, and
// returns behave the way the language contract requires. Element types that
// carry managed references have no GC shape and are rejected with NS8022, since
// an untraced inline pointer slot would be a use-after-free.
// ---------------------------------------------------------------------------

/// Emits an error code for one module (the single-module path).
fn compile_error_code(source: &str, mode: Mode) -> String {
    let module = parse(source).expect("parse failed");
    let resolved = resolve_module(&module).expect("resolve failed");
    let checked =
        check_resolved(&module, &resolved, CheckOptions::new(mode)).expect("type check failed");
    let c_module = CModule {
        name: checked.module.name.clone(),
        ast: module,
        hir: checked.module,
        annotations: checked.annotations,
        manual_memory_scopes: checked.manual_memory_scopes,
        integer_policy: IntegerPolicy::Wrapping,
    };
    generate(&c_module)
        .expect_err("generation should be rejected")
        .code
}

#[test]
fn fixed_array_literal_lowers_to_a_compound_literal() {
    let out = compile_and_emit(
        "module app.fixed\n\
         pub fn main() -> i32 {\n\
         \x20   let nums: [i32; 4] = [1, 2, 3, 4]\n\
         \x20   return nums[0]\n\
         }\n",
    );
    assert!(
        out.contains("typedef struct { int32_t _0[4]; } NS_FixedArray_i32_4;"),
        "missing fixed-array typedef:\n{out}"
    );
    assert!(
        out.contains("(NS_FixedArray_i32_4){ ._0 = { 1, 2, 3, 4 } }"),
        "missing compound literal:\n{out}"
    );
    assert_clang_ok(&out);
}

#[test]
fn fixed_array_index_and_len_lower_directly() {
    let out = compile_and_emit(
        "module app.fixed\n\
         pub fn main() -> i32 {\n\
         \x20   let nums: [i32; 4] = [1, 2, 3, 4]\n\
         \x20   let n: usize = nums.len()\n\
         \x20   return nums[2] + 1\n\
         }\n",
    );
    assert!(
        out.contains("(v_nums)._0[__fb"),
        "indexing should hit the inline member:\n{out}"
    );
    assert!(
        out.contains("astra_panic(\"fixed array index out of bounds\")"),
        "indexing should be bounds-checked like the dynamic-array path:\n{out}"
    );
    assert!(
        out.contains("(size_t)(4)"),
        "len should be the compile-time constant:\n{out}"
    );
    assert_clang_ok(&out);
}

#[test]
fn fixed_array_assignment_copies_the_value() {
    let out = compile_and_emit(
        "module app.fixed\n\
         pub fn main() -> i32 {\n\
         \x20   let mut a: [i32; 2] = [1, 2]\n\
         \x20   let b: [i32; 2] = [7, 8]\n\
         \x20   a = b\n\
         \x20   return a[1]\n\
         }\n",
    );
    assert!(
        out.contains("NS_FixedArray_i32_2"),
        "missing fixed-array type:\n{out}"
    );
    assert!(
        out.contains("v_a = v_b"),
        "assignment should be a plain struct assignment:\n{out}"
    );
    assert_clang_ok(&out);
}

#[test]
fn fixed_array_loop_uses_the_declared_length() {
    let out = compile_and_emit(
        "module app.fixed\n\
         pub fn main() -> i32 {\n\
         \x20   let nums: [i32; 3] = [1, 2, 3]\n\
         \x20   let mut total = 0\n\
         \x20   for value in nums {\n\
         \x20       total = total + value\n\
         \x20   }\n\
         \x20   return total\n\
         }\n",
    );
    assert!(
        out.contains("for (size_t __i"),
        "loop should use a fresh index:\n{out}"
    );
    assert!(
        out.contains("< (size_t)(3);"),
        "loop bound should be the declared length:\n{out}"
    );
    assert!(
        out.contains("(__it"),
        "element access should be a direct index on the inline member:\n{out}"
    );
    assert_clang_ok(&out);
}

#[test]
fn fixed_array_works_as_a_struct_field_and_a_parameter() {
    let out = compile_and_emit(
        "module app.fixed\n\
         struct Grid {\n\
         \x20   cells: [i32; 4]\n\
         }\n\
         fn row_sum(cells: [i32; 4]) -> i32 {\n\
         \x20   let mut total = 0\n\
         \x20   for value in cells {\n\
         \x20       total = total + value\n\
         \x20   }\n\
         \x20   return total\n\
         }\n\
         pub fn main() -> i32 {\n\
         \x20   let grid = Grid { cells: [1, 2, 3, 4] }\n\
         \x20   return row_sum(grid.cells)\n\
         }\n",
    );
    assert!(
        out.contains("NS_FixedArray_i32_4 cells;"),
        "the struct field should use the fixed-array type:\n{out}"
    );
    assert!(
        out.contains("static int32_t ns_row_sum(NS_FixedArray_i32_4 v_cells)"),
        "a fixed array should pass by value:\n{out}"
    );
    assert_clang_ok(&out);
}

#[test]
fn fixed_array_of_a_managed_element_type_is_rejected() {
    // No GC shape traces the inline members, so a `str` element would be an
    // untraced pointer slot: reject rather than emit a use-after-free.
    let code = compile_error_code(
        "module app.fixed\n\
         pub fn main() -> i32 {\n\
         \x20   let names: [str; 2] = [\"a\", \"b\"]\n\
         \x20   return 0\n\
         }\n",
        Mode::Core,
    );
    assert_eq!(code, "NS8022", "expected NS8022, got {code}");
}

#[test]
fn fixed_array_of_length_zero_is_rejected() {
    let code = compile_error_code(
        "module app.fixed\n\
         pub fn main() -> i32 {\n\
         \x20   let empty: [i32; 0] = []\n\
         \x20   return 0\n\
         }\n",
        Mode::Core,
    );
    assert_eq!(code, "NS8051", "expected NS8051, got {code}");
}

#[test]
fn fixed_array_hello_world_runs() {
    // The full round trip: emit, compile with the host C compiler, run, compare.
    let src = "module app.fixed\n\
         pub fn main() -> i32 {\n\
         \x20   let mut nums: [i32; 4] = [1, 2, 3, 4]\n\
         \x20   nums[1] = 20\n\
         \x20   let mut total = 0\n\
         \x20   for value in nums {\n\
         \x20       total = total + value\n\
         \x20   }\n\
         \x20   let n: usize = nums.len()\n\
         \x20   println(nums[0])\n\
         \x20   println(n)\n\
         \x20   println(total)\n\
         \x20   return 0\n\
         }\n";
    let c_source = compile_and_emit(src);
    let Some((ok, stdout, stderr)) = hosted_build_and_run(&c_source) else {
        return;
    };
    assert!(
        ok,
        "execution failed:\nstderr:\n{stderr}\nsource:\n{c_source}"
    );
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec!["1", "4", "28"],
        "unexpected output:\n{stdout}"
    );
}

#[test]
fn fixed_array_nests_and_returns_by_value() {
    // Nested fixed arrays and a fixed-array return value. Both rely on the
    // one-field struct representation: the inner array is a member of the outer
    // struct, and returning by value is a plain struct return.
    let src = "module app.fixed\n\
         struct Matrix {\n\
         \x20   rows: [[i32; 2]; 3]\n\
         }\n\
         fn make() -> [i32; 2] {\n\
         \x20   return [7, 8]\n\
         }\n\
         pub fn main() -> i32 {\n\
         \x20   let grid: [[i32; 2]; 3] = [[1, 2], [3, 4], [5, 6]]\n\
         \x20   let pair = make()\n\
         \x20   let m = Matrix { rows: grid }\n\
         \x20   let total = grid[2][1] + pair[0] + m.rows[1][0]\n\
         \x20   println(total)\n\
         \x20   return 0\n\
         }\n";
    let c_source = compile_and_emit(src);
    assert!(
        c_source.contains(
            "typedef struct { NS_FixedArray_i32_2 _0[3]; } NS_FixedArray_FixedArray_i32_2_3;"
        ),
        "nested typedef missing:\n{c_source}"
    );
    assert!(
        c_source.contains("(NS_FixedArray_i32_2){ ._0 = { 7, 8 } };"),
        "fixed-array return missing:\n{c_source}"
    );
    assert_clang_ok(&c_source);
    let Some((ok, stdout, stderr)) = hosted_build_and_run(&c_source) else {
        return;
    };
    assert!(ok, "execution failed:\nstderr:\n{stderr}");
    assert_eq!(stdout.trim(), "16", "unexpected result:\n{stdout}");
}

#[test]
fn fixed_array_index_out_of_bounds_panics_like_a_dynamic_array() {
    // Review finding 1 of I.1: the dynamic-array path panics through
    // `astra_array_index`, so the fixed path must panic too rather than leaving
    // out-of-range access as undefined behaviour in the emitted C.
    let src = "module app.fixed\n\
         pub fn main() -> i32 {\n\
         \x20   let nums: [i32; 2] = [1, 2]\n\
         \x20   println(nums[5])\n\
         \x20   return 0\n\
         }\n";
    let c_source = compile_and_emit(src);
    assert!(
        c_source.contains("astra_panic(\"fixed array index out of bounds\")"),
        "missing bounds check:\n{c_source}"
    );
    assert_clang_ok(&c_source);
    let Some((ok, _stdout, stderr)) = hosted_build_and_run(&c_source) else {
        return;
    };
    assert!(!ok, "an out-of-range read must fail, not return silently");
    assert!(
        stderr.contains("fixed array index out of bounds"),
        "the panic should name the reason: {stderr}"
    );
}

#[test]
fn print_renders_aggregates_like_the_javascript_backend() {
    // I.2: structs, enums, options, results, maps, tuples, arrays, and fixed
    // arrays all render. The format matches `$render` in the JS backend, which
    // is the shared observable contract: values must print identically on every
    // target or the conformance corpus could not be shared.
    let src = "module app.show\n\
         struct Point { x: i32, y: i32 }\n\
         struct Wrapper(i32, i32)\n\
         enum Status { Pending, Active(reason: str) }\n\
         fn make_result() -> Result<i32, str> { return Ok(9) }\n\
         pub fn main() -> i32 {\n\
         \x20   let p = Point { x: 1, y: 2 }\n\
         \x20   println(p)\n\
         \x20   let w = Wrapper(7, 8)\n\
         \x20   println(w)\n\
         \x20   let s = Status.Active(\"live\")\n\
         \x20   println(s)\n\
         \x20   let s2 = Status.Pending\n\
         \x20   println(s2)\n\
         \x20   let nums = [1, 2, 3]\n\
         \x20   println(nums)\n\
         \x20   let fixed: [i32; 2] = [4, 5]\n\
         \x20   println(fixed)\n\
         \x20   let scores = {\"a\": 1}\n\
         \x20   println(scores)\n\
         \x20   let some = Some(3)\n\
         \x20   println(some)\n\
         \x20   let none: Option<i32> = None\n\
         \x20   println(none)\n\
         \x20   let ok = make_result()\n\
         \x20   println(ok)\n\
         \x20   return 0\n\
         }\n";
    let c_source = compile_and_emit(src);
    assert!(
        c_source.contains("static void astra_show_Point(NS_Point value)"),
        "struct renderer missing:\n{c_source}"
    );
    assert_clang_ok(&c_source);
    let Some((ok, stdout, stderr)) = hosted_build_and_run(&c_source) else {
        return;
    };
    assert!(ok, "execution failed:\nstderr:\n{stderr}");
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec![
            "Point { x: 1, y: 2 }",
            "Wrapper(7, 8)",
            "Status.Active(live)",
            "Status.Pending",
            "[1, 2, 3]",
            "[4, 5]",
            "{a: 1}",
            "Some(3)",
            "None",
            "Ok(9)",
        ],
        "rendered output does not match the JS $render contract:\n{stdout}"
    );
}

// ---------------------------------------------------------------------------
// Tuples (Backlog-C.md I.3)
//
// `NS8025` ("tuple type is not available for this tuple expression") was not a
// tuple limitation at all: `tuple_c` rebuilt the expression with a default span
// to look its own type up, and annotations are keyed by exact span, so the lookup
// could never match. Passing the real expression fixes construction, printing,
// field access, and matching in one line. The cases below pin all of them.
// ---------------------------------------------------------------------------

#[test]
fn tuple_construction_field_access_and_printing() {
    let out = compile_and_emit(
        "module app.tup\n\
         pub fn main() -> i32 {\n\
         \x20   let pair = (1, 2)\n\
         \x20   println(pair)\n\
         \x20   println(pair.0 + pair.1)\n\
         \x20   return 0\n\
         }\n",
    );
    assert!(
        out.contains("typedef struct { int32_t _0; int32_t _1; } NS_Tuple2_i32_i32;"),
        "missing tuple typedef:\n{out}"
    );
    assert!(
        out.contains("(NS_Tuple2_i32_i32){ 1, 2 }"),
        "missing tuple construction:\n{out}"
    );
    assert_clang_ok(&out);
    let Some((ok, stdout, stderr)) = hosted_build_and_run(&out) else {
        return;
    };
    assert!(ok, "stderr:\n{stderr}");
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec!["(1, 2)", "3"],
        "unexpected output:\n{stdout}"
    );
}

#[test]
fn tuple_field_assignment_and_nested_tuples() {
    let out = compile_and_emit(
        "module app.tup\n\
         pub fn main() -> i32 {\n\
         \x20   let mut pair = (1, 2)\n\
         \x20   pair.0 = 10\n\
         \x20   let nested = (1, (2, 3))\n\
         \x20   let inner = nested.1\n\
         \x20   println(pair)\n\
         \x20   println(nested)\n\
         \x20   println(inner.1)\n\
         \x20   return 0\n\
         }\n",
    );
    assert!(
        out.contains("NS_Tuple2_i32_Tuple2_i32_i32"),
        "nested tuple typedef missing:\n{out}"
    );
    assert_clang_ok(&out);
    let Some((ok, stdout, stderr)) = hosted_build_and_run(&out) else {
        return;
    };
    assert!(ok, "stderr:\n{stderr}");
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec!["(10, 2)", "(1, (2, 3))", "3"],
        "unexpected output:\n{stdout}"
    );
}

#[test]
fn tuple_as_a_parameter_and_a_return_value() {
    let out = compile_and_emit(
        "module app.tup\n\
         fn swap(pair: (i32, str)) -> (str, i32) {\n\
         \x20   return (pair.1, pair.0)\n\
         }\n\
         pub fn main() -> i32 {\n\
         \x20   let swapped = swap((7, \"eight\"))\n\
         \x20   println(swapped)\n\
         \x20   return 0\n\
         }\n",
    );
    assert!(
        out.contains("static NS_Tuple2_Str_i32 ns_swap(NS_Tuple2_i32_Str v_pair)"),
        "tuple parameter or return type missing:\n{out}"
    );
    assert_clang_ok(&out);
    let Some((ok, stdout, stderr)) = hosted_build_and_run(&out) else {
        return;
    };
    assert!(ok, "stderr:\n{stderr}");
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec!["(eight, 7)"],
        "unexpected output:\n{stdout}"
    );
}

#[test]
fn tuple_match_destructures() {
    let out = compile_and_emit(
        "module app.tup\n\
         fn describe(pair: (i32, str)) -> str {\n\
         \x20   return match pair {\n\
         \x20       (_, label) => label\n\
         \x20   }\n\
         }\n\
         pub fn main() -> i32 {\n\
         \x20   println(describe((0, \"zero\")))\n\
         \x20   println(describe((5, \"five\")))\n\
         \x20   return 0\n\
         }\n",
    );
    assert_clang_ok(&out);
    let Some((ok, stdout, stderr)) = hosted_build_and_run(&out) else {
        return;
    };
    assert!(ok, "stderr:\n{stderr}");
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec!["zero", "five"],
        "tuple matching should destructure:\n{stdout}"
    );
}

#[test]
fn tuple_pattern_literal_sub_pattern_is_rejected() {
    // A *literal* inside a tuple pattern is a pre-existing backend gap that this
    // workstream did not close: the tuple structure matches, the literal test
    // inside it does not (`NS8042`). Pinned so the gap cannot be mistaken for a
    // tuple regression.
    let outcome = std::panic::catch_unwind(|| {
        compile_and_emit(
            "module app.tup\n\
             fn describe(pair: (i32, str)) -> str {\n\
             \x20   return match pair {\n\
             \x20       (0, label) => label\n\
             \x20       (_, label) => label\n\
             \x20   }\n\
             }\n\
             pub fn main() -> i32 { return 0 }\n",
        )
    });
    assert!(
        outcome.is_err(),
        "a literal tuple sub-pattern should be rejected"
    );
}

// ---------------------------------------------------------------------------
// Unconstrained payloads (Backlog-C.md I.4)
//
// A bare `None` types as `Option<Unknown>` and an empty `[]` as `[Unknown]`.
// Lowering `Unknown` to `NS_Unit` was considered and rejected: a later
// `Some(3)` would then store an `i32` in a unit payload, silently. So the
// payload stays unrepresentable and the user is told what to annotate, with a
// code of its own (`NS8052`) rather than sharing `Never`'s `NS8099`.
// ---------------------------------------------------------------------------

#[test]
fn a_bare_none_needs_a_type_and_says_so() {
    // An unconstrained literal payload: the message must name the fix, and the
    // annotated form must keep working (guards against fixing it by breaking the
    // working path).
    let code = compile_error_code(
        "module app.never\n\
         pub fn main() -> i32 {\n\
         \x20   let nothing = None\n\
         \x20   return 0\n\
         }\n",
        Mode::Core,
    );
    assert_eq!(code, "NS8052", "expected NS8052, got {code}");

    // A `None` nested in other literals takes the same path.
    for source in [
        "module app.never\n\
         pub fn main() -> i32 {\n\
         \x20   let xs = [None]\n\
         \x20   return 0\n\
         }\n",
        "module app.never\n\
         pub fn main() -> i32 {\n\
         \x20   let m = {\"a\": None}\n\
         \x20   return 0\n\
         }\n",
    ] {
        assert_eq!(
            compile_error_code(source, Mode::Core),
            "NS8052",
            "a nested None should also be unconstrained: {source}"
        );
    }
}

#[test]
fn an_annotated_none_still_emits() {
    // Regression guard: an annotation supplies the payload, so codegen must keep
    // working. Structural, so it cannot vacuously pass on a machine with no
    // hosted compiler.
    let out = compile_and_emit(
        "module app.never\n\
         pub fn main() -> i32 {\n\
         \x20   let nothing: Option<i32> = None\n\
         \x20   println(nothing)\n\
         \x20   return 0\n\
         }\n",
    );
    assert!(
        out.contains("typedef struct { bool some; int32_t value; } NS_Option_i32;"),
        "annotated None should lower to a concrete option:\n{out}"
    );
}

#[test]
fn a_stored_never_is_rejected_as_ns8099() {
    // `NS8099` kept its meaning when the codes were split, and it is reachable:
    // an un-annotated `Ok`/`Err` leaves `Never` in the counterpart slot. Pinned
    // so the split cannot silently rename or drop this arm.
    let code = compile_error_code(
        "module app.never\n\
         pub fn main() -> i32 {\n\
         \x20   let value = Ok(3)\n\
         \x20   return 0\n\
         }\n",
        Mode::Core,
    );
    assert_eq!(code, "NS8099", "expected NS8099, got {code}");

    // The same construct with a declared `Result` type must generate.
    let out = compile_and_emit(
        "module app.never\n\
         pub fn main() -> i32 {\n\
         \x20   let value: Result<i32, str> = Ok(3)\n\
         \x20   println(value)\n\
         \x20   return 0\n\
         }\n",
    );
    assert!(
        out.contains("(NS_Result_i32_Str){ .ok = true, .value = 3 }"),
        "an annotated Ok should construct the declared result:\n{out}"
    );
}
