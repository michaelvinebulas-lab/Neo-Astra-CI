# Changelog

This file records notable changes to Neo Astra. Entries follow [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and releases use [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- Preview of the 1.4 Rust backend. `target: "rust"` generates a Rust binary without dependencies, along with a `Cargo.toml` and an `io` stdin host module. Stress programs have been verified with `cargo build --release`.
- `astra doctor --target rust` finds `rustc` through `ASTRA_RUSTC`, a rustup pin, or `PATH`. It does not download a toolchain.
- Preview source backends for Go, Lua, Ruby, and Java; a managed WebAssembly target; and an optional first-party machine-code backend.
- The Apache-2.0 license, a `NOTICE` file, and `CONTRIBUTORS.md`.
- Public project guides and starter files: `README.md`, `INSTALL.md`, `SECURITY.md`, `CONTRIBUTING.md`, `.github/CODEOWNERS`, and `examples/hello`.
- npm provenance and GitHub release artifact attestations.

### Changed

- After the `v1.0.0` tag, the public source mirror is append-only. Published tags and release assets cannot be changed.
- The source mirror removes comments from source files, including `.ns` examples.

### Work in progress

- The first phase of the native language server: a stdio LSP with diagnostics and formatting.

## [1.2.0] - 2026-11-28

### Added

- A standalone browser playground with virtual multi-file projects, JSON and TOML manifests, edition, target, mode, and integer controls, canonical linting, migration preview and apply, per-module JS/TS generation, a sandboxed runner, and browser-safe package resolution.
- A `canonical` JSON-RPC command and a portable `@neo-astra/nopm/core` module.

### Fixed

- Generated programs now call the exported `main()` when run in the playground.
- Native and wasm targets are now check-only in the browser.

## [1.1.2] - 2026-11-28

### Added

- Edition `0.2` support for `if let` and `while let`, ranges (`a..b`, `a..=b`) in loops and slices, integer bitwise operators, `char` and single-scalar literals, immediate lambdas, and the full integer and float suffix table. Edition `0.1` is unchanged.
- Array and slice support for `slice(start, end)` across the checker and all three backends.

### Fixed

- Matching a value inside `println` now infers the result type from the match arms instead of using the built-in’s opaque parameter type.

## [1.1.1] - 2026-11-26

### Fixed

- The packaging smoke-test fixture now uses a supported edition, so `astra check` succeeds on the packaged build.

## [1.1.0] - 2026-11-24

### Added

- Edition `0.2` syntax updates: `fail Type(...)`, postfix `?`, `::<...>` turbofish, canonical scope blocks and aliases, and a canonical-syntax lint that is disabled by default.
- The source-to-source migration core for edition `0.2`.

### Changed

- The formatter now follows the selected edition. It emits canonical `0.2` syntax for that edition and preserves `0.1` syntax for edition `0.1`.

## [1.0.1] - 2026-11-22

### Added

- Native Rust `astra` and `nopm` binaries replaced the Bun-compiled CLI and `nopm` launcher. The main commands—`check`, `fmt`, `ast`, `explain`, and `doctor`—along with C and native builds and NoPM path operations, run without Node.js, npm, Cargo, or a source checkout.
- JavaScript and TypeScript code generation now uses an isolated Node bridge that starts when needed. These are the only builds that require Node.js at runtime.
- Native toolchain resolution and verified pinned downloads with `--no-download`, plus a native NoPM store, lockfile, and registry adapters.
- Release archives now include the native compiler and Nova binaries, the pinned TypeScript compiler, and smoke tests for packages installed outside the repository.

### Fixed

- Packaged JS/TS builds now work when the package is installed under a symlinked path, including macOS temporary directories.
- Native `--version` output and generated lockfiles now use the workspace version instead of a hardcoded `1.0.0`.

## [1.0.0] - 2026-11-06

### Added

- The v0.1 language frontend, including a lexer, parser, AST, module resolver, capability and mode inference, type checker, error effects, and structured diagnostics.
- Four modes: `core`, `app`, `web`, and `system`, with least-privileged mode inference. `core` is stable, `app` is partial, and `web` and `system` are previews.
- C17, JavaScript ESM, and TypeScript ESM backends, including inline `@script:js`, `@script:ts`, `@script:c`, and `@script:cpp` blocks.
- The `astra` CLI with `check`, `fmt`, `build`, `doctor`, `ast`, and `explain`.
- The `nova` development runtime with `run`, `eval`, `watch`, `repl`, `test`, and `version`.
- NoPM package management with path, Git, npm, Cargo, PyPI, NuGet, OCI, and `sys:` sources.
- Pinned Zig 0.13.0 C toolchain downloads with size and SHA-256 checks, a project-local cache, and instructions for handling failures when `--no-download` is used.
- Standalone release archives for Windows x64, Linux x64, and macOS arm64, plus the `neo-astra` npm meta package and three platform packages.
- Structured `TaskError` results from `join`, `task.canceled()`, an error (`NS4019`) when a task handle is copied across task boundaries, and the system-mode evaluation-order rule (`NS5007`).
- Project-local `.astra/` and `.tools/` state. The tools do not require elevated permissions or write outside the project.

### Known limitations

- `app` mode is partial.
- `web` and `system` modes are previews.
- `high` mode is planned but not implemented.
- The language server, plugin host, Wasm execution backend, Web Worker code generation, and browser playground were not included in version 1.0.
- Inline scripts in languages other than JS, TS, C, and C++ are rejected rather than emulated.