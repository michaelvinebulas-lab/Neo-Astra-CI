//! Output-contract tests for the CLI.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_project(files: &[(&str, &str)]) -> PathBuf {
    let unique = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir =
        std::env::temp_dir().join(format!("astra-cli-output-{}-{unique}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    for (relative, contents) in files {
        let path = dir.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, contents).unwrap();
    }
    dir
}

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_astra-native"))
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn failing_check_has_empty_stdout() {
    let dir = temp_project(&[
        ("core.json", "{ \"package\": { \"name\": \"demo\" } }"),
        (
            "src/main.ns",
            "pub fn main() -> i32 {\n    return \"x\"\n}\n",
        ),
    ]);
    let output = run(&["check", dir.to_str().unwrap()]);
    let _ = fs::remove_dir_all(&dir);

    assert!(!output.status.success());
    assert!(
        output.stdout.is_empty(),
        "stdout: {}",
        String::from_utf8_lossy(&output.stdout)
    );

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("error[NS"), "{stderr}");
    assert!(stderr.contains("aborting"), "{stderr}");
    assert!(!stderr.contains("Manifest:"), "{stderr}");
}

#[test]
fn successful_check_prints_manifest_without_format() {
    let dir = temp_project(&[
        ("core.json", "{ \"package\": { \"name\": \"demo\" } }"),
        ("src/main.ns", "pub fn main() -> i32 {\n    return 0\n}\n"),
    ]);
    let output = run(&["check", dir.to_str().unwrap()]);
    let _ = fs::remove_dir_all(&dir);

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Manifest: "), "{stdout}");
    assert!(stdout.contains("Package: demo"), "{stdout}");
    assert!(!stdout.contains("Format: "), "{stdout}");
}

#[test]
fn explain_code_reports_missing_corpus() {
    let output = run(&["explain", "NS4001"]);

    assert!(!output.status.success());
    assert!(
        output.stdout.is_empty(),
        "stdout: {}",
        String::from_utf8_lossy(&output.stdout)
    );

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("explanations are not bundled"), "{stderr}");
    assert!(stderr.contains("spec-v0.1.md"), "{stderr}");
}

#[test]
fn doctor_still_probes_rust_after_the_build_gate_opened() {
    // `astra build` gained a path for eighteen backends, but `astra doctor`
    // still probes only c, native and rust. Opening the build gate must not
    // have disturbed the rust probe.
    let output = run(&["doctor", "--target", "rust"]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(
        output.status.success(),
        "doctor --target rust must pass\nstdout: {stdout}\nstderr: {stderr}"
    );
    assert!(stdout.contains("resolved:"), "{stdout}");
    assert!(stdout.contains("rustc"), "{stdout}");
}

#[test]
fn doctor_refuses_a_target_that_is_not_buildable() {
    // The gate derives from the build table, so the only thing doctor turns
    // away is a target `astra build` cannot drive either.
    let output = run(&["doctor", "--target", "nova"]);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(!output.status.success());
    assert!(
        stderr.contains("target 'nova' is not a buildable target"),
        "{stderr}"
    );
}

#[test]
fn doctor_does_not_refuse_a_target_that_build_supports() {
    // Regression: doctor used to allow only c, native and rust, so every other
    // buildable target was refused even though `astra build` drives it. Whether
    // `go` resolves depends on the machine; not being refused must not.
    let output = run(&["doctor", "--target", "go"]);
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        !combined.contains("is not a buildable target"),
        "go must not be refused: {combined}"
    );
}

#[test]
fn doctor_reports_no_toolchain_for_an_emit_only_target() {
    // `lua` emits source and runs nothing, so there is nothing to resolve and
    // the answer is a pass rather than a refusal.
    let output = run(&["doctor", "--target", "lua"]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(
        output.status.success(),
        "doctor --target lua must pass\nstdout: {stdout}\nstderr: {stderr}"
    );
    assert!(stdout.contains("no toolchain required"), "{stdout}");
}
