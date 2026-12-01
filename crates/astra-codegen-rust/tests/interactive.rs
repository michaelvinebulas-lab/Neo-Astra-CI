//! An actual Neo Astra program compiled to Rust and driven by stdin/stdout.

use std::io::Write;
use std::process::{Command, Stdio};

use astra_capabilities::Mode;
use astra_compiler_api::{CompileRequest, FrontendCompiler, SourceUnit};

fn compile_fixture_to_rust() -> (String, String) {
    let source = include_str!("fixtures/interactive.ns");
    let response = FrontendCompiler.compile(&CompileRequest {
        api_version: "1.0".to_owned(),
        source: SourceUnit {
            path: "src/main.ns".to_owned(),
            text: source.to_owned(),
        },
        target: "rust".to_owned(),
        edition: Default::default(),
        mode: Some(Mode::System),
        integer_policy: Default::default(),
        strings_model: Default::default(),
        ffi: Default::default(),
    });
    assert!(
        response.program.is_some() && response.diagnostics.is_empty(),
        "compiler API rejected the fixture: {:?}",
        response.diagnostics
    );

    let mut rust_source = None;
    let mut manifest = None;
    for artifact in &response.artifacts {
        match artifact.get("type").and_then(|value| value.as_str()) {
            Some("rust-source") => {
                rust_source = artifact
                    .get("content")
                    .and_then(|v| v.as_str())
                    .map(str::to_owned)
            }
            Some("rust-manifest") => {
                manifest = artifact
                    .get("content")
                    .and_then(|v| v.as_str())
                    .map(str::to_owned)
            }
            _ => {}
        }
    }
    (
        rust_source.expect("rust-source artifact"),
        manifest.expect("rust-manifest artifact"),
    )
}

fn build_release_binary(source: &str, manifest: &str) -> (std::path::PathBuf, tempfile::TempDir) {
    let dir = tempfile::tempdir().expect("temp dir");
    let src = dir.path().join("src");
    std::fs::create_dir(&src).expect("create src");
    std::fs::write(src.join("main.rs"), source).expect("write main.rs");
    std::fs::write(dir.path().join("Cargo.toml"), manifest).expect("write Cargo.toml");

    let build = Command::new("cargo")
        .args(["build", "--release", "--offline"])
        .current_dir(dir.path())
        .output()
        .expect("cargo should start");
    assert!(
        build.status.success(),
        "cargo build failed:\n{}",
        String::from_utf8_lossy(&build.stderr)
    );

    let binary = dir
        .path()
        .join("target")
        .join("release")
        .join(if cfg!(windows) {
            "interactive.exe"
        } else {
            "interactive"
        });
    assert!(binary.is_file(), "release binary missing");
    (binary, dir)
}

fn run_with_input(binary: &std::path::Path, input: &str) -> (String, i32) {
    let mut child = Command::new(binary)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn interactive binary");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(input.as_bytes())
        .expect("write stdin");
    let output = child.wait_with_output().expect("wait for binary");
    (
        String::from_utf8_lossy(&output.stdout).into_owned(),
        output.status.code().unwrap_or(-1),
    )
}

#[test]
fn interactive_program_compiles_to_rust_and_reads_stdin() {
    let (source, manifest) = compile_fixture_to_rust();
    assert!(source.contains("pub mod io"), "{source}");
    assert!(source.contains("astra_rt::read_int"), "{source}");

    let (binary, _dir) = build_release_binary(&source, &manifest);
    let (stdout, code) = run_with_input(&binary, "6\n");
    assert_eq!(stdout, "Enter a number:\n720\n");
    assert_eq!(code, 0);

    let (stdout, code) = run_with_input(&binary, "-4\n");
    assert_eq!(stdout, "Enter a number:\ninvalid input\n");
    assert_eq!(code, 1);
}
