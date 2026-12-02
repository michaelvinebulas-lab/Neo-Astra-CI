//! Native C build pipeline.
//!
//! The C emitter lives in `astra-codegen-c`; this module owns the CLI part:
//! project discovery, artifact writing, host-compiler invocation, linking, and
//! the TypeScript-compatible build report.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, ExitCode};

use astra_compiler_api::{
    API_VERSION, CompileRequest, FrontendCompiler, ProjectCompileRequest, ProjectSourceUnit,
    SourceUnit, StringModel,
};
use astra_core::mode::Mode;
use astra_manifest::TargetSection;

use crate::{ProjectManifests, ReportedDiagnostic, display_path, load_project};

#[derive(serde::Serialize)]
struct BuildReport {
    target: String,
    backend: String,
    entry: String,
    output: Option<String>,
    diagnostics: Vec<ReportedDiagnostic>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    metadata: BTreeMap<String, String>,
}

fn build_metadata(project: &ProjectManifests) -> BTreeMap<String, String> {
    let mut metadata = BTreeMap::new();
    metadata.insert(
        "integerPolicy".to_owned(),
        match project.integer_policy() {
            astra_compiler_api::IntegerPolicy::Wrapping => "wrapping".to_owned(),
            astra_compiler_api::IntegerPolicy::SafeChecked => "safe-checked".to_owned(),
            astra_compiler_api::IntegerPolicy::Arbitrary => "arbitrary".to_owned(),
        },
    );
    metadata.insert(
        "stringsModel".to_owned(),
        match project.string_model() {
            StringModel::Utf8 => "utf8".to_owned(),
            StringModel::Native => "native".to_owned(),
        },
    );
    metadata
}

#[derive(Default)]
struct BuildOptions {
    project: Option<String>,
    target: Option<String>,
    emit: Option<String>,
    json: bool,
    no_download: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GeneratedKind {
    Source,
    Header,
    Host,
    Script,
    /// A backend-generated package manifest (`Cargo.toml`), written to the root
    /// of the output directory rather than alongside the sources.
    Manifest,
}

struct GeneratedFile {
    filename: String,
    /// Bytes to write. Text backends hand over UTF-8; the machine-code backend
    /// hands over a decoded object file, which is not text.
    content: Vec<u8>,
    kind: GeneratedKind,
    is_entry: bool,
}

#[derive(Clone)]
struct HostCompiler {
    bin: String,
    args: Vec<String>,
    family: String,
}

fn target_arg(args: &[String]) -> Option<&str> {
    args.iter()
        .position(|arg| arg == "--target")
        .and_then(|index| args.get(index + 1))
        .map(String::as_str)
}

pub fn cmd_build(args: &[String]) -> ExitCode {
    let options = match parse_args(args) {
        Ok(options) => options,
        Err(diagnostic) => {
            return emit_failure(
                target_arg(args).unwrap_or("(default)"),
                &backend_for_target(target_arg(args)),
                "",
                *diagnostic,
                false,
            );
        }
    };

    match run_build(&options) {
        Ok(report) => {
            if options.json {
                print_report(&report);
            } else {
                print_diagnostics(&report.diagnostics);
                if let Some(output) = &report.output {
                    println!("built {} -> {}", report.target, output);
                }
            }
            if report
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.severity == "error")
            {
                ExitCode::FAILURE
            } else {
                ExitCode::SUCCESS
            }
        }
        Err(report) => {
            if options.json {
                print_report(&report);
            } else {
                print_diagnostics(&report.diagnostics);
            }
            ExitCode::FAILURE
        }
    }
}

fn parse_args(args: &[String]) -> Result<BuildOptions, Box<ReportedDiagnostic>> {
    let mut options = BuildOptions::default();
    let mut positional = Vec::new();
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        match arg.as_str() {
            "--" => {
                positional.extend(args[index + 1..].iter().cloned());
                break;
            }
            "--json" => {
                options.json = true;
                index += 1;
            }
            "--no-download" => {
                options.no_download = true;
                index += 1;
            }
            "--target" | "--emit" | "--compiler" => {
                let Some(value) = args.get(index + 1) else {
                    return Err(option_error(arg));
                };
                if value.starts_with('-') {
                    return Err(option_error(arg));
                }
                match arg.as_str() {
                    "--target" => options.target = Some(value.clone()),
                    "--emit" => options.emit = Some(value.clone()),
                    "--compiler" => {}
                    _ => unreachable!(),
                }
                index += 2;
            }
            other if other.starts_with('-') => return Err(option_error(other)),
            other => {
                positional.push(other.to_owned());
                index += 1;
            }
        }
    }
    if positional.len() > 1 {
        return Err(Box::new(diag(
            "NS9000",
            "Expected at most one project directory.",
            None,
        )));
    }
    options.project = positional.into_iter().next();
    Ok(options)
}

fn option_error(option: &str) -> Box<ReportedDiagnostic> {
    Box::new(diag(
        "NS9000",
        &format!("The {option} option requires a value."),
        None,
    ))
}

#[allow(clippy::result_large_err)]
fn run_build(options: &BuildOptions) -> Result<BuildReport, BuildReport> {
    let fatal = |diagnostic| fatal_report(options, diagnostic);
    let project_dir = options.project.clone().unwrap_or_else(|| ".".to_owned());
    let project =
        load_project(&project_dir).map_err(|error| fatal(crate::manifest_reported(&error)))?;
    let target_name = options
        .target
        .clone()
        .or_else(|| env::var("ASTRA_TARGET").ok())
        .or_else(|| match project.build.build.as_ref() {
            Some(build) => build.default_target.clone(),
            None => Some("native".to_owned()),
        })
        .filter(|target| !target.is_empty())
        .ok_or_else(|| {
            fatal(diag(
                "NS9011",
                "No build target was selected. Set --target, ASTRA_TARGET, or build.defaultTarget.",
                Some(&display_path(&project.core_path)),
            ))
        })?;

    // Targets the pipeline can drive are available without a declaration, the
    // way `c` and `native` always have been. Anything else must be declared in
    // the manifest, or it is a typo.
    if !project.build.targets.contains_key(&target_name) && !backend_is_supported(&target_name) {
        return Err(fatal(diag(
            "NS9011",
            &format!("Target '{target_name}' is not declared in the manifest."),
            Some(&display_path(&project.core_path)),
        )));
    }

    let target_config = project
        .build
        .targets
        .get(&target_name)
        .cloned()
        .unwrap_or_default();
    // A target's backend defaults to the target's own name, which is what every
    // target means by itself. `build_step_for` then rejects any target with no
    // native build path. Defaulting to `js` instead would build JavaScript for
    // a target that asked for something else and report success.
    let backend = target_config
        .backend
        .clone()
        .unwrap_or_else(|| target_name.clone());

    if backend == "js" || backend == "ts" {
        return run_js_ts_bridge(&project, &target_name, &backend, options);
    }
    let Some(build_step) = build_step_for(&backend) else {
        return Err(fatal(diag(
            "NS8001",
            &format!(
                "Target '{target_name}' uses backend '{backend}'; astra build drives 'c', 'native', 'rust', 'go', 'java', 'wasm', 'lua', 'ruby', 'js', and 'ts' backends."
            ),
            Some(&display_path(&project.core_path)),
        )));
    };

    let emit_value = options
        .emit
        .clone()
        .or_else(|| target_extra_string(&target_config, "emit"))
        .unwrap_or_else(|| "executable".to_owned());
    let emit_kind = match emit_value.as_str() {
        "executable" => "executable",
        "library" | "lib" | "staticlib" => "staticlib",
        "cdylib" => "cdylib",
        other => {
            return Err(fatal(diag(
                "NS9012",
                &format!(
                    "Unknown emit kind '{other}'. Use executable, staticlib, cdylib, or library."
                ),
                Some(&display_path(&project.core_path)),
            )));
        }
    };
    let library_mode = emit_kind != "executable";
    if library_mode && backend != "c" && backend != "native" {
        return Err(fatal(diag(
            "NS8001",
            &format!(
                "The '{backend}' backend supports emit kind 'executable' only; library emission is not wired up yet."
            ),
            Some(&display_path(&project.core_path)),
        )));
    }

    let entry_value = build_entry(&project).map_err(|diagnostic| fatal(*diagnostic))?;
    let entry_path = project.root.join(&entry_value);
    let entry_key = entry_path
        .strip_prefix(&project.root)
        .map(|path| path.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default();
    if entry_key.is_empty() || entry_key == ".." || entry_key.starts_with("../") {
        return Err(fatal(diag(
            "NS9013",
            "The configured entry point must be inside the project.",
            Some(&display_path(&entry_path.to_string_lossy())),
        )));
    }
    if !entry_path.to_string_lossy().to_lowercase().ends_with(".ns") {
        return Err(fatal(diag(
            "NS9013",
            "The configured entry point must be a .ns file.",
            Some(&display_path(&entry_path.to_string_lossy())),
        )));
    }
    if !entry_path.exists() {
        let message = match fs::read(&entry_path) {
            Ok(_) => "Unable to read the project entry.".to_owned(),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                format!(
                    "Unable to read the file: ENOENT: no such file or directory, open '{}'",
                    entry_path.to_string_lossy()
                )
            }
            Err(error) => format!("Unable to read the file: {error}"),
        };
        return Err(fatal(diag(
            "NS9008",
            &message,
            Some(&display_path(&entry_path.to_string_lossy())),
        )));
    }

    let ordered = crate::discover_project_modules(&project.root, &entry_key, &entry_path);
    let entry_text = ordered
        .iter()
        .find(|(key, _, _)| key == &entry_key)
        .map(|(_, _, text)| text.clone())
        .unwrap_or_default();

    let mode = target_config
        .mode
        .as_deref()
        .and_then(Mode::parse)
        .or_else(|| project.default_mode());
    if target_config.mode.is_some() && mode.is_none() {
        return Err(report_error(
            &target_name,
            &backend,
            &entry_key,
            diag(
                "NS9012",
                &format!(
                    "Unknown mode '{}' for target '{target_name}'.",
                    target_config.mode.as_deref().unwrap_or_default()
                ),
                Some(&display_path(&project.core_path)),
            ),
        ));
    }
    let integer_policy = project.integer_policy();
    let strings_model = project.string_model();
    let metadata = build_metadata(&project);

    let mut files = Vec::new();
    let mut diagnostics = Vec::new();
    if ordered.len() <= 1 && !library_mode {
        let request = CompileRequest {
            api_version: API_VERSION.to_owned(),
            source: SourceUnit {
                path: entry_key.clone(),
                text: entry_text.clone(),
            },
            target: compile_target_for(&backend),
            edition: project.edition(),
            mode,
            integer_policy,
            strings_model,
            ffi: project.ffi_value(),
        };
        let response = FrontendCompiler.compile(&request);
        diagnostics.extend(
            response
                .diagnostics
                .iter()
                .map(|diagnostic| compiler_diagnostic(diagnostic, &entry_path, &entry_text)),
        );
        for artifact in &response.artifacts {
            let Some(filename) = artifact
                .get("name")
                .or_else(|| artifact.get("filename"))
                .and_then(|value| value.as_str())
            else {
                continue;
            };
            // Artifacts carry either UTF-8 `content` or a `contentBase64`
            // payload. The machine-code backend uses the latter because an
            // object file is not text; anything that is neither is an artifact
            // this build cannot write.
            let content =
                if let Some(text) = artifact.get("content").and_then(|value| value.as_str()) {
                    text.as_bytes().to_vec()
                } else if let Some(text) = artifact
                    .get("contentBase64")
                    .and_then(|value| value.as_str())
                {
                    match base64_decode(text) {
                        Some(bytes) => bytes,
                        None => continue,
                    }
                } else {
                    continue;
                };
            let kind = match artifact.get("type").and_then(|value| value.as_str()) {
                // The C emitter's artifacts are distinguished by what they are
                // for. Every other codegen names its artifacts
                // `{backend}-source` and `{backend}-manifest`, so the suffix
                // carries the mapping and adding a target needs no change here.
                Some("c-host-shim") => GeneratedKind::Host,
                Some("c-script") => GeneratedKind::Script,
                Some(kind) if kind.ends_with("-source") => GeneratedKind::Source,
                Some(kind) if kind.ends_with("-manifest") => GeneratedKind::Manifest,
                // The machine-code backend emits a finished object rather than
                // source, but it is still the artifact the build reports as its
                // output, so it is classified with the sources.
                Some("machine-code") => GeneratedKind::Source,
                _ => continue,
            };
            files.push(GeneratedFile {
                filename: filename.to_owned(),
                content,
                kind,
                is_entry: kind == GeneratedKind::Source,
            });
        }
    } else {
        let request = ProjectCompileRequest {
            api_version: API_VERSION.to_owned(),
            sources: ordered
                .iter()
                .map(|(key, _, text)| ProjectSourceUnit {
                    key: key.clone(),
                    path: key.clone(),
                    text: text.clone(),
                })
                .collect(),
            target: compile_target_for(&backend),
            edition: project.edition(),
            mode,
            integer_policy,
            strings_model,
            library: library_mode,
            import_map: Default::default(),
        };
        let response = astra_compiler_api::compile_project(&request);
        diagnostics.extend(
            response
                .diagnostics
                .iter()
                .map(|diagnostic| compiler_diagnostic_unattributed(diagnostic, &entry_path)),
        );
        for module in &response.modules {
            files.push(GeneratedFile {
                filename: module.c_filename.clone(),
                content: module.c_source.clone().into_bytes(),
                kind: GeneratedKind::Source,
                is_entry: module.key == entry_key,
            });
            if !module.h_source.is_empty() {
                files.push(GeneratedFile {
                    filename: module.h_filename.clone(),
                    content: module.h_source.clone().into_bytes(),
                    kind: GeneratedKind::Header,
                    is_entry: false,
                });
            }
            for (filename, content) in &module.script_sources {
                files.push(GeneratedFile {
                    filename: filename.clone(),
                    content: content.clone().into_bytes(),
                    kind: GeneratedKind::Script,
                    is_entry: false,
                });
            }
        }
        if !response.host_shim.is_empty() {
            files.push(GeneratedFile {
                filename: "astra_host.c".to_owned(),
                content: response.host_shim.into_bytes(),
                kind: GeneratedKind::Host,
                is_entry: false,
            });
        }
    }

    if diagnostics
        .iter()
        .any(|diagnostic| diagnostic.severity == "error")
    {
        return Err(BuildReport {
            target: target_name,
            backend,
            entry: entry_key,
            output: None,
            diagnostics,
            metadata,
        });
    }

    let out_dir = output_dir(&project, &target_config, &target_name);
    if let Err(error) = fs::create_dir_all(&out_dir) {
        return Err(fatal(diag(
            "NS9014",
            &format!("Unable to create the output directory: {error}"),
            Some(&display_path(&out_dir.to_string_lossy())),
        )));
    }

    let mut c_sources = Vec::new();
    let mut scripts = Vec::new();
    let mut header_paths = Vec::new();
    // The artifact the build reports as its output. For the C backends this is
    // `main.c`; for the others it is the file their own toolchain consumes.
    let mut entry_artifact: Option<PathBuf> = None;
    let mut host_c_path: Option<PathBuf> = None;
    for file in &files {
        let relative = placement_for(&backend, file.kind, &file.filename);
        let path = out_dir.join(relative);
        if let Some(parent) = path.parent()
            && let Err(error) = fs::create_dir_all(parent)
        {
            return Err(fatal(diag(
                "NS9014",
                &format!("Unable to create generated output directories: {error}"),
                Some(&display_path(&out_dir.to_string_lossy())),
            )));
        }
        if let Err(error) = fs::write(&path, &file.content) {
            return Err(fatal(diag(
                "NS9014",
                &format!("Unable to write generated backend artifacts: {error}"),
                Some(&display_path(&path.to_string_lossy())),
            )));
        }
        match file.kind {
            GeneratedKind::Source => {
                c_sources.push(path.clone());
                if file.is_entry {
                    entry_artifact = Some(path);
                }
            }
            GeneratedKind::Host => host_c_path = Some(path),
            GeneratedKind::Script => scripts.push(path),
            GeneratedKind::Header => header_paths.push(path),
            GeneratedKind::Manifest => {}
        }
    }

    let output_path = if library_mode {
        build_library(
            &project,
            &target_config,
            &target_name,
            emit_kind,
            &out_dir,
            &c_sources,
            &scripts,
            &header_paths,
            host_c_path.as_deref(),
            !options.no_download,
        )
        .map_err(fatal)?
    } else {
        match build_step {
            BuildStep::HostC => {
                let Some(host_c) = host_c_path.as_ref() else {
                    return Err(fatal(diag(
                        "NS8002",
                        "Compiler did not produce the expected host shim for native compilation.",
                        Some(&display_path(&out_dir.to_string_lossy())),
                    )));
                };
                if entry_artifact.is_none() {
                    return Err(fatal(diag(
                        "NS8002",
                        "Compiler did not produce the expected C artifacts for native compilation.",
                        Some(&display_path(&out_dir.to_string_lossy())),
                    )));
                }
                let exe_name = if cfg!(windows) { "main.exe" } else { "main" };
                let exe_path = out_dir.join(exe_name);
                let build_data = serde_json::to_value(&project.build).unwrap_or_default();
                let toolchain_policy = astra_toolchain::policy::parse_toolchain_policy(Some(
                    &build_data,
                ))
                .map_err(|(code, message)| {
                    fatal(diag(
                        &code,
                        &message,
                        Some(&display_path(&project.core_path)),
                    ))
                })?;
                let astra_cc = env::var("ASTRA_CC").ok();
                let toolchain_root =
                    std::path::absolute(&project.root).unwrap_or_else(|_| project.root.clone());
                let compiler = resolve_host_compiler(
                    &toolchain_root,
                    &toolchain_policy,
                    astra_cc.as_deref(),
                    !options.no_download,
                )
                .map_err(|error| fatal(diag(&error.code, &error.message, None)))?;
                let mut args = vec![
                    "-std=c17".to_owned(),
                    "-Wall".to_owned(),
                    "-Wno-unused-variable".to_owned(),
                ];
                args.extend(cflags(&target_config));
                args.push("-o".to_owned());
                args.push(exe_path.to_string_lossy().to_string());
                for source in &c_sources {
                    args.push(source.to_string_lossy().to_string());
                }
                args.push(host_c.to_string_lossy().to_string());
                for script in &scripts {
                    args.push(script.to_string_lossy().to_string());
                }
                if scripts
                    .iter()
                    .any(|path| path.to_string_lossy().to_lowercase().ends_with(".cpp"))
                {
                    args.push("-lstdc++".to_owned());
                }
                run_compiler(&compiler, &args, &project.root).map_err(|error| {
                    fatal(diag(
                        "NS9015",
                        &format!("Native compilation failed with {}:\n{error}", compiler.bin),
                        Some(&display_path(&out_dir.to_string_lossy())),
                    ))
                })?;
                exe_path
            }
            BuildStep::Cargo => {
                build_rust_executable(&project, &out_dir, !options.no_download).map_err(fatal)?
            }
            BuildStep::Go => {
                build_go_executable(&project, &out_dir, entry_artifact.as_deref()).map_err(fatal)?
            }
            BuildStep::Java => {
                build_java_classes(&project, &out_dir, &c_sources, entry_artifact.as_deref())
                    .map_err(fatal)?
            }
            BuildStep::Wat => {
                build_wat_module(&project, &out_dir, entry_artifact.as_deref()).map_err(fatal)?
            }
            // The generated file is the artifact: `c` stops at translation
            // units, and the interpreted languages ship their source as-is.
            BuildStep::Emit => entry_artifact.unwrap_or_else(|| out_dir.clone()),
        }
    };

    Ok(BuildReport {
        target: target_name,
        backend,
        entry: entry_key,
        output: Some(display_path(&output_path.to_string_lossy())),
        diagnostics,
        metadata,
    })
}

#[allow(clippy::too_many_arguments)]
#[allow(clippy::result_large_err)]
fn build_library(
    project: &ProjectManifests,
    target_config: &TargetSection,
    target_name: &str,
    emit_kind: &str,
    out_dir: &Path,
    c_sources: &[PathBuf],
    scripts: &[PathBuf],
    header_paths: &[PathBuf],
    host_c_path: Option<&Path>,
    allow_download: bool,
) -> Result<PathBuf, ReportedDiagnostic> {
    let out_display = display_path(&out_dir.to_string_lossy());
    let Some(host_c) = host_c_path else {
        return Err(diag(
            "NS8002",
            "Compiler did not produce the expected host shim for library emission.",
            Some(&out_display),
        ));
    };
    if c_sources.is_empty() {
        return Err(diag(
            "NS8002",
            "Compiler did not produce the expected C artifacts for library emission.",
            Some(&out_display),
        ));
    }

    let build_data = serde_json::to_value(&project.build).unwrap_or_default();
    let policy = astra_toolchain::policy::parse_toolchain_policy(Some(&build_data)).map_err(
        |(code, message)| diag(&code, &message, Some(&display_path(&project.core_path))),
    )?;
    let astra_cc = env::var("ASTRA_CC").ok();
    let toolchain_root =
        std::path::absolute(&project.root).unwrap_or_else(|_| project.root.clone());
    let compiler = resolve_host_compiler(
        &toolchain_root,
        &policy,
        astra_cc.as_deref(),
        allow_download,
    )
    .map_err(|error| diag(&error.code, &error.message, None))?;

    let cflags = cflags(target_config);
    let obj_dir = out_dir.join("obj");
    fs::create_dir_all(&obj_dir).map_err(|error| {
        diag(
            "NS9014",
            &format!("Unable to create the object directory: {error}"),
            Some(&display_path(&obj_dir.to_string_lossy())),
        )
    })?;

    let is_cdylib = emit_kind == "cdylib";
    let pic = is_cdylib && !cfg!(windows) && compiler_flavor(&compiler, false) != "msvc";
    let mut objects = Vec::new();
    for source in c_sources.iter().chain(scripts.iter()) {
        let stem = source
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_else(|| "source".to_owned());
        let object = obj_dir.join(format!("{stem}.o"));
        compile_library_object(
            &compiler,
            source,
            &object,
            &cflags,
            pic,
            &project.root,
            out_dir,
        )?;
        objects.push(object);
    }

    let package_name = project
        .package_name()
        .unwrap_or_else(|| target_name.to_owned());
    let sanitized: String = package_name
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '_' | '.' | '-') {
                character
            } else {
                '_'
            }
        })
        .collect();
    let lib_stem = format!("lib{sanitized}");
    let has_cpp = scripts.iter().any(|path| is_cpp(path));

    if emit_kind == "staticlib" {
        let archive = out_dir.join(format!("{lib_stem}.a"));
        let mut failures = Vec::new();
        let mut built = false;
        for candidate in archiver_candidates(&compiler) {
            let _ = fs::remove_file(&archive);
            let mut args = candidate.prefix.clone();
            args.push("rcs".to_owned());
            args.push(archive.to_string_lossy().into_owned());
            args.extend(
                objects
                    .iter()
                    .map(|object| object.to_string_lossy().into_owned()),
            );
            match run_tool(&candidate.bin, &args, &project.root) {
                Ok(()) => {
                    built = true;
                    break;
                }
                Err(error) => failures.push(format!("{}: {error}", candidate.bin)),
            }
        }
        if !built {
            let _ = fs::remove_file(&archive);
            return Err(diag(
                "NS9102",
                &format!(
                    "No archiver (zig ar, ar, llvm-ar, or gcc-ar) could build a static library:\n{}",
                    failures.join("\n")
                ),
                Some(&out_display),
            ));
        }
        return Ok(archive);
    }

    let host_object = obj_dir.join("astra_host.o");
    compile_library_object(
        &compiler,
        host_c,
        &host_object,
        &cflags,
        pic,
        &project.root,
        out_dir,
    )?;
    let shared_ext = if cfg!(windows) { ".dll" } else { ".so" };
    let shared = out_dir.join(format!("{lib_stem}{shared_ext}"));
    let mut link_args = vec![
        "-shared".to_owned(),
        "-o".to_owned(),
        shared.to_string_lossy().into_owned(),
    ];
    link_args.extend(
        objects
            .iter()
            .map(|object| object.to_string_lossy().into_owned()),
    );
    link_args.push(host_object.to_string_lossy().into_owned());

    let flavor = compiler_flavor(&compiler, has_cpp);
    if flavor == "msvc" {
        let mut exports = Vec::new();
        for header in header_paths {
            for name in exported_symbols_from_header(header) {
                if !exports.contains(&name) {
                    exports.push(name);
                }
            }
        }
        if !exports.is_empty() {
            let def_path = out_dir.join(format!("{lib_stem}.def"));
            let mut def = String::from("EXPORTS\n");
            for name in exports {
                def.push_str(&name);
                def.push('\n');
            }
            if let Err(error) = fs::write(&def_path, def) {
                return Err(diag(
                    "NS9014",
                    &format!("Unable to write the module-definition file: {error}"),
                    Some(&out_display),
                ));
            }
            link_args.push(format!("-Wl,/DEF:{}", def_path.to_string_lossy()));
        }
        link_args.push(format!(
            "-Wl,/IMPLIB:{}",
            out_dir.join(format!("{lib_stem}.lib")).to_string_lossy()
        ));
    } else if cfg!(windows) {
        link_args.push("-Wl,--export-all-symbols".to_owned());
        link_args.push(format!(
            "-Wl,--out-implib,{}",
            out_dir.join(format!("{lib_stem}.dll.a")).to_string_lossy()
        ));
    }
    if has_cpp && flavor == "gnu" {
        link_args.push("-lstdc++".to_owned());
    }

    let mut args = invocation_args(&compiler, has_cpp);
    args.extend(link_args);
    run_tool(&compiler.bin, &args, &project.root).map_err(|error| {
        let label = compiler_label(&compiler, has_cpp);
        diag(
            "NS9015",
            &format!("Shared library link failed with {label}:\n{error}"),
            Some(&out_display),
        )
    })?;
    Ok(shared)
}

#[allow(clippy::result_large_err)]
fn compile_library_object(
    compiler: &HostCompiler,
    source: &Path,
    object: &Path,
    cflags: &[String],
    pic: bool,
    cwd: &Path,
    out_dir: &Path,
) -> Result<(), ReportedDiagnostic> {
    let cpp = is_cpp(source);
    let mut args = invocation_args(compiler, cpp);
    args.push(if cpp { "-std=c++17" } else { "-std=c17" }.to_owned());
    args.push("-Wall".to_owned());
    args.push("-Wno-unused-variable".to_owned());
    if pic {
        args.push("-fPIC".to_owned());
    }
    args.extend(cflags.iter().cloned());
    args.push("-c".to_owned());
    args.push("-o".to_owned());
    args.push(object.to_string_lossy().into_owned());
    args.push(source.to_string_lossy().into_owned());
    run_tool(&compiler.bin, &args, cwd).map_err(|error| {
        let name = source
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        diag(
            "NS9015",
            &format!(
                "Library object compilation failed with {} for {name}:\n{error}",
                compiler_label(compiler, cpp)
            ),
            Some(&display_path(&out_dir.to_string_lossy())),
        )
    })
}

fn is_cpp(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("cpp"))
}

fn invocation_args(compiler: &HostCompiler, cpp: bool) -> Vec<String> {
    let mut args = compiler.args.clone();
    if compiler.family == "zig" && cpp {
        for arg in &mut args {
            if arg == "cc" {
                *arg = "c++".to_owned();
            }
        }
    }
    args
}

fn compiler_label(compiler: &HostCompiler, cpp: bool) -> String {
    if compiler.family == "zig" {
        format!("{} {}", compiler.bin, if cpp { "c++" } else { "cc" })
    } else {
        compiler.bin.clone()
    }
}

struct Archiver {
    bin: String,
    prefix: Vec<String>,
}

fn archiver_candidates(compiler: &HostCompiler) -> Vec<Archiver> {
    let mut candidates = Vec::new();
    if compiler.family == "zig" {
        candidates.push(Archiver {
            bin: compiler.bin.clone(),
            prefix: vec!["ar".to_owned()],
        });
    } else if let Ok(output) = Command::new(&compiler.bin)
        .args(&compiler.args)
        .arg("-print-prog-name=ar")
        .output()
        && output.status.success()
    {
        let value = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        if !value.is_empty() {
            candidates.push(Archiver {
                bin: value,
                prefix: Vec::new(),
            });
        }
    }
    for name in ["llvm-ar", "gcc-ar", "ar"] {
        if !candidates.iter().any(|candidate| candidate.bin == name) {
            candidates.push(Archiver {
                bin: name.to_owned(),
                prefix: Vec::new(),
            });
        }
    }
    candidates
}

fn compiler_flavor(compiler: &HostCompiler, cpp: bool) -> &'static str {
    let mut command = Command::new(&compiler.bin);
    command
        .args(invocation_args(compiler, cpp))
        .arg("-dumpmachine");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    match command.output() {
        Ok(output)
            if output.status.success()
                && String::from_utf8_lossy(&output.stdout).contains("windows-msvc") =>
        {
            "msvc"
        }
        _ => "gnu",
    }
}

fn exported_symbols_from_header(header: &Path) -> Vec<String> {
    const MARKER: &str = "#define NS_ASTRA_EXPORTED_PROTOTYPES 1";
    let Ok(text) = fs::read_to_string(header) else {
        return Vec::new();
    };
    let Some(index) = text.find(MARKER) else {
        return Vec::new();
    };
    let mut names = Vec::new();
    for line in text[index + MARKER.len()..].lines() {
        let line = line.trim();
        if !line.ends_with(';') {
            continue;
        }
        let Some(paren) = line.find('(') else {
            continue;
        };
        let before = line[..paren].trim_end();
        let name = before
            .split(|character: char| !(character.is_ascii_alphanumeric() || character == '_'))
            .next_back()
            .unwrap_or("");
        if !name.is_empty() && !names.iter().any(|existing| existing == name) {
            names.push(name.to_owned());
        }
    }
    names
}

fn run_tool(bin: &str, args: &[String], cwd: &Path) -> Result<(), String> {
    let mut command = Command::new(bin);
    command.args(args).current_dir(cwd);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let output = command.output().map_err(|error| error.to_string())?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    Err(if stderr.trim().is_empty() {
        format!("exit {}", output.status)
    } else {
        stderr
    })
}

fn build_entry(project: &ProjectManifests) -> Result<String, Box<ReportedDiagnostic>> {
    let Some(nova) = project.build.nova.as_ref() else {
        return Ok("src/main.ns".to_owned());
    };
    nova.entry
        .clone()
        .filter(|entry| !entry.is_empty())
        .ok_or_else(|| {
            Box::new(diag(
                "NV0002",
                "The manifest does not declare nova.entry.",
                Some(&display_path(&project.core_path)),
            ))
        })
}

fn output_dir(project: &ProjectManifests, target: &TargetSection, target_name: &str) -> PathBuf {
    target
        .out_dir
        .as_ref()
        .or_else(|| {
            project
                .build
                .build
                .as_ref()
                .and_then(|build| build.out_dir.as_ref())
        })
        .map(|path| {
            // Keep outDir inside the project root: drop absolute prefixes and
            // `..` components from an untrusted manifest path.
            let mut relative = PathBuf::new();
            for component in Path::new(path).components() {
                match component {
                    Component::Normal(part) => relative.push(part),
                    Component::CurDir => {}
                    Component::ParentDir | Component::RootDir | Component::Prefix(_) => {}
                }
            }
            project.root.join(relative)
        })
        .unwrap_or_else(|| project.root.join("dist").join(target_name))
}

fn target_extra_string(target: &TargetSection, key: &str) -> Option<String> {
    target
        .extra
        .get(key)
        .and_then(|value| value.as_str())
        .map(str::to_owned)
}

fn cflags(target: &TargetSection) -> Vec<String> {
    let mut flags = Vec::new();
    if let Some(values) = target
        .extra
        .get("cflags")
        .and_then(|value| value.as_array())
    {
        for value in values {
            if let Some(flag) = value.as_str() {
                flags.push(flag.to_owned());
            }
        }
    }
    if let Some(value) = target
        .extra
        .get("optLevel")
        .or_else(|| target.extra.get("optimization"))
    {
        let value = value
            .as_str()
            .map(str::to_owned)
            .or_else(|| value.as_i64().map(|number| number.to_string()));
        if let Some(value) = value {
            let level = value.strip_prefix('-').unwrap_or(&value);
            let level = level.strip_prefix('O').unwrap_or(level);
            flags.push(format!("-O{level}"));
        }
    }
    if let Some(triple) = target
        .triple
        .clone()
        .or_else(|| target_extra_string(target, "targetTriple"))
    {
        flags.push(format!("--target={triple}"));
    }
    flags
}

fn compiler_diagnostic(
    diagnostic: &astra_core::diagnostic::Diagnostic,
    path: &Path,
    text: &str,
) -> ReportedDiagnostic {
    crate::core_diagnostic(diagnostic, &display_path(&path.to_string_lossy()), text)
        .with_snippet(text)
}

/// Multi-module responses carry a flat diagnostic list with no owning module,
/// so a span cannot be attributed. Report the diagnostic without a snippet
/// instead of rendering the entry file's text under an unrelated span.
fn compiler_diagnostic_unattributed(
    diagnostic: &astra_core::diagnostic::Diagnostic,
    path: &Path,
) -> ReportedDiagnostic {
    crate::core_diagnostic(diagnostic, &display_path(&path.to_string_lossy()), "")
}

fn diag(code: &str, message: &str, path: Option<&str>) -> ReportedDiagnostic {
    crate::reported_json(code, "error", message, None, path, None, None)
}

/// Decodes standard base64 with padding.
///
/// Returns `None` for malformed input, which callers treat as an artifact they
/// cannot write rather than as bytes they can only guess at.
fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let mut buffer = 0u32;
    let mut bits = 0u32;
    for byte in text.bytes() {
        // Whitespace is common in wrapped output; padding carries no bits.
        if byte.is_ascii_whitespace() || byte == b'=' {
            continue;
        }
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        buffer = (buffer << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
            buffer &= (1 << bits) - 1;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::base64_decode;

    #[test]
    fn decodes_standard_base64() {
        assert_eq!(base64_decode(""), Some(Vec::new()));
        assert_eq!(base64_decode("TQ=="), Some(b"M".to_vec()));
        assert_eq!(base64_decode("TWE="), Some(b"Ma".to_vec()));
        assert_eq!(base64_decode("TWFu"), Some(b"Man".to_vec()));
        assert_eq!(
            base64_decode("SGVsbG8sIFdvcmxkIQ=="),
            Some(b"Hello, World!".to_vec())
        );
    }

    #[test]
    fn tolerates_whitespace_and_rejects_garbage() {
        assert_eq!(base64_decode("TWFu\n"), Some(b"Man".to_vec()));
        assert_eq!(base64_decode("!!!!"), None);
    }
}

/// Target name the compiler API expects for a backend.
///
/// The typed frontend only accepts `c` for the C and native paths; every other
/// backend carries its own artifact set under its own name and must be
/// requested explicitly, otherwise a build would silently produce C.
fn compile_target_for(backend: &str) -> String {
    match backend {
        "c" | "native" => "c".to_owned(),
        other => other.to_owned(),
    }
}

/// What `astra build` runs over a backend's generated artifacts once they are
/// in the output directory.
#[derive(Clone, Copy, PartialEq, Eq)]
enum BuildStep {
    /// The generated file is the output; no toolchain runs. Covers `--target c`
    /// and the languages that are shipped as source rather than compiled.
    Emit,
    /// Link the translation units with the host C compiler.
    HostC,
    /// Build the emitted crate with cargo.
    Cargo,
    /// Build the emitted module with the Go toolchain.
    Go,
    /// Compile the emitted sources with javac.
    Java,
    /// Assemble the emitted text format with wat2wasm.
    Wat,
}

/// The build step a backend's `astra build` drives.
///
/// A backend absent from this list has no native build path and must be
/// rejected rather than defaulted into a step: falling through to another
/// backend's step builds the wrong language and reports success.
fn build_step_for(backend: &str) -> Option<BuildStep> {
    match backend {
        "c" | "lua" | "ruby" | "mc" | "mc-x86_64" | "mc-aarch64" | "native-mc" => {
            Some(BuildStep::Emit)
        }
        "native" => Some(BuildStep::HostC),
        "rust" => Some(BuildStep::Cargo),
        "go" => Some(BuildStep::Go),
        "java" => Some(BuildStep::Java),
        "wasm" | "wasm-web" | "wasm-wasi" | "wasm32-web" | "wasm32-wasi" => Some(BuildStep::Wat),
        // `js` and `ts` are routed to the bridge before this is consulted.
        _ => None,
    }
}

/// Whether `astra build` has any path for this backend: a native build step,
/// or the JS/TS bridge.
///
/// Used to decide whether a target needs declaring in the manifest before the
/// backend itself has been resolved.
fn backend_is_supported(backend: &str) -> bool {
    matches!(backend, "js" | "ts") || build_step_for(backend).is_some()
}

/// What `astra doctor` has to resolve for a backend.
///
/// Derived from [`build_step_for`] rather than restating the backend list, so
/// the two cannot drift: a backend `astra build` can drive is a backend
/// `astra doctor` reports on.
#[derive(Debug, Clone, Copy)]
pub(crate) enum DoctorProbe {
    /// The C compiler ladder, with its policy and download rungs.
    CCompiler,
    /// The local `rustc` ladder.
    Rust,
    /// A toolchain found by environment override, then `PATH`.
    Path {
        override_key: &'static str,
        binary: &'static str,
        version_args: &'static [&'static str],
        family: &'static str,
        install_hint: &'static str,
    },
    /// `astra build` invokes no external toolchain for this backend, so there
    /// is nothing for doctor to resolve.
    None,
}

/// The probe doctor runs for `target`, or `None` when the target is not
/// buildable at all.
pub(crate) fn doctor_probe_for(target: &str) -> Option<DoctorProbe> {
    // `js` and `ts` are routed to the bridge before `build_step_for` runs, but
    // the bridge still needs Node at build time.
    if target == "js" || target == "ts" {
        return Some(DoctorProbe::Path {
            override_key: "ASTRA_NODE",
            binary: "node",
            version_args: &["--version"],
            family: "Node.js",
            install_hint: "set ASTRA_NODE or install Node.js",
        });
    }
    match build_step_for(target)? {
        // Plain `--target c` emits translation units and runs nothing, but
        // `--emit staticlib|cdylib` compiles them, so it reports on the C
        // compiler the same way `native` does.
        BuildStep::Emit if target == "c" => Some(DoctorProbe::CCompiler),
        BuildStep::Emit => Some(DoctorProbe::None),
        BuildStep::HostC => Some(DoctorProbe::CCompiler),
        BuildStep::Cargo => Some(DoctorProbe::Rust),
        BuildStep::Go => Some(DoctorProbe::Path {
            override_key: "ASTRA_GO",
            binary: "go",
            version_args: &["version"],
            family: "Go",
            install_hint: "set ASTRA_GO or install Go from https://go.dev/dl/",
        }),
        BuildStep::Java => Some(DoctorProbe::Path {
            override_key: "ASTRA_JAVAC",
            binary: "javac",
            version_args: &["-version"],
            family: "JDK",
            install_hint: "set ASTRA_JAVAC or install a JDK",
        }),
        BuildStep::Wat => Some(DoctorProbe::Path {
            override_key: "ASTRA_WAT2WASM",
            binary: "wat2wasm",
            version_args: &["--version"],
            family: "wabt",
            install_hint: "set ASTRA_WAT2WASM or install wabt (https://github.com/WebAssembly/wabt)",
        }),
    }
}

/// Where a generated file lands relative to the output directory.
///
/// Cargo only treats `src/main.rs` as the binary root, and the Rust artifact
/// name is derived from the source path rather than the package name, so the
/// Rust source is placed explicitly instead of by its file name. Every other
/// backend accepts its artifacts under the names codegen already gave them.
fn placement_for(backend: &str, kind: GeneratedKind, filename: &str) -> PathBuf {
    if backend == "rust" {
        match kind {
            GeneratedKind::Source => PathBuf::from("src").join("main.rs"),
            GeneratedKind::Manifest => PathBuf::from("Cargo.toml"),
            _ => PathBuf::from(filename),
        }
    } else {
        PathBuf::from(filename)
    }
}

fn backend_for_target(target: Option<&str>) -> String {
    match target {
        Some("c") | Some("native") => "c".to_owned(),
        Some("ts") => "ts".to_owned(),
        Some("rust") => "rust".to_owned(),
        Some("go") => "go".to_owned(),
        Some("lua") => "lua".to_owned(),
        Some("ruby") => "ruby".to_owned(),
        Some("java") => "java".to_owned(),
        Some("wasm") | Some("wasm-web") | Some("wasm32-web") => "wasm".to_owned(),
        Some("wasm-wasi") | Some("wasm32-wasi") => "wasm".to_owned(),
        Some("mc") | Some("mc-x86_64") | Some("mc-aarch64") | Some("native-mc") => "mc".to_owned(),
        _ => "js".to_owned(),
    }
}

fn fatal_report(options: &BuildOptions, diagnostic: ReportedDiagnostic) -> BuildReport {
    BuildReport {
        target: options
            .target
            .clone()
            .unwrap_or_else(|| "(default)".to_owned()),
        backend: backend_for_target(options.target.as_deref()),
        entry: String::new(),
        output: None,
        diagnostics: vec![diagnostic],
        metadata: BTreeMap::new(),
    }
}

fn report_error(
    target: &str,
    backend: &str,
    entry: &str,
    diagnostic: ReportedDiagnostic,
) -> BuildReport {
    BuildReport {
        target: target.to_owned(),
        backend: backend.to_owned(),
        entry: entry.to_owned(),
        output: None,
        diagnostics: vec![diagnostic],
        metadata: BTreeMap::new(),
    }
}

fn emit_failure(
    target: &str,
    backend: &str,
    entry: &str,
    diagnostic: ReportedDiagnostic,
    json: bool,
) -> ExitCode {
    let report = report_error(target, backend, entry, diagnostic);
    if json {
        print_report(&report);
    } else {
        print_diagnostics(&report.diagnostics);
    }
    ExitCode::FAILURE
}

fn print_report(report: &BuildReport) {
    println!(
        "{}",
        serde_json::to_string_pretty(report).unwrap_or_default()
    );
}

fn print_diagnostics(diagnostics: &[ReportedDiagnostic]) {
    crate::print_diagnostics(diagnostics);
}

fn resolve_host_compiler(
    project_root: &Path,
    policy: &astra_toolchain::policy::ToolchainPolicy,
    env_cc: Option<&str>,
    allow_download: bool,
) -> Result<HostCompiler, astra_toolchain::doctor::ToolchainError> {
    let resolution = astra_toolchain::doctor::resolve_with_download(
        project_root,
        policy,
        env_cc,
        &astra_toolchain::doctor::SystemProbe,
        allow_download,
    )?;
    let (bin, args) = astra_toolchain::doctor::compiler_invocation(&resolution);
    Ok(HostCompiler {
        bin,
        args,
        family: resolution.family,
    })
}

fn run_compiler(compiler: &HostCompiler, args: &[String], cwd: &Path) -> Result<(), String> {
    let output = Command::new(&compiler.bin)
        .args(&compiler.args)
        .args(args)
        .current_dir(cwd)
        .output()
        .map_err(|error| error.to_string())?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    Err(if stderr.is_empty() {
        format!("exit {}", output.status)
    } else {
        stderr
    })
}

/// Reads `name` from the `[package]` section of a generated Cargo manifest.
///
/// The binary is named after the package, not after the source file, so the
/// manifest is the only reliable place to learn what `cargo` will produce.
fn cargo_package_name(manifest: &Path) -> Option<String> {
    let text = fs::read_to_string(manifest).ok()?;
    let mut in_package = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_package = line == "[package]";
            continue;
        }
        if !in_package {
            continue;
        }
        let mut parts = line.splitn(2, '=');
        let key = parts.next().unwrap_or_default().trim();
        let value = parts.next().unwrap_or_default().trim();
        if key == "name" && !value.is_empty() {
            return Some(value.trim_matches('"').to_owned());
        }
    }
    None
}

/// Builds the generated Cargo project with the resolved Rust toolchain and
/// returns the path to the binary it produced.
///
/// Rust is resolved through the same ladder `astra doctor --target rust` uses
/// (`ASTRA_RUSTC`, a pinned `rustup` toolchain, then `rustc` on PATH). There is
/// no download rung for Rust, so the offline path is the normal path.
fn build_rust_executable(
    project: &ProjectManifests,
    out_dir: &Path,
    allow_download: bool,
) -> Result<PathBuf, ReportedDiagnostic> {
    let manifest_path = out_dir.join("Cargo.toml");
    if !manifest_path.exists() {
        return Err(diag(
            "NS8002",
            "Compiler did not produce a Cargo manifest for Rust compilation.",
            Some(&display_path(&out_dir.to_string_lossy())),
        ));
    }
    let source_path = out_dir.join("src").join("main.rs");
    if !source_path.exists() {
        return Err(diag(
            "NS8002",
            "Compiler did not produce Rust source for Rust compilation.",
            Some(&display_path(&out_dir.to_string_lossy())),
        ));
    }

    let rustc_override = env::var("ASTRA_RUSTC").ok();
    let resolution = astra_toolchain::rust::doctor_rust(
        &astra_toolchain::doctor::SystemProbe,
        rustc_override.as_deref(),
        None,
    );
    if resolution.winner.is_none() {
        return Err(diag(
            "NS8006",
            resolution
                .error
                .as_deref()
                .unwrap_or("no usable rustc found; set ASTRA_RUSTC or install rustc"),
            Some(&display_path(&project.core_path)),
        ));
    }

    let cargo = env::var("ASTRA_CARGO")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| "cargo".to_owned());
    let mut command = Command::new(&cargo);
    command.args(["build", "--release"]).current_dir(out_dir);
    // Pin the target directory so an inherited CARGO_TARGET_DIR cannot move the
    // binary out from under the lookup below, and so a nested build never writes
    // into the workspace's own target directory.
    command.env("CARGO_TARGET_DIR", out_dir.join("target"));
    if !allow_download {
        command.arg("--offline");
    }
    let output = command.output().map_err(|error| {
        diag(
            "NS8006",
            &format!("Unable to run '{cargo}': {error}"),
            Some(&display_path(&out_dir.to_string_lossy())),
        )
    })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(diag(
            "NS9015",
            &format!("Rust compilation failed with {cargo}:\n{stderr}"),
            Some(&display_path(&out_dir.to_string_lossy())),
        ));
    }

    let package = cargo_package_name(&manifest_path).unwrap_or_else(|| "astra".to_owned());
    let binary = out_dir
        .join("target")
        .join("release")
        .join(if cfg!(windows) {
            format!("{package}.exe")
        } else {
            package
        });
    if !binary.exists() {
        return Err(diag(
            "NS8002",
            &format!(
                "'{cargo}' reported success but '{}' was not produced.",
                binary.display()
            ),
            Some(&display_path(&out_dir.to_string_lossy())),
        ));
    }
    Ok(binary)
}

/// Resolves a toolchain binary from an `ASTRA_*` override or `PATH`.
///
/// These toolchains have no download rung, so — like Rust — the offline path is
/// the normal path and a missing binary reports NS8006 naming the override that
/// would supply it.
fn resolve_toolchain_binary(
    override_key: &str,
    binary: &str,
    install_hint: &str,
    origin: &str,
) -> Result<String, ReportedDiagnostic> {
    let missing = || {
        diag(
            "NS8006",
            &format!("no usable {binary} found; {install_hint}"),
            Some(origin),
        )
    };
    if let Ok(value) = env::var(override_key)
        && !value.trim().is_empty()
    {
        return Ok(value.trim().to_owned());
    }
    find_on_path(binary).ok_or_else(missing)
}

/// Finds `binary` on `PATH`, accepting the forms a shell would accept.
///
/// A shim such as npm's `wat2wasm.cmd` is a valid resolution, but it is not
/// directly executable, so [`toolchain_command`] routes it through `cmd.exe`.
pub(crate) fn find_on_path(binary: &str) -> Option<String> {
    let extensions: &[&str] = if cfg!(windows) {
        &[".exe", ".cmd", ".bat"]
    } else {
        &[""]
    };
    if let Ok(path_var) = env::var("PATH") {
        for dir in env::split_paths(&path_var) {
            for extension in extensions {
                let candidate = dir.join(format!("{binary}{extension}"));
                if candidate.is_file() {
                    return Some(candidate.to_string_lossy().into_owned());
                }
            }
        }
    }
    None
}

/// Spawns a resolved toolchain binary.
///
/// `.cmd` and `.bat` shims are not executable on their own, so they go through
/// `cmd.exe` the way a shell would.
pub(crate) fn toolchain_command(binary: &str) -> Command {
    let lower = binary.to_ascii_lowercase();
    if lower.ends_with(".cmd") || lower.ends_with(".bat") {
        let mut command = Command::new("cmd");
        command.arg("/c").arg(binary);
        command
    } else {
        Command::new(binary)
    }
}

/// Builds the generated Go module with the Go toolchain and returns the path to
/// the binary it produced.
fn build_go_executable(
    project: &ProjectManifests,
    out_dir: &Path,
    entry: Option<&Path>,
) -> Result<PathBuf, ReportedDiagnostic> {
    let out_display = display_path(&out_dir.to_string_lossy());
    if !out_dir.join("go.mod").exists() {
        return Err(diag(
            "NS8002",
            "Compiler did not produce a go.mod for Go compilation.",
            Some(&out_display),
        ));
    }
    if entry.is_none_or(|path| !path.exists()) {
        return Err(diag(
            "NS8002",
            "Compiler did not produce Go source for Go compilation.",
            Some(&out_display),
        ));
    }
    let go = resolve_toolchain_binary(
        "ASTRA_GO",
        "go",
        "set ASTRA_GO or install Go from https://go.dev/dl/",
        &display_path(&project.core_path),
    )?;
    let binary = out_dir.join(if cfg!(windows) { "main.exe" } else { "main" });
    let output = toolchain_command(&go)
        .args(["build", "-o"])
        .arg(&binary)
        .arg(".")
        .current_dir(out_dir)
        .output()
        .map_err(|error| {
            diag(
                "NS8006",
                &format!("Unable to run '{go}': {error}"),
                Some(&out_display),
            )
        })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        return Err(diag(
            "NS9015",
            &format!("Go compilation failed with {go}:\n{stderr}{stdout}"),
            Some(&out_display),
        ));
    }
    if !binary.exists() {
        return Err(diag(
            "NS8002",
            &format!(
                "'{go}' reported success but '{}' was not produced.",
                binary.display()
            ),
            Some(&out_display),
        ));
    }
    Ok(binary)
}

/// Compiles the generated Java sources with `javac` and returns the class file
/// produced for the entry source.
fn build_java_classes(
    project: &ProjectManifests,
    out_dir: &Path,
    sources: &[PathBuf],
    entry: Option<&Path>,
) -> Result<PathBuf, ReportedDiagnostic> {
    let out_display = display_path(&out_dir.to_string_lossy());
    let Some(entry) = entry.filter(|path| path.exists()) else {
        return Err(diag(
            "NS8002",
            "Compiler did not produce Java source for Java compilation.",
            Some(&out_display),
        ));
    };
    let javac = resolve_toolchain_binary(
        "ASTRA_JAVAC",
        "javac",
        "set ASTRA_JAVAC or install a JDK",
        &display_path(&project.core_path),
    )?;
    // Compile only the sources this build wrote. Globbing the output directory
    // would also hand javac files left behind by an earlier build, which it
    // rejects as duplicate classes once the emitted class name changes.
    if sources.is_empty() {
        return Err(diag(
            "NS8002",
            "Compiler did not produce Java source for Java compilation.",
            Some(&out_display),
        ));
    }
    let mut args = Vec::new();
    for source in sources {
        args.push(source.to_string_lossy().to_string());
    }
    let output = toolchain_command(&javac)
        .args(&args)
        .current_dir(out_dir)
        .output()
        .map_err(|error| {
            diag(
                "NS8006",
                &format!("Unable to run '{javac}': {error}"),
                Some(&out_display),
            )
        })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(diag(
            "NS9015",
            &format!("Java compilation failed with {javac}:\n{stderr}"),
            Some(&out_display),
        ));
    }
    // `javac` writes each class beside its source, so the entry's class file is
    // the artifact the build reports.
    let class = entry.with_extension("class");
    if !class.exists() {
        return Err(diag(
            "NS8002",
            &format!(
                "'{javac}' reported success but '{}' was not produced.",
                class.display()
            ),
            Some(&out_display),
        ));
    }
    Ok(class)
}

/// Assembles the emitted text format into a WebAssembly module with
/// `wat2wasm` and returns the module it produced.
fn build_wat_module(
    project: &ProjectManifests,
    out_dir: &Path,
    entry: Option<&Path>,
) -> Result<PathBuf, ReportedDiagnostic> {
    let out_display = display_path(&out_dir.to_string_lossy());
    let Some(entry) = entry.filter(|path| path.exists()) else {
        return Err(diag(
            "NS8002",
            "Compiler did not produce WebAssembly text for wasm compilation.",
            Some(&out_display),
        ));
    };
    let wat2wasm = resolve_toolchain_binary(
        "ASTRA_WAT2WASM",
        "wat2wasm",
        "set ASTRA_WAT2WASM or install wabt (https://github.com/WebAssembly/wabt)",
        &display_path(&project.core_path),
    )?;
    let module = entry.with_extension("wasm");
    let output = toolchain_command(&wat2wasm)
        .arg(entry)
        .arg("-o")
        .arg(&module)
        .current_dir(out_dir)
        .output()
        .map_err(|error| {
            diag(
                "NS8006",
                &format!("Unable to run '{wat2wasm}': {error}"),
                Some(&out_display),
            )
        })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        return Err(diag(
            "NS9015",
            &format!("WebAssembly assembly failed with {wat2wasm}:\n{stderr}{stdout}"),
            Some(&out_display),
        ));
    }
    if !module.exists() {
        return Err(diag(
            "NS8002",
            &format!(
                "'{wat2wasm}' reported success but '{}' was not produced.",
                module.display()
            ),
            Some(&out_display),
        ));
    }
    Ok(module)
}

fn find_node_executable() -> Option<PathBuf> {
    if let Ok(path) = env::var("ASTRA_NODE")
        && !path.trim().is_empty()
    {
        let candidate = PathBuf::from(path.trim());
        if candidate.is_file() || candidate.exists() {
            return Some(candidate);
        }
    }

    if let Ok(path_var) = env::var("PATH") {
        for dir in env::split_paths(&path_var) {
            let candidate = dir.join(if cfg!(windows) { "node.exe" } else { "node" });
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    None
}

fn find_orchestrator_cli() -> Option<PathBuf> {
    // Packaged location: <package>/lib/cli/dist/index.js
    if let Ok(exe) = env::current_exe()
        && let Some(dir) = exe.parent()
    {
        for rel in [
            "lib/cli/dist/index.js",
            "bridge/cli/dist/index.js",
            "cli/dist/index.js",
        ] {
            let candidate = dir.join("..").join(rel);
            if candidate.is_file() {
                return Some(candidate);
            }
            let candidate = dir.join(rel);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    if let Ok(root) = env::var("ASTRA_REPO_ROOT") {
        let candidate = PathBuf::from(root)
            .join("orchestrator")
            .join("packages")
            .join("cli")
            .join("dist")
            .join("index.js");
        if candidate.is_file() {
            return Some(candidate);
        }
    }

    if let Ok(exe) = env::current_exe() {
        let mut cur = exe.parent();
        while let Some(dir) = cur {
            let candidate = dir
                .join("orchestrator")
                .join("packages")
                .join("cli")
                .join("dist")
                .join("index.js");
            if candidate.is_file() {
                return Some(candidate);
            }
            cur = dir.parent();
        }
    }

    if let Ok(cwd) = env::current_dir() {
        let mut cur = Some(cwd.as_path());
        while let Some(dir) = cur {
            let candidate = dir
                .join("orchestrator")
                .join("packages")
                .join("cli")
                .join("dist")
                .join("index.js");
            if candidate.is_file() {
                return Some(candidate);
            }
            cur = dir.parent();
        }
    }

    None
}

#[allow(clippy::result_large_err)]
fn run_js_ts_bridge(
    project: &crate::ProjectManifests,
    target_name: &str,
    backend: &str,
    options: &BuildOptions,
) -> Result<BuildReport, BuildReport> {
    let fatal = |diagnostic| fatal_report(options, diagnostic);

    let node_bin = match find_node_executable() {
        Some(bin) => bin,
        None => {
            return Err(fatal(diag(
                "NS9015",
                "Node.js runtime not found on PATH or ASTRA_NODE. Building for JS/TS targets requires Node.js.",
                Some(&display_path(&project.core_path)),
            )));
        }
    };

    let cli_js = match find_orchestrator_cli() {
        Some(script) => script,
        None => {
            return Err(fatal(diag(
                "NS9015",
                "Orchestrator CLI script (orchestrator/packages/cli/dist/index.js) not found for JS/TS build delegation.",
                Some(&display_path(&project.core_path)),
            )));
        }
    };

    let mut cmd = Command::new(&node_bin);
    cmd.arg(&cli_js).arg("build");

    let proj_dir_str = options.project.as_deref().unwrap_or(".");
    cmd.arg(proj_dir_str);

    cmd.arg("--target").arg(target_name);

    if let Some(emit) = &options.emit {
        cmd.arg("--emit").arg(emit);
    }
    if options.no_download {
        cmd.arg("--no-download");
    }

    cmd.arg("--json");

    if let Ok(cwd) = env::current_dir() {
        cmd.current_dir(&cwd);
    }

    // Point the bridge at the packaged compiler and pinned TypeScript compiler
    // when they sit next to this executable, so a clean install does not
    // depend on repo layout or environment overrides.
    if env::var("ASTRA_COMPILER_BIN").is_err()
        && let Ok(exe) = env::current_exe()
        && let Some(dir) = exe.parent()
    {
        for rel in [
            "../bin/astra-compiler",
            "bin/astra-compiler",
            "astra-compiler",
        ] {
            let candidate = dir.join(rel);
            let candidate = if cfg!(windows) {
                candidate.with_extension("exe")
            } else {
                candidate
            };
            if candidate.is_file() {
                cmd.env("ASTRA_COMPILER_BIN", &candidate);
                break;
            }
        }
    }
    if env::var("ASTRA_TSC_BIN").is_err()
        && let Ok(exe) = env::current_exe()
        && let Some(dir) = exe.parent()
    {
        for rel in ["../typescript/tsc", "typescript/tsc", "tsc"] {
            let candidate = dir.join(rel);
            let candidate = if cfg!(windows) {
                candidate.with_extension("exe")
            } else {
                candidate
            };
            if candidate.is_file() {
                cmd.env("ASTRA_TSC_BIN", &candidate);
                break;
            }
        }
    }

    let output = cmd.output().map_err(|err| {
        fatal(diag(
            "NS9015",
            &format!("Failed to execute JS/TS build bridge: {err}"),
            Some(&display_path(&project.core_path)),
        ))
    })?;

    let stdout_str = String::from_utf8_lossy(&output.stdout);
    if let Ok(report) = serde_json::from_str::<serde_json::Value>(&stdout_str) {
        let target = report
            .get("target")
            .and_then(|v| v.as_str())
            .unwrap_or(target_name)
            .to_owned();
        let backend_val = report
            .get("backend")
            .and_then(|v| v.as_str())
            .unwrap_or(backend)
            .to_owned();
        let entry = report
            .get("entry")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_owned();
        let out = report
            .get("output")
            .and_then(|v| v.as_str())
            .map(str::to_owned);
        let mut diags = Vec::new();
        if let Some(diag_array) = report.get("diagnostics").and_then(|v| v.as_array()) {
            for d in diag_array {
                if let Ok(rd) = serde_json::from_value::<ReportedDiagnostic>(d.clone()) {
                    diags.push(rd);
                }
            }
        }
        let build_report = BuildReport {
            target,
            backend: backend_val,
            entry,
            output: out,
            diagnostics: diags,
            metadata: build_metadata(project),
        };
        if output.status.success() {
            Ok(build_report)
        } else {
            Err(build_report)
        }
    } else {
        let stderr_str = String::from_utf8_lossy(&output.stderr);
        Err(fatal(diag(
            "NS9015",
            format!("JS/TS build bridge failed: {}\n{}", stdout_str, stderr_str).trim(),
            Some(&display_path(&project.core_path)),
        )))
    }
}
