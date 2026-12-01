//! Unit + end-to-end tests for the Rust backend first slice.

use std::process::Command;

use astra_capabilities::Mode;
use astra_codegen_rust::{GeneratedRust, IntegerPolicy, RustModule, generate};
use astra_core::checker::{CheckOptions, check_resolved};
use astra_core::parser::parse;
use astra_core::resolver::resolve_module;

fn compile_source(
    source: &str,
    policy: IntegerPolicy,
    mode: Mode,
) -> Result<GeneratedRust, String> {
    let module = parse(source).map_err(|error| format!("parse failed: {error:?}"))?;
    let resolved = resolve_module(&module).map_err(|error| format!("resolve failed: {error:?}"))?;
    let checked = check_resolved(&module, &resolved, CheckOptions::new(mode))
        .map_err(|error| format!("type check failed: {error:?}"))?;
    let rust_module = RustModule {
        name: checked.module.name.clone(),
        ast: module,
        hir: checked.module,
        annotations: checked.annotations,
        manual_memory_scopes: checked.manual_memory_scopes,
        integer_policy: policy,
    };
    generate(&rust_module).map_err(|error| format!("{}: {}", error.code, error.message))
}

fn emit(source: &str) -> GeneratedRust {
    emit_with_mode(source, Mode::Core)
}

fn emit_with_mode(source: &str, mode: Mode) -> GeneratedRust {
    compile_source(source, IntegerPolicy::Wrapping, mode).expect("emission should succeed")
}

fn rustc_run(generated: &GeneratedRust) -> (String, i32) {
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
    let run = Command::new(&exe).output().expect("program should run");
    (
        String::from_utf8_lossy(&run.stdout).into_owned(),
        run.status.code().unwrap_or(-1),
    )
}

#[test]
fn hello_world_compiles_and_runs() {
    let generated = emit("pub fn main() -> i32 { println(\"hello, rust\"); return 0 }");
    assert!(generated.source.contains("astra_main"));
    assert!(generated.source.contains("pub mod astra_rt"));
    let (stdout, code) = rustc_run(&generated);
    assert_eq!(stdout, "hello, rust\n");
    assert_eq!(code, 0);
}

#[test]
fn type_mapping_uses_rust_owned_types() {
    let generated = emit(
        "struct User { id: u64, name: str }\n\
         enum State { Idle, Ready(reason: str) }\n\
         pub fn main() -> i32 { \
             let mut scores = {\"a\": 1}; \
             scores.insert(\"b\", 2); \
             let mut bytes = bytes.new(2); \
             let pair: (i32, bool) = (1, true); \
             println(scores.len()); \
             println(bytes.len()); \
             println(pair.0); \
             return 0 \
         }",
    );
    let source = generated.source;
    assert!(source.contains("pub id: u64"));
    assert!(source.contains("pub name: std::string::String"));
    assert!(source.contains("Ready(std::string::String)"));
    assert!(source.contains("astra_rt::OrderedMap<std::string::String, i32>"));
    assert!(source.contains("Vec<u8>"));
}

#[test]
fn control_flow_structs_and_options_run() {
    let generated = emit(
        r#"
struct Profile { name: str, age: i32 }
enum Status { Pending, Active(reason: str) }
fn describe(status: Status) -> str {
    return match status {
        Status.Pending => "pending"
        Status.Active(reason) => reason
    }
}
pub fn main() -> i32 {
    let mut profile = Profile { name: "Ada", age: 36 }
    profile.name = "Neo"
    profile.age = profile.age + 1
    println(profile.name)
    println(profile.age)
    println(describe(Status.Pending))
    println(describe(Status.Active("ready")))
    let mut total = 0
    for value in [1, 2, 3] {
        total = total + value
    }
    println(total)
    return 0
}
"#,
    );
    let (stdout, code) = rustc_run(&generated);
    assert_eq!(stdout, "Neo\n37\npending\nready\n6\n");
    assert_eq!(code, 0);
}

#[test]
fn maps_keep_insertion_order() {
    let generated = emit(
        "pub fn main() -> i32 { \
             let mut scores = {\"a\": 1}; \
             scores.insert(\"b\", 2); \
             println(scores.len()); \
             println(scores.get(\"b\").unwrap()); \
             return 0 \
         }",
    );
    let (stdout, code) = rustc_run(&generated);
    assert_eq!(stdout, "2\n2\n");
    assert_eq!(code, 0);
}

#[test]
fn safe_checked_policy_is_rejected() {
    let source = "pub fn main() -> i32 { return 0 }";
    let error = compile_source(source, IntegerPolicy::SafeChecked, Mode::Core).unwrap_err();
    assert!(error.contains("NS8001"), "{error}");
    assert!(error.contains("safe-checked"), "{error}");
}

#[test]
fn manual_memory_is_rejected() {
    let error = compile_source(
        "pub fn main() -> i32 {\n    {@memory:manual;\n        let p = 1\n    }\n    return 0\n}",
        IntegerPolicy::Wrapping,
        Mode::System,
    )
    .unwrap_err();
    assert!(error.contains("NS8001"), "{error}");
    assert!(error.contains("memory(manual)"), "{error}");
}

#[test]
fn inline_scripts_are_rejected() {
    let error = compile_source(
        "{@script:js as helper;\n\
             @mode(core)\n\
             @exports { fn value() -> i32 }\n\
             @impl\n\
             export function value() { return 1 }\n\
         @end\n\
         }\n\
         pub fn main() -> i32 { return 0 }",
        IntegerPolicy::Wrapping,
        Mode::Core,
    )
    .unwrap_err();
    assert!(error.contains("NS8021"), "{error}");
    assert!(error.contains("script:js"), "{error}");
}

#[test]
fn foreign_modules_emit_unsafe_extern_blocks() {
    let generated = emit_with_mode(
        "foreign module host { fn add(a: i32, b: i32) -> i32 }\n\
         pub fn main() -> i32 { println(host.add(1, 2)); return 0 }",
        Mode::System,
    );
    assert!(generated.source.contains("unsafe extern \"C\""));
    assert!(generated.source.contains("unsafe { host::add(1, 2) }"));
}

#[test]
fn generated_manifest_builds_without_dependencies() {
    let generated = emit("pub fn main() -> i32 { return 0 }");
    assert!(generated.manifest.contains("[dependencies]"));
    assert!(generated.manifest.contains("edition = \"2021\""));
    let (_, code) = rustc_run(&generated);
    assert_eq!(code, 0);
}
