//! LS-RUST-07: a generated Rust binary can consume a path package and link a
//! foreign C-ABI function from it, using NoPM's Cargo adapter contract.

use std::process::Command;

use astra_capabilities::Mode;
use astra_codegen_rust::{GeneratedRust, IntegerPolicy, RustModule, generate};
use astra_core::checker::{CheckOptions, check_resolved};
use astra_core::parser::parse;
use astra_core::resolver::resolve_module;

fn compile(source: &str) -> GeneratedRust {
    let module = parse(source).expect("parse");
    let resolved = resolve_module(&module).expect("resolve");
    let checked =
        check_resolved(&module, &resolved, CheckOptions::new(Mode::System)).expect("check");
    let rust_module = RustModule {
        name: checked.module.name.clone(),
        ast: module,
        hir: checked.module,
        annotations: checked.annotations,
        manual_memory_scopes: checked.manual_memory_scopes,
        integer_policy: IntegerPolicy::Wrapping,
    };
    generate(&rust_module).expect("emit")
}

#[test]
fn generated_rust_binary_links_a_path_package() {
    let generated = compile(
        "module app.pathpkg\n\
         foreign module dep { fn double(value: i32) -> i32 }\n\
         pub fn main() -> i32 {\n\
             println(dep.double(21))\n\
             return 0\n\
         }\n",
    );
    assert!(generated.source.contains("extern \"C\""));

    let dir = tempfile::tempdir().expect("temp dir");
    let src = dir.path().join("src");
    let dep_src = dir.path().join("dep").join("src");
    std::fs::create_dir(&src).expect("create src");
    std::fs::create_dir_all(&dep_src).expect("create dep src");

    // Force the path dependency's rlib to be linked: a bare `extern "C"`
    // declaration is otherwise treated as an unused dependency by Cargo.
    let mut source = String::from(
        "extern crate dep as astra_dep;\n\
         #[used]\n\
         static __ASTRA_DEP_MARKER: fn() -> i32 = astra_dep::link_marker;\n",
    );
    source.push_str(&generated.source);
    std::fs::write(src.join("main.rs"), source).expect("write main.rs");
    let mut manifest = generated.manifest.clone();
    manifest.push_str("dep = { path = \"dep\" }\n");
    std::fs::write(dir.path().join("Cargo.toml"), manifest).expect("write Cargo.toml");

    std::fs::write(
        dir.path().join("dep").join("Cargo.toml"),
        "[package]\nname = \"dep\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .expect("write dep manifest");
    std::fs::write(
        dep_src.join("lib.rs"),
        "pub fn link_marker() -> i32 { 0 }\n\
         #[no_mangle]\npub extern \"C\" fn double(value: i32) -> i32 { value * 2 }\n",
    )
    .expect("write dep source");

    let build = Command::new("cargo")
        .args(["build", "--release", "--offline"])
        .current_dir(dir.path())
        .output()
        .expect("cargo should start");
    assert!(
        build.status.success(),
        "cargo build with a path dependency failed:\n{}",
        String::from_utf8_lossy(&build.stderr)
    );

    let binary = dir
        .path()
        .join("target")
        .join("release")
        .join(if cfg!(windows) {
            "pathpkg.exe"
        } else {
            "pathpkg"
        });
    let output = Command::new(&binary).output().expect("run binary");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "42\n");
    assert_eq!(output.status.code(), Some(0));
}
