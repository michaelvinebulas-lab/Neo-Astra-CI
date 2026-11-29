//! Structural tests plus a plain-`javac` compile check for the Java backend.

use std::process::Command;

use astra_codegen_java::{generate, GeneratedJava, IntegerPolicy, JavaModule};
use astra_core::checker::{check_resolved, CheckOptions};
use astra_core::edition::Edition;
use astra_core::mode::Mode;
use astra_core::parser::{parse_with_options, ParseOptions};
use astra_core::resolver::resolve_module;

const DEMO: &str = r#"
module app.demo

struct User { name: str, age: i32 }
enum Status { Pending, Active(reason: str) }

fn add(a: i32, b: i32) -> i32 { return a + b }

fn describe(status: Status) -> str {
    return match status {
        Status.Pending => "pending",
        Status.Active(reason) => reason,
        _ => "unknown",
    }
}

pub fn main() -> i32 {
    println("hello, java")
    let mut scores = {"a": 1}
    scores.insert("b", 2)
    let mut items = [1, 2, 3]
    items.push(4)
    let user = User { name: "Ada", age: 36 }
    println(user.name)
    println(items.len())
    println(scores.get("b").unwrap())
    println(describe(Status.Pending))
    println(describe(Status.Active("ready")))
    let mut total = 0
    for value in items { total = total + value }
    for i in 0..3 { total = total + i }
    let mut n = 0
    while n < 2 { n = n + 1 }
    if total > 0 { println("positive") } else { println("zero") }
    let opt = Some(7)
    println(opt.unwrap())
    let res = Ok(3)
    println(res.unwrap())
    return add(total, 1)
}
"#;

fn module(source: &str, policy: IntegerPolicy, mode: Mode) -> JavaModule {
    let ast = parse_with_options(
        source,
        ParseOptions {
            edition: Edition::V0_2,
        },
    )
    .unwrap_or_else(|error| panic!("parse failed for {source:?}: {error:?}"));
    let hir = resolve_module(&ast)
        .unwrap_or_else(|error| panic!("resolve failed for {source:?}: {error:?}"));
    let checked = check_resolved(
        &ast,
        &hir,
        CheckOptions::new(mode).with_edition(Edition::V0_2),
    )
    .unwrap_or_else(|error| panic!("type check failed for {source:?}: {error:?}"));
    JavaModule {
        name: checked.module.name.clone(),
        ast,
        hir: checked.module,
        annotations: checked.annotations,
        manual_memory_scopes: checked.manual_memory_scopes,
        integer_policy: policy,
    }
}

fn emit(source: &str) -> GeneratedJava {
    emit_with_mode(source, Mode::Core)
}

fn emit_with_mode(source: &str, mode: Mode) -> GeneratedJava {
    generate(&module(source, IntegerPolicy::Wrapping, mode)).expect("emission should succeed")
}

fn error(source: &str, policy: IntegerPolicy, mode: Mode) -> String {
    generate(&module(source, policy, mode))
        .err()
        .map(|error| format!("{}: {}", error.code, error.message))
        .expect("emission should fail")
}

fn javac_run(generated: &GeneratedJava) -> (bool, String) {
    let available = Command::new("javac")
        .arg("-version")
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false);
    if !available {
        return (true, String::new());
    }
    let dir = tempfile::tempdir().expect("temp dir");
    let stem = generated
        .manifest
        .lines()
        .find_map(|line| line.strip_prefix("  \"class\": \""))
        .and_then(|line| line.strip_suffix("\","))
        .expect("manifest has a class name");
    let source_path = dir.path().join(format!("{stem}.java"));
    let classes = dir.path().join("classes");
    std::fs::create_dir(&classes).expect("create classes dir");
    std::fs::write(&source_path, &generated.source).expect("write source");
    let build = Command::new("javac")
        .arg("-d")
        .arg(&classes)
        .arg(&source_path)
        .output()
        .expect("javac should start");
    let class_files: Vec<_> = std::fs::read_dir(&classes)
        .expect("read classes")
        .filter_map(Result::ok)
        .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "class"))
        .collect();
    (
        build.status.success() && !class_files.is_empty(),
        String::from_utf8_lossy(&build.stderr).into_owned(),
    )
}

#[test]
fn target_and_manifest_are_stable() {
    let generated = emit(DEMO);
    assert_eq!(generated.target, "java");
    assert!(generated.manifest.contains("\"target\": \"java\""));
    assert!(generated.manifest.contains("\"source\": \"demo.java\""));
}

#[test]
fn generated_source_has_public_final_class_and_runtime() {
    let generated = emit(DEMO);
    let source = generated.source;
    assert!(source.contains("public final class demo"));
    assert!(source.contains("public static final class AstraList<T>"));
    assert!(source.contains("public static final class AstraMap<K, V>"));
    assert!(source.contains("public static void println(Object value)"));
    assert!(source.contains("public static <T, E> T propagate(AstraResult<T, E> result)"));
}

#[test]
fn items_map_to_java_declarations() {
    let generated = emit(DEMO);
    let source = generated.source;
    assert!(source.contains("public static final class User"));
    assert!(source.contains("public String name;"));
    assert!(source.contains("public enum Status"));
    assert!(source.contains("public static final class Status_Active"));
    assert!(source.contains("public static Integer add("));
    assert!(source.contains("instanceof Status.Status_Active"));
    assert!(source.contains("AstraMap<String, Integer>"));
    assert!(source.contains("AstraList<Integer>"));
    assert!(source.contains("public static void main(String[] args)"));
}

#[test]
fn constant_enum_match_uses_java_switch_expression() {
    let generated = emit(
        "module app.choice\n\
         enum Color { Red, Green, Blue }\n\
         fn label(color: Color) -> str {\n\
             return match color {\n\
                 Color.Red => \"red\",\n\
                 Color.Green => \"green\",\n\
                 _ => \"blue\",\n\
             }\n\
         }\n\
         pub fn main() -> i32 { return 0 }",
    );
    assert!(generated.source.contains("switch (color)"));
    assert!(generated.source.contains("case Red ->"));
    let (ok, stderr) = javac_run(&generated);
    assert!(ok, "javac rejected generated source:\n{stderr}");
}

#[test]
fn generated_source_compiles_with_plain_javac() {
    let generated = emit(DEMO);
    let (ok, stderr) = javac_run(&generated);
    assert!(ok, "javac rejected generated source:\n{stderr}");
}

#[test]
fn foreign_modules_are_jni_style_native_declarations() {
    let generated = emit_with_mode(
        "module app.ffi\n\
         foreign module host { fn add(a: i32, b: i32) -> i32 }\n\
         pub fn main() -> i32 { return host.add(1, 2) }",
        Mode::System,
    );
    assert!(generated.source.contains("public static final class host"));
    assert!(generated
        .source
        .contains("public static native Integer add(Integer a, Integer b);"));
    let (ok, stderr) = javac_run(&generated);
    assert!(ok, "javac rejected generated source:\n{stderr}");
}

#[test]
fn error_effects_map_to_result_helper() {
    let generated = emit(
        "module app.effect\n\
         fn parse() -> i32 ! ParseIntError { return 1 }\n\
         pub fn main() -> i32 { return 0 }",
    );
    let source = &generated.source;
    assert!(source.contains("AstraResult<Integer, AstraParseIntError>"));
    assert!(source.contains("catch (AstraPropagate"));
    assert!(source.contains("return ok("));
    let (ok, stderr) = javac_run(&generated);
    assert!(ok, "javac rejected generated source:\n{stderr}");
}

#[test]
fn safe_checked_and_arbitrary_policies_are_rejected() {
    let source = "module app.policy\npub fn main() -> i32 { return 0 }";
    let safe = error(source, IntegerPolicy::SafeChecked, Mode::Core);
    assert!(safe.contains("NS8001"), "{safe}");
    assert!(safe.contains("safe-checked"), "{safe}");
    let arbitrary = error(source, IntegerPolicy::Arbitrary, Mode::Core);
    assert!(arbitrary.contains("NS8001"), "{arbitrary}");
    assert!(arbitrary.contains("arbitrary"), "{arbitrary}");
}

#[test]
fn manual_memory_is_rejected() {
    let message = error(
        "module app.manual\n\
         pub fn main() -> i32 {\n\
             {@memory:manual;\n\
                 let value = 1\n\
             }\n\
             return 0\n\
         }",
        IntegerPolicy::Wrapping,
        Mode::System,
    );
    assert!(message.contains("NS8001"), "{message}");
    assert!(message.contains("memory(manual)"), "{message}");
}

#[test]
fn unsupported_features_are_rejected_with_stable_codes() {
    let cases = [
        (
            "module app.parallel\npub fn main() -> i32 {\n    spawn || {\n        println(1)\n    }\n    return 0\n}",
            "NS8021",
        ),
        (
            "module app.imp\nimport app.other\npub fn main() -> i32 { return 0 }",
            "NS8021",
        ),
        (
            "module app.deferral\npub fn main() -> i32 {\n    defer println(1)\n    return 0\n}",
            "NS8021",
        ),
        (
            "module app.failure\nstruct E(i32)\nfn f() -> i32 ! E { fail E(1) }\npub fn main() -> i32 { return 0 }",
            "NS8021",
        ),
        (
            "module app.fntype\nfn apply(f: fn(i32) -> i32) -> i32 { return 0 }\npub fn main() -> i32 { return 0 }",
            "NS8021",
        ),
        (
            "module app.multi\nfn parse() -> i32 ! ParseIntError | OverflowError { return 0 }\npub fn main() -> i32 { return 0 }",
            "NS8001",
        ),
    ];
    for (source, code) in cases {
        let message = error(source, IntegerPolicy::Wrapping, Mode::System);
        assert!(message.contains(code), "{source}\n=> {message}");
    }
}

#[test]
fn inline_scripts_and_channels_are_rejected() {
    let channel = error(
        "module app.chan\nfn send(channel: Channel<str>) -> () { return () }\npub fn main() -> i32 { return 0 }",
        IntegerPolicy::Wrapping,
        Mode::System,
    );
    assert!(channel.contains("NS8021"), "{channel}");
    let script = error(
        "module app.script\n\
         {@script:js as helper;\n\
              @mode(core)\n\
              @exports { fn value() -> i32 }\n\
              @impl\n\
              export function value() { return 1 }\n\
          @end\n\
          }\n\
         pub fn main() -> i32 { return 0 }",
        IntegerPolicy::Wrapping,
        Mode::Core,
    );
    assert!(script.contains("NS8021"), "{script}");
}
