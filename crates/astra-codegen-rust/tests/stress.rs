//! Large generated programs that verify the *real* Rust build path.
//!
//! The other tests compile generated source with `rustc` directly. These tests
//! write the generated source plus its generated `Cargo.toml` into a temporary
//! standalone crate, run `cargo build --release --offline`, assert that an
//! actual executable exists, and then run that executable and compare its
//! output. This is the closest local check to "does the Rust binary compile?".

use std::process::Command;

use astra_capabilities::Mode;
use astra_codegen_rust::{GeneratedRust, IntegerPolicy, RustModule, generate};
use astra_core::checker::{CheckOptions, check_resolved};
use astra_core::edition::Edition;
use astra_core::parser::{ParseOptions, parse_with_options};
use astra_core::resolver::resolve_module;

fn compile_ns(source: &str) -> GeneratedRust {
    let module = parse_with_options(
        source,
        ParseOptions {
            edition: Edition::V0_2,
        },
    )
    .unwrap_or_else(|error| {
        panic!(
            "parse stress program failed: {error:?}\n--- source head ---\n{}",
            &source[..source.len().min(600)]
        )
    });
    let resolved = resolve_module(&module).expect("resolve stress program");
    let checked = check_resolved(
        &module,
        &resolved,
        CheckOptions::new(Mode::Core).with_edition(Edition::V0_2),
    )
    .expect("check stress program");
    let rust_module = RustModule {
        name: checked.module.name.clone(),
        ast: module,
        hir: checked.module,
        annotations: checked.annotations,
        manual_memory_scopes: checked.manual_memory_scopes,
        integer_policy: IntegerPolicy::Wrapping,
    };
    generate(&rust_module).expect("emit stress program")
}

fn package_name(manifest: &str) -> String {
    manifest
        .lines()
        .find_map(|line| {
            let line = line.trim();
            line.strip_prefix("name = \"")
                .and_then(|rest| rest.strip_suffix('"'))
        })
        .expect("generated manifest has a package name")
        .to_owned()
}

fn build_release_binary(generated: &GeneratedRust) -> (std::path::PathBuf, tempfile::TempDir) {
    let dir = tempfile::tempdir().expect("temp dir");
    let src = dir.path().join("src");
    std::fs::create_dir(&src).expect("create src dir");
    std::fs::write(src.join("main.rs"), &generated.source).expect("write generated main.rs");
    std::fs::write(dir.path().join("Cargo.toml"), &generated.manifest)
        .expect("write generated Cargo.toml");

    let build = Command::new("cargo")
        .args(["build", "--release", "--offline"])
        .current_dir(dir.path())
        .output()
        .expect("cargo should start");
    assert!(
        build.status.success(),
        "cargo build --release failed for generated Rust source:\n{}",
        String::from_utf8_lossy(&build.stderr)
    );

    let name = package_name(&generated.manifest);
    let binary = dir
        .path()
        .join("target")
        .join("release")
        .join(if cfg!(windows) {
            format!("{name}.exe")
        } else {
            name
        });
    assert!(
        binary.is_file(),
        "release binary missing: {}",
        binary.display()
    );
    (binary, dir)
}

fn run_binary(binary: &std::path::Path) -> (String, i32) {
    let output = Command::new(binary).output().expect("run release binary");
    (
        String::from_utf8_lossy(&output.stdout).into_owned(),
        output.status.code().unwrap_or(-1),
    )
}

/// Builds a large Neo Astra source with `function_count` generated helper
/// functions and `entry_count` generated map entries.
fn stress_program(function_count: usize, entry_count: usize) -> String {
    let mut source = String::new();
    source.push_str("module app.stress\n\n");
    source.push_str("struct Record { id: i32, label: str, score: i32 }\n\n");
    source.push_str("enum Kind { Empty, One(value: i32), Pair(left: i32, right: i32) }\n\n");
    source.push_str("fn bump(value: i32) -> i32 {\n    let mut result = value\n    for step in 0..3 {\n        result = result + step\n    }\n    return result\n}\n\n");

    for index in 0..function_count {
        source.push_str(&format!(
            "fn helper_{index}(seed: i32) -> i32 {{\n\
             \x20   let mut acc = seed\n\
             \x20   for step in 0..4 {{\n\
             \x20       acc = acc + step\n\
             \x20   }}\n\
             \x20   return acc + {index}\n\
             }}\n\n"
        ));
    }

    source.push_str("pub fn main() -> i32 {\n");
    source.push_str("    let mut scores = {\"seed\": 0}\n");
    for index in 0..entry_count {
        source.push_str(&format!("    scores.insert(\"k{index}\", {index})\n"));
    }
    source.push_str("    let mut records: [Record] = []\n");
    for index in 0..20 {
        source.push_str(&format!(
            "    records.push(Record {{ id: {index}, label: \"record\", score: {index} * 2 }})\n"
        ));
    }
    source.push_str("    let mut total = 0\n");
    for index in 0..function_count {
        source.push_str(&format!("    total = total + helper_{index}({index})\n"));
    }
    source.push_str("    let text = \"héllo, stress\"\n");
    source.push_str("    println(total)\n");
    source.push_str("    println(scores.len())\n");
    source.push_str("    println(records.len())\n");
    source.push_str("    println(text.len())\n");
    source.push_str("    println(text.char_count())\n");
    source.push_str("    match text.slice(0, 1) {\n");
    source.push_str("        Ok(part) => println(part),\n");
    source.push_str("        Err(_) => println(\"bad slice\"),\n");
    source.push_str("    }\n");
    source.push_str("    match \"42\".to_int() {\n");
    source.push_str("        Ok(value) => println(value),\n");
    source.push_str("        Err(_) => println(\"bad int\"),\n");
    source.push_str("    }\n");
    source.push_str("    let flags = Kind.Pair(3, 4)\n");
    source.push_str("    match flags {\n");
    source.push_str("        Kind.Empty => println(0),\n");
    source.push_str("        Kind.One(value) => println(value),\n");
    source.push_str("        Kind.Pair(left, right) => println(left + right),\n");
    source.push_str("    }\n");
    source.push_str("    println(bump(10))\n");
    source.push_str("    return 0\n}\n");
    source
}

fn expected_output(function_count: usize, entry_count: usize) -> String {
    // helper_i(i) = i + (0+1+2+3) + i = 2i + 6.
    let total = function_count * function_count + 5 * function_count;
    format!("{total}\n{}\n20\n14\n13\nh\n42\n7\n13\n", 1 + entry_count)
}

fn check_stress(function_count: usize, entry_count: usize) {
    let source = stress_program(function_count, entry_count);
    let lines = source.lines().count();
    assert!(
        lines > 200,
        "stress program should be large, got {lines} lines"
    );

    let generated = compile_ns(&source);
    let generated_lines = generated.source.lines().count();
    assert!(
        generated_lines > lines,
        "generated Rust should be larger than the input ({generated_lines} vs {lines})"
    );

    let (binary, _dir) = build_release_binary(&generated);
    let (stdout, code) = run_binary(&binary);
    let expected = expected_output(function_count, entry_count);
    assert_eq!(stdout, expected, "stdout mismatch for {lines}-line program");
    assert_eq!(code, 0);
}

#[test]
fn medium_stress_program_compiles_as_a_release_binary_and_runs() {
    check_stress(60, 120);
}

#[test]
fn large_stress_program_compiles_as_a_release_binary_and_runs() {
    check_stress(120, 250);
}
