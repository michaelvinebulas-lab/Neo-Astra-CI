//! 1.4 hardening regressions for the C/native backend.
//!
//! Each test closes one of the documented C/native gaps: import sanitization,
//! header guards, cross-module generics, script TU typedefs/symbols, global
//! `@export_as` uniqueness, and signed division overflow.

use std::path::PathBuf;

use astra_capabilities::Mode;
use astra_codegen_c::{
    BackendError, CModule, EmitKind, GeneratedC, IntegerPolicy, ProjectEntry,
    generate_project_with_kind,
};
use astra_core::checker::{CheckOptions, check_resolved};
use astra_core::parser::parse;
use astra_core::resolver::resolve_module;
use astra_core::type_surface::{ProjectModule, check_module_graph};

fn checked_module(source: &str, mode: Mode) -> CModule {
    let module = parse(source).expect("parse failed");
    let resolved = resolve_module(&module).expect("resolve failed");
    let checked = check_resolved(&module, &resolved, CheckOptions::new(mode))
        .expect("type check failed");
    CModule {
        name: checked.module.name.clone(),
        ast: module,
        hir: checked.module,
        annotations: checked.annotations,
        manual_memory_scopes: checked.manual_memory_scopes,
        integer_policy: IntegerPolicy::Wrapping,
    }
}

/// Emits a project through the shared graph frontend (needed for imports).
fn project_modules(modules: &[(&str, &str)]) -> Result<Vec<GeneratedC>, BackendError> {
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
        "project check failed: {:?}",
        graph.all_diagnostics()
    );
    let entries: Vec<ProjectEntry> = project
        .iter()
        .map(|pm| {
            let checked = graph.get(&pm.key).expect("module missing");
            let dep_keys = checked
                .module
                .imports
                .iter()
                .map(|import| import.module.clone())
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
    generate_project_with_kind(&entries, EmitKind::Library)
}

/// Emits project entries assembled directly (no graph), for cases where the
/// module graph would reject intentionally duplicated declarations.
fn emit_entries(entries: Vec<ProjectEntry>) -> Result<Vec<GeneratedC>, BackendError> {
    generate_project_with_kind(&entries, EmitKind::Library)
}

fn entry(key: &str, source: &str) -> ProjectEntry {
    ProjectEntry {
        module: checked_module(source, Mode::Core),
        key: key.to_string(),
        dep_keys: Vec::new(),
    }
}

fn tool_path(candidate: &str) -> Option<PathBuf> {
    let path = PathBuf::from(candidate);
    if path.exists() {
        return Some(path);
    }
    std::process::Command::new(candidate)
        .arg("--version")
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|_| path)
}

/// gcc is the release toolchain on this host; clang may be absent.
fn gcc() -> Option<PathBuf> {
    tool_path("gcc").or_else(|| tool_path("cc"))
}

fn gcc_compiles(source: &str, extra: &[&str]) -> Option<Result<(), String>> {
    let compiler = gcc()?;
    let dir = tempfile::tempdir().expect("tempdir");
    let src = dir.path().join("unit.c");
    std::fs::write(&src, source).expect("write unit");
    let output = std::process::Command::new(compiler)
        .args(["-std=c17", "-Wall", "-Wno-unused-variable"])
        .args(extra)
        .arg("-c")
        .arg(&src)
        .arg("-o")
        .arg(dir.path().join("unit.o"))
        .output()
        .expect("gcc failed to start");
    Some(if output.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).into_owned())
    })
}

fn gcc_run(source: &str) -> Option<Result<(String, i32), String>> {
    let compiler = gcc()?;
    let dir = tempfile::tempdir().expect("tempdir");
    let src = dir.path().join("module.c");
    let host = dir.path().join("astra_host.c");
    let exe = dir.path().join("prog.exe");
    std::fs::write(&src, source).expect("write module");
    std::fs::write(&host, astra_codegen_c::runtime::host_shim()).expect("write host");
    let build = std::process::Command::new(compiler)
        .args(["-std=c17", "-O2", "-Wall", "-Wno-unused-variable", "-o"])
        .arg(&exe)
        .arg(&src)
        .arg(&host)
        .output()
        .expect("gcc failed to start");
    if !build.status.success() {
        return Some(Err(String::from_utf8_lossy(&build.stderr).into_owned()));
    }
    let run = std::process::Command::new(&exe)
        .output()
        .expect("failed to run executable");
    Some(Ok((
        String::from_utf8_lossy(&run.stdout).into_owned(),
        run.status.code().unwrap_or(-1),
    )))
}

#[test]
fn module_key_with_spaces_is_sanitized_in_symbols_and_headers() {
    let generated = project_modules(&[(
        "my module.ns",
        "pub fn ping() -> i32 { return 7 }\n",
    )])
    .expect("project emission");
    let source = &generated[0].source;
    let header = generated[0].header.as_deref().expect("header");
    assert!(
        !source.contains("ns_my module_ping"),
        "a space leaked into a C symbol:\n{source}"
    );
    assert!(
        source.contains("ns_my_module_ping"),
        "symbol not derived from the sanitized stem:\n{source}"
    );
    assert!(
        header.contains("NS_MOD_my_module_H"),
        "header guard not derived from the sanitized key:\n{header}"
    );
}

#[test]
fn header_guards_derive_from_module_key_not_declared_name() {
    // Two different files declare the same `module.name`; their guards must
    // still differ so including both headers does not drop the second one.
    let entries = vec![
        entry(
            "first/util.ns",
            "module demo.shared\npub fn one() -> i32 { return 1 }\n",
        ),
        entry(
            "second/util.ns",
            "module demo.shared\npub fn two() -> i32 { return 2 }\n",
        ),
    ];
    let generated = emit_entries(entries).expect("project emission");
    let first = generated[0].header.as_deref().expect("header");
    let second = generated[1].header.as_deref().expect("header");
    assert!(first.contains("NS_MOD_first_util_H"), "guard 1: {first}");
    assert!(second.contains("NS_MOD_second_util_H"), "guard 2: {second}");
    assert!(!first.contains("NS_MOD_demo_shared_H"));
    assert!(!second.contains("NS_MOD_demo_shared_H"));
    assert_ne!(first.lines().next(), second.lines().next());
}

#[test]
fn cross_module_generic_call_is_rejected_with_ns8026() {
    let modules = &[
        (
            "lib",
            "pub fn identity<T>(value: T) -> T { return value }\n",
        ),
        (
            "app/main",
            "import { identity } from \"lib\"\npub fn main() -> i32 { return identity(3) }\n",
        ),
    ];
    let error = project_modules(modules).expect_err("calling an imported generic must be rejected");
    assert_eq!(error.code, "NS8026", "unexpected diagnostic: {error:?}");
}

#[test]
fn cross_module_generic_namespace_call_is_rejected_with_ns8026() {
    let modules = &[
        (
            "lib",
            "pub fn identity<T>(value: T) -> T { return value }\n",
        ),
        (
            "app/main",
            "import * as lib from \"lib\"\npub fn main() -> i32 { return lib.identity(3) }\n",
        ),
    ];
    let error = project_modules(modules).expect_err("calling an imported generic must be rejected");
    assert_eq!(error.code, "NS8026", "unexpected diagnostic: {error:?}");
}

#[test]
fn cross_module_ordinary_call_still_emits_dependency_symbol() {
    let modules = &[
        ("lib", "pub fn add(a: i32, b: i32) -> i32 { return a + b }\n"),
        (
            "app/main",
            "import { add } from \"lib\"\npub fn main() -> i32 { return add(1, 2) }\n",
        ),
    ];
    let generated = project_modules(modules).expect("ordinary cross-module call");
    assert!(generated[1].source.contains("ns_lib_add("));
}

#[test]
fn export_as_uniqueness_is_validated_across_the_artifact() {
    let entries = vec![
        entry(
            "lib/a.ns",
            "@export_as(\"ns_shared_id\", T = i32)\npub fn identity<T>(value: T) -> T { return value }\n",
        ),
        entry(
            "lib/b.ns",
            "@export_as(\"ns_shared_id\", T = i32)\npub fn identity<T>(value: T) -> T { return value }\n",
        ),
    ];
    let error = emit_entries(entries).expect_err("duplicate export symbols must be rejected");
    assert_eq!(error.code, "NS8027", "unexpected diagnostic: {error:?}");
}

#[test]
fn script_exports_are_qualified_and_script_tus_see_generated_typedefs() {
    let source = r#"
module test.script_typedefs

struct Point { x: i32, y: i32 }

{@script:c as math;
    @mode(system)
    @exports {
        fn origin() -> Point
    }

    @impl
    NS_Point ns_test_script_typedefs_script_math_origin(void) {
        NS_Point p = { 7, 8 };
        return p;
    }
@end
}
"#;
    let module = checked_module(source, Mode::System);
    let generated = astra_codegen_c::generate(&module).expect("generation");
    let main = &generated.source;
    assert!(
        main.contains("NS_Point ns_test_script_typedefs_script_math_origin(void);"),
        "main TU prototype not qualified:\n{main}"
    );
    assert_eq!(generated.script_sources.len(), 1);
    let (filename, script) = &generated.script_sources[0];
    assert_eq!(filename, "script_test_script_typedefs_math.c");
    assert!(
        script.contains("typedef struct { int32_t x; int32_t y; } NS_Point;"),
        "script TU is missing the generated typedef:\n{script}"
    );
    assert!(
        script.contains("NS_Point ns_test_script_typedefs_script_math_origin(void);"),
        "script TU prototype not qualified:\n{script}"
    );
    if let Some(result) = gcc_compiles(script, &[]) {
        assert!(result.is_ok(), "gcc rejected the script TU:\n{:?}", result);
    }
}

#[test]
fn script_artifacts_do_not_collide_across_modules() {
    let script = r#"
{@script:c as math;
    @mode(system)
    @exports {
        fn mul(a: i32, b: i32) -> i32
    }

    @impl
    int32_t SHIM_mul(int32_t a, int32_t b) { return a * b; }
@end
}
"#;
    let entries = vec![
        (
            "one.ns",
            script.replace("SHIM", "ns_one_script_math_mul"),
        ),
        (
            "two.ns",
            script.replace("SHIM", "ns_two_script_math_mul"),
        ),
    ]
    .into_iter()
    .map(|(key, source)| ProjectEntry {
        module: checked_module(&source, Mode::System),
        key: key.to_string(),
        dep_keys: Vec::new(),
    })
    .collect();
    let generated = emit_entries(entries).expect("project emission");
    let mut filenames = Vec::new();
    for out in &generated {
        assert_eq!(out.script_sources.len(), 1);
        let (filename, script) = &out.script_sources[0];
        filenames.push(filename.clone());
        assert!(
            script.contains(&format!("ns_{}_script_math_mul", filename.split('_').nth(1).unwrap())),
            "script symbol not qualified in {filename}:\n{script}"
        );
    }
    assert_eq!(filenames[0], "script_one_math.c");
    assert_eq!(filenames[1], "script_two_math.c");
    assert_ne!(filenames[0], filenames[1]);
}

#[test]
fn duplicate_script_exports_are_diagnosed() {
    let source = r#"
module test.script_dup

{@script:c as math;
    @mode(system)
    @exports {
        fn add(a: i32, b: i32) -> i32
    }

    @impl
    int32_t add(int32_t a, int32_t b) { return a + b; }
@end
}
"#;
    // The parser rejects duplicate source-level export names (NS7003).
    let duplicated_source = source.replace(
        "fn add(a: i32, b: i32) -> i32\n",
        "fn add(a: i32, b: i32) -> i32\n        fn add(a: i32, b: i32) -> i32\n",
    );
    let parse_error = parse(&duplicated_source).expect_err("parser must reject duplicates");
    assert!(
        parse_error.iter().any(|error| error.code == "NS7003"),
        "unexpected parse diagnostics: {parse_error:?}"
    );

    // The backend also rejects a hand-built AST carrying the duplicate, so a
    // caller that bypasses the parser cannot emit colliding symbols.
    let mut module = checked_module(source, Mode::System);
    let script_item = module
        .ast
        .items
        .iter_mut()
        .find(|item| matches!(item.kind, astra_core::ast::ItemKind::ScriptBlock(_)))
        .expect("script block");
    match &mut script_item.kind {
        astra_core::ast::ItemKind::ScriptBlock(script) => {
            let duplicate = script.exports[0].clone();
            script.exports.push(duplicate);
        }
        _ => unreachable!(),
    }
    let error = astra_codegen_c::generate(&module).expect_err("duplicate exports must be rejected");
    assert_eq!(error.code, "NS8027", "unexpected diagnostic: {error:?}");
}

#[test]
fn signed_division_and_remainder_handle_min_over_minus_one() {
    let source = r#"
module test.div_overflow

pub fn quot(a: i32, b: i32) -> i32 { return a / b }
pub fn rem(a: i32, b: i32) -> i32 { return a % b }

pub fn main() -> i32 {
    let min = -2147483647 - 1
    let d = quot(min, -1)
    let r = rem(min, -1)
    if d == min && r == 0 { return 0 } else { return 1 }
}
"#;
    let module = checked_module(source, Mode::Core);
    let generated = astra_codegen_c::generate(&module).expect("generation");
    let c_source = &generated.source;
    assert!(
        c_source.contains("astra_div_i32("),
        "signed division must use the overflow-safe helper:\n{c_source}"
    );
    assert!(
        c_source.contains("astra_rem_i32("),
        "signed remainder must use the overflow-safe helper:\n{c_source}"
    );
    if let Some(result) = gcc_run(c_source) {
        let (_stdout, code) = result.unwrap_or_else(|error| panic!("gcc failed: {error}"));
        assert_eq!(code, 0, "MIN/-1 and MIN%-1 did not wrap under gcc -O2");
    }
}
