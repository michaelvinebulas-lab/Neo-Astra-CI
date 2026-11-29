# 1.4 — Language surfaces plan

**Status:** Plan for `1.4.0`, the objective after the `1.3.0` pillar cycle.
**Scope:** Add new build targets and interop surfaces. Do not redefine the
language (that is `1.5.0`) or add `high` mode (that is `1.6.0`).
**Reference:** the shared sync protocol in [`../../WORKFLOW-1.4.md`](../../WORKFLOW-1.4.md).

The current support contract is JS/TS, C17, and native-via-C. Each surface below
follows the same shape as those targets: one typed-module path from the Rust
frontend, an explicit manifest target, an explicit mode/type boundary, a NoPM
adapter where packages exist, a conformance runner, and honest rejection where
a construct is not supported.

## 1. Cross-cutting checklist (applies to every surface)

Each language/task must satisfy these before it is called done:

- [ ] **Decision record.** Target id, supported modes, target/mode incompatibility
      diagnostics, supported subset, and explicit out-of-scope list.
- [ ] **Type boundary.** Table from Neo Astra types to host types (integers,
      `str`, `bytes`, arrays, maps, tuples, `Option`, `Result`, `Ptr`, `Task`,
      `Channel`, error sets) with ownership and mutability rules.
- [ ] **GC/ownership rule.** What happens when a managed value crosses the
      boundary; whether the host GC and Neo Astra GC ever share memory; exact
      root-registration or copy semantics.
- [ ] **Error/panic mapping.** `! E` effects, `fail`, `panic`, `abort`, and host
      exceptions/traps; no cross-boundary panic leakage.
- [ ] **Typed IR contract.** Compiler API exposes the target in `compile`/
      `compile_project`, returns source artifacts, and records target metadata.
- [ ] **Codegen crate.** Deterministic, tested emitter consuming `ModuleIr`
      only; no second parser.
- [ ] **Toolchain.** `astra doctor` resolution (pin → cache → PATH), offline
      behavior, environment override, version checks, no silent fallback.
- [ ] **Packages.** NoPM adapter for the host ecosystem, lockfile record,
      integrity, lifecycle scripts disabled, path/git/registry parity.
- [ ] **Conformance.** Shared cases that apply, target-specific cases, reject
      cases, and a gap ledger that fails if a gap starts passing.
- [ ] **CI and docs.** Tier-1 matrix, public support table, spec target matrix,
      CHANGELOG entry, and an example project.

Work one surface at a time. After each one is committed, merge `refs/heads/master`
into this branch and resolve shared-file conflicts by keeping both sides.

## 2. Rust — `LS-RUST-*`

First slice landed; evidence and the honest gap ledger are in
[`LanguageSurfaces-1.4-Rust.md`](LanguageSurfaces-1.4-Rust.md).

- [x] `LS-RUST-01` Decision record: `rust` target, modes `core`/`app`/`system`
      (web only through an explicit host bridge), Rust ABI vs `extern "C"`
      boundary, and the unsupported subset.
- [x] `LS-RUST-02` Type map: `i8..i64`/`u8..u64` → Rust integers, `usize/isize`,
      `str` → `String`, `bytes` → `Vec<u8>`, arrays → `Vec<T>`, maps →
      `astra_rt::OrderedMap` (insertion order), `Option`/`Result` → std types,
      structs/enums → Rust structs/enums. `Task`/`Channel` are gapped.
- [x] `LS-RUST-03` Ownership: Rust owns its allocations; `@memory(manual)` is
      rejected rather than silently reinterpreted; `Ptr<T>`/`Region` are
      rejected in this slice.
- [x] `LS-RUST-04` Compiler API: `target: "rust"` in `check`/`compile`,
      `rust-source` + `rust-manifest` artifacts, `NS8xxx` diagnostics.
- [x] `LS-RUST-05` `astra-codegen-rust`: deterministic `.rs` emission from the
      shared typed IR, embedded dependency-free runtime, generated `Cargo.toml`,
      unit and rustc-run tests.
- [ ] `LS-RUST-06` Toolchain: resolve `rustc`/`cargo`, honor `ASTRA_RUSTC`, pin
      versions in `astra doctor`, offline no-download path. (Tests call `rustc`
      directly; the doctor rung is still open.)
- [ ] `LS-RUST-07` Packages: verify the existing Cargo adapter covers path/git/
      crates.io packages for `rust` builds; add lockfile and integrity tests.
- [x] `LS-RUST-08` Interop: `foreign module` → `unsafe extern "C"` declarations
      and namespaced calls; `! E` → `Result<T, E>` with `Ok(expr?)` propagation;
      panic/abort mapping. `@script:rust` is deferred.
- [x] `LS-RUST-09` Conformance: 17 shared cases pass emit → rustc → run →
      `.expected`; 3 owned gaps (`channels`, `channel_messages`, `defer_order`)
      with a stale-gate ledger. Reject cases are unit-tested.
- [ ] `LS-RUST-10` Docs/release: spec target row, public README, example crate,
      CHANGELOG entry. (Evidence report landed; release docs still open.)

## 3. Go — `LS-GO-*`

- [ ] `LS-GO-01` Decision record: `go` target, modes `core`/`app`/`system`,
      goroutine/channel mapping and cancellation rules, unsupported subset.
- [ ] `LS-GO-02` Type map: fixed-width ints, `string`, `[]byte`, `[]T`, ordered
      map wrapper (Go maps are unordered), tuple struct, `Option`/`Result`
      structs, error interface ↔ `! E`, `Task`/`Channel` ↔ goroutines/channels.
- [ ] `LS-GO-03` Structured concurrency: one goroutine per spawned task,
      context cancellation at safepoints, channel backpressure and close
      semantics matching spec §9; document where Go's runtime differs.
- [ ] `LS-GO-04` Compiler API: `target: "go"`, `go-source` artifacts, diagnostics.
- [ ] `LS-GO-05` `astra-codegen-go`: `.go` files per module, deterministic
      imports and symbol names, generic instantiation, helper package.
- [ ] `LS-GO-06` Toolchain: resolve `go`, `GOFLAGS`, module mode, offline cache,
      pinned version in `doctor`.
- [ ] `LS-GO-07` Packages: new NoPM `go:` adapter (module proxy, `go.sum`
      checksums, pinned versions, lifecycle scripts off), lockfile and tests.
- [ ] `LS-GO-08` Interop: `foreign module` → Go packages and exported functions;
      panic ↔ recover translation; managed values copied, never shared with Go GC.
- [ ] `LS-GO-09` Conformance: shared cases plus goroutine/channel cases; reject
      cases for unsupported modes; gap ledger and CI runner.
- [ ] `LS-GO-10` Docs/release: spec row, README, example module, CHANGELOG.

## 4. Lua — `LS-LUA-*`

- [ ] `LS-LUA-01` Decision record: `lua` target and Lua version/JIT choice,
      modes `core`/`app`, system access only through explicit host functions,
      unsupported subset.
- [ ] `LS-LUA-02` Type map: integers/floats (document 64-bit precision limits),
      `str` → Lua string, `bytes` → userdata/string wrapper, arrays and maps →
      tables with insertion-order metadata, `Option`/`Result` → tagged tables,
      error effects → `error`/`pcall`.
- [ ] `LS-LUA-03` GC boundary: Lua GC and Neo GC never share objects; define
      copying and rooting rules for calls in both directions.
- [ ] `LS-LUA-04` Compiler API: `target: "lua"`, `lua-source` artifacts,
      diagnostics for unsupported types.
- [ ] `LS-LUA-05` `astra-codegen-lua`: `.lua` modules using `require`, local
      scopes, deterministic helper names, no second parser.
- [ ] `LS-LUA-06` Toolchain: resolve `lua`/`luajit`, version pin, offline mode.
- [ ] `LS-LUA-07` Packages: new NoPM `luarocks:` adapter with integrity,
      lockfile, lifecycle scripts off.
- [ ] `LS-LUA-08` Interop: `foreign module` → Lua modules; `pcall` error mapping;
      no raw pointer surface.
- [ ] `LS-LUA-09` Conformance: shared cases excluding unsupported numeric
      semantics, Lua-specific error cases, rejects, CI runner.
- [ ] `LS-LUA-10` Docs/release: spec row, README, example, CHANGELOG.

## 5. Ruby — `LS-RUBY-*`

- [ ] `LS-RUBY-01` Decision record: `ruby` target, modes `core`/`app`, GVL and
      thread/fiber mapping, unsupported subset.
- [ ] `LS-RUBY-02` Type map: `i32/i64` → Integer, `f32/f64` → Float, `str` →
      String (UTF-8), `bytes` → String binary or buffer class, arrays → Array,
      maps → Hash (insertion ordered), `Option`/`Result` → wrapper classes,
      `! E` → raise/rescue with typed error classes.
- [ ] `LS-RUBY-03` Concurrency: `spawn` → Fiber or Thread with explicit
      cancellation; document GVL limits; channels → Queue with matching close
      and backpressure behavior.
- [ ] `LS-RUBY-04` Compiler API: `target: "ruby"`, `ruby-source` artifacts,
      diagnostics.
- [ ] `LS-RUBY-05` `astra-codegen-ruby`: `.rb` files, module/class layout,
      deterministic names, helper module, tests.
- [ ] `LS-RUBY-06` Toolchain: resolve `ruby`, version pin, offline mode.
- [ ] `LS-RUBY-07` Packages: new NoPM `gem:` adapter (RubyGems metadata,
      checksums, lifecycle scripts off), lockfile and tests.
- [ ] `LS-RUBY-08` Interop: `foreign module` → required gems/native extensions;
      typed rescue mapping; managed values copied, never shared with Ruby GC.
- [ ] `LS-RUBY-09` Conformance: shared cases plus error/concurrency cases,
      rejects, gap ledger, CI runner.
- [ ] `LS-RUBY-10` Docs/release: spec row, README, example, CHANGELOG.

## 6. Java — `LS-JAVA-*`

- [ ] `LS-JAVA-01` Decision record: `java` target on JVM, modes `core`/`app`/
      `system` through explicit host APIs, unsupported subset. This closes the
      old "Java only with a JVM backend" deferral.
- [ ] `LS-JAVA-02` Type map: fixed-width ints, `String`, `byte[]`, arrays,
      ordered map class, tuples/records, `Option`/`Result` classes, `! E` →
      checked/unchecked exception classes, `Task`/`Channel` → executor/Flow.
- [ ] `LS-JAVA-03` JVM GC boundary: no shared managed references; copy or
      explicitly marshal values; document JNI/native boundary rules.
- [ ] `LS-JAVA-04` Compiler API: `target: "java"`, class/JAR artifacts,
      diagnostics.
- [ ] `LS-JAVA-05` `astra-codegen-java`: `.java` sources, stable package layout,
      records/enums, generic instantiation, helper runtime classes.
- [ ] `LS-JAVA-06` Toolchain: resolve `javac`/`java`, JDK version pin, module
      path/classpath handling, offline mode.
- [ ] `LS-JAVA-07` Packages: new NoPM `maven:` adapter (coordinates, checksums,
      repository pinning, lifecycle scripts off), lockfile and tests.
- [ ] `LS-JAVA-08` Interop: `foreign module` → JVM classes/JNI; exception ↔
      effect mapping; `@script:java` deferred until JNI boundary is proven.
- [ ] `LS-JAVA-09` Conformance: shared cases plus JVM-specific numeric/string
      cases, rejects, gap ledger, CI runner.
- [ ] `LS-JAVA-10` Docs/release: spec row, README, example JAR project,
      CHANGELOG.

## 7. WebAssembly as a managed target — `LS-WASM-*`

- [ ] `LS-WASM-01` Target ABI/runtime design: `wasm32-web` and `wasm32-wasi`,
      linear-memory layout, stack maps, indirect calls, memory growth, and
      host imports. Closes the old `WASM-001` deferral.
- [ ] `LS-WASM-02` Managed allocator in linear memory: bump/free-list design,
      block headers and shape tables; required for GC-001 Phase D.
- [ ] `LS-WASM-03` GC-001 Phase D: safepoints, roots, and mark-sweep inside
      Wasm; stress mode and conformance parity with native.
- [ ] `LS-WASM-04` C-to-Wasm path: compile generated C17 with a pinned
      `wasm32` toolchain (`clang`/Zig), link flags, WASI vs web imports.
- [ ] `LS-WASM-05` Frontend/typed IR: target selection, imports/exports,
      module linking, multiple memories/table policy, diagnostics.
- [ ] `LS-WASM-06` Host bindings: JS/web API surface, WASI stdio/fs policy,
      error and panic traps, no silent capability broadening.
- [ ] `LS-WASM-07` Packages/NoPM: Wasm-compatible package filtering and
      lockfile target variants.
- [ ] `LS-WASM-08` Conformance: shared corpus on both Wasm targets,
      target-specific cases, rejects, gap ledger, CI runner.
- [ ] `LS-WASM-09` Size/debugging: gzip budget, DWARF/source maps, deterministic
      builds, `astra doctor` wasm toolchain rung.
- [ ] `LS-WASM-10` Docs/release: spec target matrix, public README, examples,
      CHANGELOG.

## 8. First-party machine-code backend — `LS-MC-*`

- [ ] `LS-MC-01` Design record: internal SSA-like IR below typed HIR, verifier,
      explicit lowering passes, and the C backend as the reference oracle.
- [ ] `LS-MC-02` IR verifier and golden IR snapshots; every pass must be
      dumpable and reproducible (`astra ir` tooling).
- [ ] `LS-MC-03` Target descriptions for Tier-1 triples (x86_64 Windows/Linux,
      aarch64 macOS): calling conventions, register sets, legalization tables.
- [ ] `LS-MC-04` Instruction selection, scheduling, and register allocation
      with spill code; no LLVM dependency in the 1.4 release.
- [ ] `LS-MC-05` GC stack maps and safepoints generated by the backend;
      parity with the C backend's root/snapshot contract.
- [ ] `LS-MC-06` Object emission for COFF/ELF/Mach-O and linker invocation;
      staticlib/cdylib/library artifacts identical to the C backend contract.
- [ ] `LS-MC-07` Debug info and deterministic builds: line tables, symbol
      names, reproducible output for identical inputs.
- [ ] `LS-MC-08` Optimization pipeline with named levels and opt-in passes;
      `astra doctor` reports the selected pipeline.
- [ ] `LS-MC-09` Parity gate: diff stdout/diagnostics against the C backend
      on the full conformance corpus and fuzz suites for both emitters.
- [ ] `LS-MC-10` Migration plan: new backend opt-in first, Tier-1 green, then
      make it the default and keep C as fallback; removal is a later release.
- [ ] `LS-MC-11` Docs/release: architecture decision record, spec backend
      matrix, public README, CHANGELOG, rollback instructions.

## 9. Exit criteria for 1.4.0

- [ ] Every surface above has its decision record and its task list fully
      checked, with evidence committed.
- [ ] Every surface passes the shared conformance corpus subset it claims,
      with an empty or explicitly justified gap ledger.
- [ ] No target silently degrades: unsupported constructs fail with stable
      diagnostics.
- [ ] This branch has been merged from `master` after each surface and is
      ready for the final merge back.
