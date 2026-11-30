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

/// Builds a module without type checking, for backend-only rejection cases
/// the checker itself already reports (for example out-of-range literals).
fn module_unchecked(source: &str, policy: IntegerPolicy, _mode: Mode) -> JavaModule {
    let ast = parse_with_options(
        source,
        ParseOptions {
            edition: Edition::V0_2,
        },
    )
    .unwrap_or_else(|error| panic!("parse failed for {source:?}: {error:?}"));
    let hir = resolve_module(&ast)
        .unwrap_or_else(|error| panic!("resolve failed for {source:?}: {error:?}"));
    JavaModule {
        name: hir.name.clone(),
        ast,
        hir,
        annotations: Vec::new(),
        manual_memory_scopes: Vec::new(),
        integer_policy: policy,
    }
}

fn error_unchecked(source: &str) -> String {
    generate(&module_unchecked(
        source,
        IntegerPolicy::Wrapping,
        Mode::Core,
    ))
    .err()
    .map(|error| format!("{}: {}", error.code, error.message))
    .expect("emission should fail")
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

#[test]
fn numeric_literals_are_width_aware_and_compile() {
    let generated = emit(
        "module app.nums\n\
         pub fn main() -> i32 {\n\
             let small = 7i8\n\
             let medium = 4000000000u32\n\
             let big = 9223372036854775807i64\n\
             let huge = 18446744073709551615u64\n\
             let float = 1.5f32\n\
             let hex = 0xdeadbeefu32\n\
             let binary = 0b1010u8\n\
             println(small)\n\
             println(medium)\n\
             println(big)\n\
             println(huge)\n\
             println(float)\n\
             println(hex)\n\
             println(binary)\n\
             return 0\n\
         }",
    );
    let source = &generated.source;
    assert!(source.contains("4000000000L"), "{source}");
    assert!(source.contains("9223372036854775807L"), "{source}");
    assert!(source.contains("0xFFFFFFFFFFFFFFFFL"), "{source}");
    assert!(source.contains("1.5f"), "{source}");
    assert!(source.contains("0xdeadbeefL"), "{source}");
    assert!(!source.contains("0xdeadbeeff"), "{source}");
    let (ok, stderr) = javac_run(&generated);
    assert!(ok, "javac rejected generated source:\n{stderr}");
}

#[test]
fn out_of_range_numeric_literals_are_rejected() {
    let message =
        error_unchecked("module app.badnum\npub fn main() -> i32 { let value = 300i8\nreturn 0 }");
    assert!(message.contains("NS8021"), "{message}");
    assert!(message.contains("out of range"), "{message}");
    let message = error_unchecked(
        "module app.badfloat\npub fn main() -> i32 { let value = 1e40f32\nreturn 0 }",
    );
    assert!(message.contains("NS8021"), "{message}");
}

#[test]
fn narrow_integer_arithmetic_restores_java_types() {
    let generated = emit(
        "module app.narrow\n\
         fn add8(a: i8, b: i8) -> i8 { return a + b }\n\
         fn add16(a: i16, b: i16) -> i16 { return a + b }\n\
         pub fn main() -> i32 {\n\
             let x = add8(1, 2)\n\
             let y = add16(3, 4)\n\
             println(x)\n\
             println(y)\n\
             return 0\n\
         }",
    );
    let source = &generated.source;
    assert!(source.contains("((byte)"), "{source}");
    assert!(source.contains("((short)"), "{source}");
    let (ok, stderr) = javac_run(&generated);
    assert!(ok, "javac rejected generated source:\n{stderr}");
}

#[test]
fn bare_return_in_unit_function_compiles() {
    let generated = emit(
        "module app.unit\n\
         fn noop() -> () {\n\
             return\n\
         }\n\
         pub fn main() -> i32 {\n\
             noop()\n\
             return 0\n\
         }",
    );
    assert!(generated.source.contains("return null;"));
    let (ok, stderr) = javac_run(&generated);
    assert!(ok, "javac rejected generated source:\n{stderr}");
}

#[test]
fn expression_helpers_capture_enclosing_locals_and_do_not_wrap_returns() {
    let generated = emit(
        "module app.capture\n\
         fn effectful() -> i32 ! ParseIntError {\n\
             let computed = {\n\
                 let doubled = 1 + 1\n\
                 doubled\n\
             }\n\
             return computed\n\
         }\n\
         pub fn main() -> i32 {\n\
             let limit = 3\n\
             let blocked = {\n\
                 let doubled = limit + 1\n\
                 doubled\n\
             }\n\
             let mapped = {\"key\": limit}\n\
             let chosen = if limit > 0 {\n\
                 let candidate = limit + 1\n\
                 candidate\n\
             } else {\n\
                 let fallback = limit - 1\n\
                 fallback\n\
             }\n\
             println(blocked)\n\
             println(mapped.get(\"key\").unwrap())\n\
             println(chosen)\n\
             match effectful() {\n\
                 Ok(value) => println(value),\n\
                 Err(error) => println(error),\n\
             }\n\
             return 0\n\
         }",
    );
    let source = &generated.source;
    // Helpers take the captured `limit` (and the effectful helper's locals).
    assert!(
        source.contains("private static Integer") && source.contains("Integer limit"),
        "{source}"
    );
    // No helper tail return is wrapped in `ok(...)`.
    assert!(!source.contains("return ok((doubled))"), "{source}");
    let (ok, stderr) = javac_run(&generated);
    assert!(ok, "javac rejected generated source:\n{stderr}");
}

#[test]
fn unit_typed_block_expression_emits_plain_statements() {
    let generated = emit(
        "module app.unitblock\n\
         pub fn main() -> i32 {\n\
             {\n\
                 println(\"block\")\n\
             }\n\
             return 0\n\
         }",
    );
    let (ok, stderr) = javac_run(&generated);
    assert!(ok, "javac rejected generated source:\n{stderr}");
}

#[test]
fn builtin_methods_match_checker_signatures_and_compile() {
    let generated = emit(
        "module app.builtins\n\
         fn make_result() -> Result<i32, ParseIntError> { return Ok(3) }\n\
         pub fn main() -> i32 {\n\
             let opt = Some(1)\n\
             println(opt.is_some())\n\
             println(opt.is_none())\n\
             println(opt.unwrap_or(2))\n\
             let res = make_result()\n\
             println(res.is_ok())\n\
             println(res.is_err())\n\
             println(res.error())\n\
             println(res.unwrap_or(4))\n\
             let mut map = {\"a\": 1}\n\
             println(map.insert(\"b\", 2))\n\
             println(map.contains(\"a\"))\n\
             println(map.get(\"a\").unwrap())\n\
             let mut arr = [10, 20]\n\
             println(arr.len())\n\
             println(arr.get(0).unwrap())\n\
             println(arr.get(5).is_none())\n\
             match 1.checked_add(2) { Ok(v) => println(v), Err(e) => println(e) }\n\
             match 1.checked_mul(2) { Ok(v) => println(v), Err(e) => println(e) }\n\
             match 9.checked_div(3) { Ok(v) => println(v), Err(e) => println(e) }\n\
             println(2.wrapping_mul(3))\n\
             println(9.wrapping_div(2))\n\
             let text = \"héllo\"\n\
             println(text.len())\n\
             println(text.char_count())\n\
             match text.char_at(1) { Some(ch) => println(ch), None => println(\"none\") }\n\
             match text.byte_at(1) { Some(b) => println(b), None => println(\"none\") }\n\
             match text.slice(0, 1) { Ok(part) => println(part), Err(e) => println(\"bad\") }\n\
             println(text.bytes().slice(0, 2))\n\
             return 0\n\
         }",
    );
    let source = &generated.source;
    for expected in [
        ".isSome()",
        ".isNone()",
        ".unwrapOr(",
        ".isOk()",
        ".isErr()",
        ".errorValue()",
        ".containsKey(",
        "optionGet(",
        "checkedMul(",
        "checkedDiv(",
        "wrappingMul(",
        "wrappingDiv(",
        "public static long len(String value)",
        "AstraOption<Integer> byteAt(",
        "AstraOption<String> charAt(",
        "AstraResult<String, AstraSliceError> slice(",
    ] {
        assert!(source.contains(expected), "missing {expected}");
    }
    let (ok, stderr) = javac_run(&generated);
    assert!(ok, "javac rejected generated source:\n{stderr}");
}

#[test]
fn bool_and_float_matches_avoid_java_switch() {
    let generated = emit(
        "module app.boolmatch\n\
         fn choose(flag: bool) -> i32 {\n\
             return match flag {\n\
                 true => 1,\n\
                 false => 0,\n\
             }\n\
         }\n\
         pub fn main() -> i32 { println(choose(true))\nreturn 0 }",
    );
    let source = &generated.source;
    assert!(!source.contains("switch (flag)"), "{source}");
    assert!(source.contains("AssertionError"), "{source}");
    let (ok, stderr) = javac_run(&generated);
    assert!(ok, "javac rejected generated source:\n{stderr}");
}

#[test]
fn float_matches_use_instanceof_chain_not_switch() {
    let generated = emit(
        "module app.floatmatch\n\
         fn classify(x: f64) -> i32 {\n\
             return match x {\n\
                 1.5 => 1,\n\
                 _ => 0,\n\
             }\n\
         }\n\
         pub fn main() -> i32 { println(classify(1.5))\nreturn 0 }",
    );
    let source = &generated.source;
    assert!(!source.contains("switch (x)"), "{source}");
    assert!(source.contains("java.util.Objects.equals"), "{source}");
    let (ok, stderr) = javac_run(&generated);
    assert!(ok, "javac rejected generated source:\n{stderr}");
}

#[test]
fn payload_enum_with_one_variant_emits_valid_enum() {
    let generated = emit(
        "module app.onevariant\n\
         enum Only { Item(value: i32) }\n\
         fn get(value: Only) -> i32 {\n\
             return match value {\n\
                 Only.Item(v) => v,\n\
             }\n\
         }\n\
         pub fn main() -> i32 { println(get(Only.Item(7)))\nreturn 0 }",
    );
    let source = &generated.source;
    assert!(source.contains("Item;"), "{source}");
    assert!(source.contains("instanceof Only.Only_Item"), "{source}");
    let (ok, stderr) = javac_run(&generated);
    assert!(ok, "javac rejected generated source:\n{stderr}");
}

#[test]
fn plain_enum_match_default_throws_assertion_error() {
    let generated = emit(
        "module app.enumthrow\n\
         enum Color { Red, Green }\n\
         fn label(c: Color) -> i32 {\n\
             return match c {\n\
                 Color.Red => 1,\n\
                 Color.Green => 2,\n\
             }\n\
         }\n\
         pub fn main() -> i32 { println(label(Color.Red))\nreturn 0 }",
    );
    let source = &generated.source;
    assert!(source.contains("switch (c)"), "{source}");
    assert!(
        source.contains("default -> throw new AssertionError"),
        "{source}"
    );
    let (ok, stderr) = javac_run(&generated);
    assert!(ok, "javac rejected generated source:\n{stderr}");
}

#[test]
fn object_selector_qualifies_plain_enum_labels() {
    let generated = emit(
        "module app.mixed\n\
         enum Mixed { Plain, Data(value: i32) }\n\
         fn describe(v: Mixed) -> i32 {\n\
             return match v {\n\
                 Mixed.Plain => 0,\n\
                 Mixed.Data(value) => value,\n\
             }\n\
         }\n\
         pub fn main() -> i32 { println(describe(Mixed.Plain))\nreturn 0 }",
    );
    let source = &generated.source;
    assert!(source.contains("Mixed.Plain"), "{source}");
    let (ok, stderr) = javac_run(&generated);
    assert!(ok, "javac rejected generated source:\n{stderr}");
}

#[test]
fn reserved_runtime_names_are_rejected() {
    for source in [
        "module app.reserve1\nstruct AstraList { value: i32 }\npub fn main() -> i32 { return 0 }",
        "module app.reserve2\nfn astra_main() -> i32 { return 0 }\npub fn main() -> i32 { return 0 }",
        "module app.reserve3\nstruct String { value: i32 }\npub fn main() -> i32 { return 0 }",
    ] {
        let message = error(source, IntegerPolicy::Wrapping, Mode::Core);
        assert!(message.contains("NS8021"), "{source}\n=> {message}");
    }
}

#[test]
fn main_validation_covers_parameters_and_return_type() {
    let params = error_unchecked("module app.mainparams\npub fn main(x: i32) -> i32 { return 0 }");
    assert!(
        params.contains("NS8021") && params.contains("parameters"),
        "{params}"
    );
    let result = error_unchecked("module app.mainret\npub fn main() -> str { return \"\" }");
    assert!(
        result.contains("NS8021") && result.contains("i32"),
        "{result}"
    );
}

#[test]
fn exported_and_scoped_main_get_entry_point() {
    let exported = emit(
        "module app.exported\n\
         export default fn main() -> i32 { return 0 }",
    );
    assert!(exported.source.contains("astra_main()"));
    assert!(exported
        .source
        .contains("public static void main(String[] args)"));
    let (ok, stderr) = javac_run(&exported);
    assert!(ok, "javac rejected generated source:\n{stderr}");

    let scoped = emit_with_mode(
        "module app.scopedmain\n\
         @mode(system) {\n\
             pub fn main() -> i32 { return 0 }\n\
         }",
        Mode::System,
    );
    assert!(scoped.source.contains("astra_main()"));
    let (ok, stderr) = javac_run(&scoped);
    assert!(ok, "javac rejected generated source:\n{stderr}");
}

#[test]
fn tuples_larger_than_four_are_rejected() {
    let message = error_unchecked(
        "module app.bigtuple\npub fn main() -> i32 { let t = (1, 2, 3, 4, 5)\nreturn 0 }",
    );
    assert!(message.contains("NS8021"), "{message}");
    assert!(message.contains("four elements"), "{message}");
}

#[test]
fn generic_struct_init_uses_checker_types() {
    let generated = emit(
        "module app.generic\n\
         struct Box<T> { value: T }\n\
         pub fn main() -> i32 {\n\
             let b = Box { value: \"hi\" }\n\
             println(b.value)\n\
             return 0\n\
         }",
    );
    assert!(
        generated.source.contains("new Box<String>"),
        "{}",
        generated.source
    );
    let (ok, stderr) = javac_run(&generated);
    assert!(ok, "javac rejected generated source:\n{stderr}");
}

#[test]
fn unsupported_export_forms_are_rejected() {
    for source in [
        "module app.exportlist\nfn helper() -> i32 { return 1 }\nexport { helper }\npub fn main() -> i32 { return 0 }",
        "module app.exportall\npub fn main() -> i32 { return 0 }\nexport * from \"other\"",
        "module app.exportvalue\nexport default 1\npub fn main() -> i32 { return 0 }",
    ] {
        let message = error_unchecked(source);
        assert!(message.contains("NS8021"), "{source}\n=> {message}");
    }
}

#[test]
fn explicit_type_arguments_are_rejected() {
    let message = error(
        "module app.turbofish\n\
         fn identity<T>(x: T) -> T { return x }\n\
         pub fn main() -> i32 { return identity::<i32>(1) }",
        IntegerPolicy::Wrapping,
        Mode::Core,
    );
    assert!(message.contains("NS8021"), "{message}");
    assert!(message.contains("type arguments"), "{message}");
}

#[test]
fn unicode_identifiers_do_not_collide_and_compile() {
    let generated = emit(
        "module app.unicode\n\
         pub fn main() -> i32 {\n\
             let café = 1\n\
             let cafe = 2\n\
             println(café)\n\
             println(cafe)\n\
             return 0\n\
         }",
    );
    let source = &generated.source;
    assert!(source.contains("cafe"), "{source}");
    assert!(source.contains("caf_"), "{source}");
    assert_ne!(
        source.matches("println((cafe").count(),
        2,
        "Unicode name must not collapse onto the ASCII name"
    );
    let (ok, stderr) = javac_run(&generated);
    assert!(ok, "javac rejected generated source:\n{stderr}");
}
