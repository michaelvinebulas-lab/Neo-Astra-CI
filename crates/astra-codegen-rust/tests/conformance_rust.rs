//! Conformance gate for the Rust backend first slice.
//!
//! Every case that the backend claims support must emit, compile with `rustc`,
//! run, and match the shared `.expected` stdout. Cases the first slice cannot
//! lower are listed in [`KNOWN_GAPS`] with an owning task; a listed case that
//! starts emitting fails the test, so the ledger cannot rot.

use std::path::{Path, PathBuf};
use std::process::Command;

use astra_capabilities::Mode;
use astra_codegen_rust::{GeneratedRust, IntegerPolicy, RustModule, generate};
use astra_core::checker::{CheckOptions, check_resolved};
use astra_core::parser::parse;
use astra_core::resolver::resolve_module;

/// Cases the first slice does not lower yet, with the task that owns them.
const KNOWN_GAPS: &[(&str, &str)] = &[
    ("channels", "LS-RUST-08: Task/Channel runtime"),
    ("channel_messages", "LS-RUST-08: Task/Channel runtime"),
    ("defer_order", "LS-RUST-09: defer lowering"),
];

fn cases_directory() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../conformance/cases")
}

fn known_gap(name: &str) -> Option<&'static str> {
    KNOWN_GAPS
        .iter()
        .find(|(case, _)| *case == name)
        .map(|(_, owner)| *owner)
}

fn normalize(text: &str) -> String {
    text.replace("\r\n", "\n").trim_end().to_string()
}

fn emit_case(source: &str) -> Result<GeneratedRust, String> {
    let module = parse(source).map_err(|error| format!("parse failed: {error:?}"))?;
    let resolved = resolve_module(&module).map_err(|error| format!("resolve failed: {error:?}"))?;
    let checked = check_resolved(&module, &resolved, CheckOptions::new(Mode::Core))
        .map_err(|error| format!("type check failed: {error:?}"))?;
    let rust_module = RustModule {
        name: checked.module.name.clone(),
        ast: module,
        hir: checked.module,
        annotations: checked.annotations,
        manual_memory_scopes: checked.manual_memory_scopes,
        integer_policy: IntegerPolicy::Wrapping,
    };
    generate(&rust_module).map_err(|error| format!("{}: {}", error.code, error.message))
}

fn run_case(generated: &GeneratedRust) -> Result<String, String> {
    let dir = tempfile::tempdir().map_err(|error| format!("temp dir: {error}"))?;
    let source = dir.path().join("main.rs");
    let exe = dir.path().join(if cfg!(windows) {
        "program.exe"
    } else {
        "program"
    });
    std::fs::write(&source, &generated.source).map_err(|error| format!("write: {error}"))?;
    let build = Command::new("rustc")
        .arg("--edition")
        .arg("2021")
        .arg("-A")
        .arg("warnings")
        .arg("-o")
        .arg(&exe)
        .arg(&source)
        .output()
        .map_err(|error| format!("start rustc: {error}"))?;
    if !build.status.success() {
        return Err(String::from_utf8_lossy(&build.stderr).into_owned());
    }
    let run = Command::new(&exe)
        .output()
        .map_err(|error| format!("run program: {error}"))?;
    let stdout = String::from_utf8_lossy(&run.stdout).into_owned();
    let code = run.status.code().unwrap_or(-1);
    let mut rendered = stdout.trim_end_matches('\n').to_string();
    if !rendered.is_empty() {
        rendered.push('\n');
    }
    rendered.push_str(&format!("RETURN={code}"));
    Ok(normalize(&rendered))
}

#[test]
fn rust_backend_passes_supported_conformance_cases() {
    let directory = cases_directory();
    let mut cases = std::fs::read_dir(&directory)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", directory.display()))
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "ns"))
        .collect::<Vec<PathBuf>>();
    cases.sort();

    assert!(
        !cases.is_empty(),
        "no conformance cases in {}",
        directory.display()
    );

    let mut passed = 0;
    let mut gapped = 0;
    let mut failures = Vec::new();

    for path in &cases {
        let name = Path::new(path).file_stem().map_or_else(
            || "<unknown>".to_string(),
            |stem| stem.to_string_lossy().into_owned(),
        );
        let source = std::fs::read_to_string(path)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
        let result = emit_case(&source);

        if let Some(owner) = known_gap(&name) {
            gapped += 1;
            if result.is_ok() {
                failures.push(format!(
                    "{name}: listed as a Rust gap but it now emits; remove it from KNOWN_GAPS ({owner})"
                ));
            }
            continue;
        }

        let generated = match result {
            Ok(generated) => generated,
            Err(error) => {
                failures.push(format!("{name}: Rust emission failed: {error}"));
                continue;
            }
        };
        let actual = match run_case(&generated) {
            Ok(actual) => actual,
            Err(error) => {
                failures.push(format!("{name}: rustc/run failed:\n{error}"));
                continue;
            }
        };
        let expected = normalize(
            &std::fs::read_to_string(path.with_extension("expected"))
                .unwrap_or_else(|error| panic!("cannot read expected: {error}")),
        );
        if actual != expected {
            failures.push(format!(
                "{name}: output mismatch\n--- expected ---\n{expected}\n--- actual ---\n{actual}"
            ));
            continue;
        }
        passed += 1;
    }

    assert!(
        failures.is_empty(),
        "{} supported case(s) passed, {} gapped; failures:\n{}",
        passed,
        gapped,
        failures.join("\n\n")
    );
}
