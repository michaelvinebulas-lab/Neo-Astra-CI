# Changelog

All notable changes to Neo Astra are documented in this file.
The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added
- A Rust backend preview (`target: "rust"`) that emits a self-contained Rust
  binary, a generated `Cargo.toml`, and an `io` host module for stdin-backed
  programs. Large stress programs and an interactive stdin/stdout example are
  verified with `cargo build --release`.
- A `rust` rung for `astra doctor` (`--target rust`) with `ASTRA_RUSTC` override
  and `rustup` pin support.
- Preview Go, Lua, Ruby, and Java source backends with deterministic emitters,
  embedded host runtimes, stable rejection diagnostics, and compiler-API
  artifacts. Java output is verified with `javac`; Go/Lua/Ruby are structurally
  validated where their toolchains are not bundled.
- A WebAssembly managed target emitting WAT with a linear-memory allocator and
  mark-sweep GC, and a first-party machine-code backend with an SSA-like IR,
  verifier, and exact x86-64/aarch64 object bytes for the constant-return slice.

## [1.3.0] - 2026-11-30

### Added
- Conformance proofs and drivers for vision pillars `PV-06` through `PV-09`:
  polymorphic FFI, NoPM path/gateway-free flows, Nova parity, and explainability.
  All eight vision gates are now wired into `npm run verify`.

### Fixed
- FFI validation now checks the active build target in both `check` and `build`,
  refuses symlinked bridge/source escapes, validates ESM exports, and emits
  TypeScript declarations for ESM bridges.
- NoPM lockfiles hash both manifests, verify path-package bytes and cached
  content, enforce lifecycle/graph policy on `install --locked`, filter
  unselected targets before resolution, and use stable locale-independent sorts.
- LSP diagnostics are deduplicated, use standards-compliant URIs, and carry the
  hint text; `explain --mode` honors an explicit mode and reports conflicts.
- Stale build outputs are removed before writing generated artifacts.

## [1.2.0] - 2026-11-28

### Added
- A standalone browser playground in `Neo-Astra-Playground`: virtual project
  files, JSON/TOML manifests, edition/target/mode/policy controls, canonical
  lint, migration preview/apply, per-module JS/TS codegen, a sandboxed runner,
  and browser-safe NoPM resolution.
- A `canonical` JSON-RPC command in the shared compiler core, separate from
  `check` so existing response shapes stay stable.
- A portable `nopm` core module with no Node imports, exposed as
  `@neo-astra/nopm/core`.
- `conformance/vision/pv01-contract.ns`, a four-target proof of the one semantic
  contract, with frozen expected output and a runnable driver.

### Fixed
- The playground runner now calls the exported `main()` after importing a
  generated module, so programs actually produce stdout.
- Native and wasm targets are explicitly check-only in the browser playground.
- Seven unstable `Array.sort()` calls in the portable NoPM core now use
  `localeCompare` comparators.

## [1.1.2] - 2026-11-27

### Added
- Edition-`0.2` syntax `if let` / `while let`, desugared to `match` / `while`
  so all backends inherit existing pattern semantics.
- Edition-`0.2` ranges (`a..b`, `a..=b`) in `for` loops, plus index-position
  range slicing sugar (`target[start..end]` → `target.slice(start, end)`).
  Arrays and slices now have an infallible `slice(start, end)` method.
- Edition-`0.2` integer bitwise operators `& | ^ << >>`, with `|` in expression
  position disambiguated from error-set unions.
- Edition-`0.2` `char` type and single-scalar literals (`'a'`, `'\u{1F600}'`),
  with equality and literal patterns in all three backends.
- Edition-`0.2` immediate lambdas (`fn(x) => expr`), lowered to scoped blocks
  with inferred or annotated parameters and lexical captures.
- Complete edition-`0.2` numeric suffix table: `i8/i16/i32/i64/isize`,
  `u8/u16/u32/u64/usize`, and `f32/f64` on decimal, hex, binary, and exponent
  literals.
- Generic struct initializers infer type arguments from field values.
- Planning section for the `1.1.2` Phase 7 feature gaps: `if let`, ranges,
  bitwise operators, `char`, lambdas, and the complete suffix table.

### Fixed
- The v0.2 conformance corpus is fully green: canonical scope blocks no longer
  widen capabilities, and `Wrapper { value: 9 }` infers its type argument.

## [1.1.1] - 2026-11-26

### Fixed
- The packaging smoke fixture now uses a supported edition (`0.1`) so the
  release build's packaged `astra check` succeeds.

## [1.1.0] - 2026-11-24

### Added
- Language edition `0.2` syntax cleanup: `fail Type(...)`, postfix `?`,
  `::<...>` turbofish, canonical scope blocks, canonical aliases, and a
  deny-by-default canonical-syntax lint.
- Source-to-source migration core for edition `0.2`.

### Changed
- The formatter is edition-aware and emits canonical `0.2` spellings while
  preserving v0.1 spellings under edition `0.1`.

## [1.0.1] - 2026-11-22

### Added
- Native Rust CLI, NoPM package manager, toolchain resolution, and JS/TS build bridge.

### Fixed
- Packaged JS/TS builds now run when the package lives under a symlinked path,
  including macOS `/var/folders` temp directories.
- Native `astra` and `nopm` now report the workspace version instead of a
  hardcoded `1.0.0`, so `--version` and generated lockfiles follow the release
  bump.

## [1.0.0] - 2026-11-06

### Added
- Standalone distribution: `npm run package` compiles the `astra` CLI and the
  NoPM dispatch into one host-native executable with Bun bytecode, minified
  identifiers, no source maps, and no comments; ships the Rust compiler and
  Nova binaries with symbols stripped; and bundles the pinned native
  TypeScript compiler for `@script:ts`. The package runs without Node.js, npm,
  Cargo, or a source checkout. `nopm` is a small launcher for `astra nopm`, so
  the runtime is embedded once.
- Structured `TaskError` results at `join`: a child panic or cancellation that
  prevents a value raises `TaskError` in the joining task, while a child that
  returns `Result<T, E>` keeps that value. `task.canceled()` reports accepted
  cancellation without joining; a late cancellation is not recorded, a produced
  value wins, and a recorded panic wins at join. The scope applies the same rule
  to unjoined children (`Docs/spec-v0.1.md` 9.5).
- Pinned C toolchain downloads: official Zig 0.13.0 archives for Linux, macOS,
  and Windows on x64/arm64, with per-host URL, size, and SHA-256; verified
  download into the project cache; `zig cc` compilation and `zig ar` archives;
  a lockfile record; `--no-download`; and manual-install instructions on every
  refusal or failure. No elevation and no writes outside the project.
- JavaScript backend map indexing (`map[key]` panics on a missing key;
  `map[key] = value` inserts or replaces), `return`/`break`/`continue` through
  value-position expression blocks, and `abort` through the host termination
  primitive, each with success and failure tests.
- `@script:c` §5.1 foreign-frame root registration (`astra_gc_scope_enter` /
  `astra_gc_root` / `astra_gc_scope_exit`) at managed-argument boundaries.
- Normative left-to-right call-argument evaluation order (D27; spec §3.10). Other expression positions - binary operands, array elements, struct fields, map entries - are target-native and carry no portability guarantee; the system-mode side-effect rejection pass is specced and queued.
- Hybrid `NS6002` micro-pass: generic forwarding of managed element types into
  manual allocation is now rejected at instantiation sites.
- `@export_as("symbol", T = type)` instantiation exports (spec 11.5): the
  parser and formatter carry typed bindings, the checker gates them with
  `NS7010`-`NS7013`, and the C backend emits each listed instantiation as an
  externally visible function under exactly the author-chosen symbol (also
  prototyped in the module header).
- `CONC-001` concurrency model decided (2026-11-01): native `spawn` runs on an
  OS thread bound to its structured scope (eager inline fallback for Web/JS/Nova);
  blocked channel operations park and a runtime watchdog (5 s,
  `ASTRA_CHANNEL_DEADLOCK_TIMEOUT` in tests) turns a deadlock into a structured
  panic; native tasks get per-task heaps plus a thread-safe immortal heap;
  cancellation is cooperative at GC safepoints and channel operations. Spec
  9 updated; the implementation landed with structured `TaskError` results.
- Compiler API `ast` and `explain` (both were advertised and stubbed): `ast`
  returns the parsed surface tree, `explain` returns the least-privileged mode
  inference as structured evidence plus its human-readable rendering. Parse
  errors come back as failed responses, never JSON-RPC errors. Exposed to the
  browser playground through `astra-wasm` (which delegates to `process_json`).
- C emitter fuzz pass (HARD-001 A): `astra-codegen-c/tests/fuzz_emit.rs` proves
  that any input which parses, resolves, and type-checks cleanly also emits C
  without panicking (`BackendError` is a valid outcome; a panic is not).
- Structural fuzzing pass for the parser (pseudo-random inputs never panic).
- Structural fuzzing pass for the whole frontend (`fuzz_frontend.rs`): token
  soup and mutants of valid programs must never panic the parser, resolver,
  checker, or formatter; clean parses must survive `astra fmt` twice.
- Parser nesting limit (HARD-001): expression, type, or block nesting deeper
  than 64 levels is rejected with `NS2002` (and the rest of the input is
  skipped) instead of overflowing the stack and aborting the process.
- Block-vs-map disambiguation no longer re-parses (HARD-001): when the
  speculative parse of a `{` expression finds no map colon and no errors, it is
  reused as the block's first statement instead of restoring and re-parsing the
  whole subtree. The old backtracking doubled work per nesting level, so deeply
  nested blocks took exponential time (28 levels parsed for minutes).

### Changed
- The V1 tree no longer contains the private LSP stub or the direct Wasm/LLVM
  backend scaffolds. V1 machine code stays on the C toolchain; unsupported
  targets and foreign modules on the JS/TS backends reject explicitly with a
  stable diagnostic.
- Script translation units now include the runtime header so managed types are
  nameable from foreign bodies.
- C backend hoists side-effecting call arguments into temporaries to preserve
  left-to-right evaluation order regardless of the host C compiler.

### Fixed
- (none)
