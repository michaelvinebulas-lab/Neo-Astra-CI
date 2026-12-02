# Backend Capability Matrix and Gap Closure Report

**Status:** Design report, not normative.
**Date:** 2026-12-02
**Scope:** Compares the C (native) backend against every other backend and
language surface in the Neo Astra workspace, records what each one actually
lacks relative to the C backend, and lists the work required to close those
gaps. This document is the single source of truth for backend parity planning.
**Supersession note (2026-12-02):** the per-backend sections have been split
into two owned backlogs kept current by their owners — [`Backlog-C.md`](Backlog-C.md)
(the C backend owner; supersedes the C-specific sections and the C rows of the
gap ledger below) and [`Backlog-Rust.md`](Backlog-Rust.md) (the Rust backend
owner). This document remains the cross-backend view; when a backlog closes an
item here, the backlog wins.
**References:** `Docs/spec-v0.1.md` §16, `Docs/spec-v0.3.md`,
`Docs/Report/LanguageSurfaces-1.4.md`, `Docs/Report/LanguageSurfaces-1.4-Rust.md`,
`Docs/Report/LanguageSurfaces-1.4-MoreTargets.md`,
`Docs/Report/LanguageSurfaces-1.4-Wasm.md`,
`Docs/Report/LanguageSurfaces-1.4-MachineCode.md`,
`Docs/Report/LanguageSurfaces-1.4-GapTasks.md`,
`Docs/Report/LanguageSurfaces-1.4-Hardening.md`,
`Docs/roadmap.md`, `Docs/todo.md`, `Docs/error-code-ledger.md`.

## 1. Executive summary

Neo Astra currently ships three production-usable backends:

1. **C / native** — the reference backend. It is the only backend that
   supports manual memory, native FFI, OS-thread concurrency, and native
   library emission.
2. **JavaScript (ESM)** — the mature managed backend, used by the browser
   playground and the JS target.
3. **TypeScript (ESM)** — identical runtime story to JavaScript with type
   annotations retained.

Everything else is a **first-slice** surface:

- Rust, Go, Lua, Ruby, Java: isolated codegen crates that consume the shared
  typed IR and emit source + a manifest, with honest `NS8001`/`NS8021`
  rejection for unsupported constructs. They are reachable through the compiler
  API and `astra check --target`, but **not** through `astra build` for native
  linking.
- WebAssembly: WAT with a managed linear-memory allocator and mark-sweep GC,
  structurally validated only.
- Machine code: SSA IR + verifier + textual dumps, only constant-return
  functions emit real bytes.

The C backend is therefore the correctness oracle for "what Neo Astra can do."
Every other backend is measured against it. This report enumerates the gaps.

## 2. Backend inventory and maturity

| Backend | Status | Integrated into `astra build` | Emits runnable binary | Manual memory | Native FFI | Threads/tasks |
|---|---|---|---|---|---|---|
| C / native | Production | Yes | Yes (via gcc/clang) | Yes | Yes | Yes (OS threads) |
| JavaScript | Production | Yes | N/A (source) | No | No (inline JS only) | JS async only |
| TypeScript | Production | Yes | N/A (source) | No | No (inline TS only) | JS async only |
| Nova interpreter | Development | N/A | N/A | No | No | Interpreted tasks |
| Rust | First slice | No (source only) | Yes (rustc/cargo) | No | cgo-style extern C | No |
| Go | First slice | No (source only) | Yes (go, optional) | No | cgo scalars | Goroutines (documented) |
| Lua | First slice | No (source only) | Optional (luac) | No | `require` namespaces | No |
| Ruby | First slice | No (source only) | Optional (ruby) | No | raising stub only | No |
| Java | First slice | No (source only) | Yes (javac) | No | `native` declarations | No |
| WebAssembly | First slice | No | No (no wasm toolchain) | No | wasm-import | No |
| Machine code | First slice | No | No | No | No | No |

Maturity levels:

- **Production** — used by real projects, covered by full conformance and CI.
- **First slice** — honest subset, stable rejection codes, unit tests, but not
  wired into the CLI build path and not used for shipping.
- **Development** — Nova only; not a build target.

## 3. The C backend as the reference

The C backend is the only backend that implements the full language contract
from `spec-v0.1.md` §16.2. Concretely it provides:

- **Memory model:** managed GC (mark-sweep, stress mode, boundary pinning,
  per-task heaps, precise root frames), manual memory (`Memory.alloc`/`free`,
  `Ptr<T>` read/write, `Region` arenas), and `defer` for scoped cleanup.
- **Concurrency:** one OS thread per `spawn`, parked channel operations with a
  deadlock watchdog, cooperative cancellation, structured `TaskError` at join,
  per-task heaps.
- **Interop:** `foreign module` declarations, inline `@script:c` and
  `@script:cpp` with typed boundary validation, `@export_as` for author-named
  generic instantiations, native libraries (staticlib/cdylib), and C ABI
  exports.
- **Generics:** monomorphization per call site, including author-named
  instantiations.
- **Packages:** multi-module linking, package resolution, source-qualified
  package IDs.
- **Targets:** native executable, static library, shared library.
- **Diagnostics:** full `NS4xxx`/`NS5xxx`/`NS6xxx`/`NS7xxx`/`NS8xxx` coverage.

Its remaining gaps (still rejected at runtime or compile time) are:

- `NS8017` — calling certain callees unsupported by the C backend first slice.
- `NS8019` — imports not supported by the C backend first slice (historical;
  multi-module linking now covers most cases, but the code remains reserved).
- `NS8020` — undeclared enum, argument-less enum variant, or missing struct
  field in C member access.
- `NS8021` — `for`-loop iteration limited to arrays, maps, and bytes.
- `NS8022` — fixed-size arrays not supported.
- `NS8024` — printing certain value types not supported.
- `NS8025` — tuple type unavailable for some tuple expressions.
- `NS8099` — `Never` as a stored type cannot be emitted.
- Web Workers code generation (staged).
- Machine-code backend (staged; C goes through gcc/clang/MSVC).
- Wasm execution (staged).

## 4. Backend-by-backend gap analysis

### 4.1 JavaScript / TypeScript

**What they have.** Readable ESM/TS output, recoverable failures, `?`
propagation, checked integer methods, tasks, linked multi-module projects,
source maps, and the `@export_as` ABI surface. Inline `@script:js` and
`@script:ts` with boundary validation.

**What they lack versus C.**

1. Manual memory and regions. `@memory(manual)` and `Memory.alloc` are rejected
   with `NS8003`. There is no `Ptr<T>` and no `Region` in JS output.
2. Raw pointers and unchecked access (`ptr.read`/`ptr.write`).
3. Native FFI and static/shared libraries. No `foreign module` to a C symbol;
   only inline scripts.
4. OS-thread tasks. Tasks exist but are cooperative/async, not OS threads with
   per-task heaps and a deadlock watchdog.
5. `@export_as` for C ABI. The JS/TS surface is ESM, not a C library.
6. Web Workers code generation is staged, so the concurrency model cannot yet
   target workers.
7. No `defer` with manual cleanup semantics (no manual resources to clean up).

**Effort to close.** High for (1)–(3) because they require a native runtime;
medium for (4) once Web Workers land. Items (1) and (2) are intentionally
rejected by design, not bugs.

### 4.2 Nova (interpreter)

**What it has.** Typed HIR tree-walking interpreter, project loading and
linking, `run`/`eval`/`watch`/`repl`/`test`, inferred or explicit modes, JSON
reports.

**What it lacks versus C.**

1. Manual memory (`NV0001`). The first Nova engine does not implement manual
   allocation or `Ptr<T>`.
2. Production-target scripts (`NV0008`). Inline `@script:*` blocks require a
   production target.
3. Some runtime features and host adapters (`NV0003`).
4. It is not a build target and cannot produce a shipping artifact.

**Effort to close.** Manual memory in an interpreter is a large project (root
tracking, GC interaction). Scripts are gated by design.

### 4.3 Rust

**What it has.** Fixed-width integers, `str`→`String`, `bytes`→`Vec<u8>`,
arrays, insertion-ordered maps, tuples, `Option`/`Result`, structs/enums,
`foreign module`→`unsafe extern "C"`, error effects→`Result`, panic/abort
mapping, dependency-free output with a generated `Cargo.toml`, real `rustc` and
`cargo build --release` tests, toolchain resolution, and a Cargo adapter.

**What it lacks versus C.**

1. Cross-module imports.
2. Inline `@script:*` of any language.
3. `Task`/`Channel` and structured concurrency.
4. `Ptr<T>`/`Region`/manual memory (rejected by design; Rust owns allocations).
5. Multi-error effects.
6. Function types and function-pointer calls.
7. `defer`.
8. `spawn`.
9. `fail` (the `0.2` construct).
10. Safe-checked and arbitrary integer policies (only `wrapping`).
11. Conformance gaps: `channels`, `channel_messages`, `defer_order`.
12. `@export_as` and generic instantiation exports.
13. `@script:rust` (deferred).
14. Not wired into `astra build` for native linking.

**Effort to close.** Medium-to-high. The biggest items are concurrency and
manual memory; manual memory is intentionally out of scope for Rust because
Rust owns its allocations, so the gap is a design decision, not a missing
implementation.

### 4.4 Go

**What it has.** Fixed-width ints, `string`, `[]byte`, `[]T`, ordered-map
wrapper, tuple structs, `Option`/`Result`, foreign modules via cgo (scalar C
types only), panic/recover, goroutine/channel lowering (documented), `str`
iteration and constructor/variant patterns, and emitted Go that compiles with
`go build`.

**What it lacks versus C.**

1. ~~Fallible calls are rejected entirely~~ **Closed:** `expr!` / `expr?` hoists
   the call into statements that destructure the `(value, error)` pair and
   return early, so `?` propagation is emitted. An unpropagated effect call is
   still rejected with `NS8021`, because it cannot be a Go single value.
2. Non-literal patterns: constructor/variant patterns now lower, but tuple
   patterns are still rejected (`NS8021`).
3. Map iteration is still rejected (`NS8021`): Go's native map is hash-ordered,
   so insertion order requires an ordered-map representation (still open).
4. Only tuple arities 2 and 3 have helpers.
5. `export` and `@export_as` are rejected.
6. Cross-module imports are unsupported.
7. Generic instantiations are unsupported.
8. cgo is limited to scalar C types: no `str`, `bytes`, arrays, maps, tuples,
   nominal types, unit parameters, or error effects.
9. No manual memory (Go owns allocations).
10. No `Task`/`Channel` runtime in the emitted Go (goroutine lowering is
    documented, not executed).
11. No `defer_order` conformance.
12. NoPM `go:` adapter and goroutine/channel lowering are follow-up work.
13. Not wired into `astra build`.

**Effort to close.** Medium. The insertion-ordered map representation is now the
biggest blocker, followed by cross-module imports and cgo widening.

### 4.5 Lua

**What it has.** Tagged `Option`/`Result`, ordered maps, arrays as tables,
`match` lowering to `if`/`elseif` IIFE chains, foreign modules as `require`
namespaces with `pcall` error helpers, statement-position control flow, pattern
guards, map iteration, name hygiene, nil map values, width-aware arithmetic.

**What it lacks versus C.**

1. No manual memory or `Ptr<T>` (Lua GC never shares objects with Neo Astra
   GC; copying/rooting rules are defined but manual allocation is not emitted).
2. No `Task`/`Channel` runtime.
3. No `@export_as` or native library emission.
4. No `defer` lowering.
5. No function types/pointers.
6. No `foreign module` to native C libraries — only `require` namespaces.
7. `luarocks:` adapter is follow-up work.
8. Lua/LuaJIT toolchain not installed in the repo; verification is structural
   (`luac -p`) plus optional execution.

**Effort to close.** Medium. The dominant cost is defining the GC boundary and
rooting rules, which are already specified but not implemented.

### 4.6 Ruby

**What it has.** `AstraRT` wrappers, struct classes, enum modules,
`case`/`when` match, ordered hashes, foreign modules (raising stub rejected
rather than silently changed), signed wrapping, truncating division,
byte-length strings, name hygiene, inference-only type rejection, wildcard-order
checks, nominal error classes, and `ruby -c`/interpreter checks.

**What it lacks versus C.**

1. No manual memory.
2. No `Task`/`Channel` (Fiber/Thread lowering is follow-up work).
3. No native FFI beyond a raising stub for foreign modules.
4. No `@export_as` or gem emission.
5. No `defer`.
6. No function types/pointers.
7. `gem:` adapter is follow-up work.
8. No native library emission.

**Effort to close.** Medium-to-high, dominated by the FFI and concurrency
story.

### 4.7 Java

**What it has.** Java 21 source into one public final class with an embedded
runtime (`AstraList`, `AstraMap`, `AstraOption`, `AstraResult`), nested struct
classes, enum payload classes, switch-expression match, `native` declarations
for foreign modules, and a Java `main` wrapper. `javac` compile checks produce
class files.

**What it lacks versus C.**

1. No manual memory.
2. No `Task`/`Channel` runtime.
3. No `@export_as` or JNI marshalling (follow-up work).
4. No `defer`.
5. No function types/pointers.
6. No native library emission (no JNI shared library).
7. `maven:` adapter is follow-up work.
8. No Web Worker or threading model beyond the JVM's own.

**Effort to close.** Medium-to-high, dominated by JNI marshalling and
concurrency.

### 4.8 WebAssembly

**What it has.** WAT with a managed linear-memory allocator and mark-sweep GC,
structurally validated. Type maps and GC/ownership rules are specified.

**What it lacks versus C.**

1. No `.wasm` binary (no wasm toolchain in the repo; WAT is not compiled).
2. No manual memory or `Ptr<T>` in Wasm linear memory.
3. No FFI to native libraries (`wasm-import` is the only interop type).
4. No threads/tasks (Web Workers codegen is staged).
5. No `@export_as` C ABI.
6. No register allocation or object-file formats (that belongs to the machine
   code backend).
7. Not integrated into `astra build`.

**Effort to close.** High. The first real milestone is a working wasm
toolchain in CI plus a `.wasm` binary that runs in a browser and Node.

### 4.9 Machine code

**What it has.** SSA IR, verifier, target descriptions, textual dumps, and
exact machine-code bytes for constant-return functions. Unit tests pass.

**What it lacks versus C.**

1. Full parity with the C backend (essentially everything beyond constants).
2. Register allocation.
3. GC stack maps.
4. Object-file formats (ELF/Mach-O/PE).
5. Linking and loading.
6. All language features beyond constant-return functions.

**Effort to close.** Very high. This is a multi-year project and should not be
on the critical path for 1.7/1.8.

## 5. Cross-cutting gaps (affect all backends)

1. **CLI integration.** `astra build` only compiles `c`/`js`/`ts`. Rust, Go,
   Lua, Ruby, Java, Wasm, and machine code emit source via the compiler API but
   are not built or run by the CLI. Each backend needs a `build` path that
   invokes its toolchain, produces an artifact, and records it in the build
   report.
2. **Toolchain resolution.** Only Rust has full `astra doctor` resolution
   (`ASTRA_RUSTC` → rustup pin → PATH). Go/Lua/Ruby/Java/Wasm need the same
   treatment, including offline behavior and version checks.
3. **NoPM adapters.** `go:` is documented but follow-up; `luarocks:`, `gem:`,
   `maven:`, and `cargo:` (partially) are follow-ups. No lockfile parity tests.
4. **Conformance runners.** Rust has a runner; Go has an optional one; Lua/Ruby
   have optional checks. No shared runner exists for all 1.4 surfaces, so gap
   ledgers can rot.
5. **Shared-file conflicts.** `LanguageSurfaces-1.4.md` requires merging
   `master` after each surface; shared files (`compiler-client`, CLI) accumulate
   conflicts.
6. **Manual memory.** Only C supports it. Rust/Go/Lua/Ruby/Java/Wasm all reject
   it. This is a design decision for memory-safe targets, but it must be
   documented as intentional, not a gap.
7. **Error effects.** C, Rust, and Go lower `! E` effects fully (Go via
   `expr!` / `expr?` destructuring of a `(value, error)` pair). Lua/Ruby/Java
   lower them partially or via tagged wrappers.
8. **`@export_as` and C ABI.** Only C has a stable C ABI export story. Rust
   has `extern "C"` foreign calls but no `@export_as`. Others have none.
9. **Web Workers.** Staged for all targets.
10. **Machine-code backend.** Staged; C remains the only native path.

## 6. Prioritized list of things to add

### P0 — unblock shipping (do first)

1. Wire Rust and Go into `astra build` with toolchain resolution and a
   `build` report entry. These are the two most complete surfaces and the
   highest-value additions.
2. Add `astra doctor --target rust|go` resolution and offline behavior, matching
   the Rust implementation pattern.
3. Add a shared conformance runner for all 1.4 surfaces so gap ledgers cannot
   rot. Reuse the Rust runner as the template.
4. ~~Fix Go's fallible-call lowering~~ **Done** (`04f7484`): `expr!` / `expr?`
   hoists the `(value, error)` destructure and returns early, with a real
   `go build` + stdin round-trip test.
5. Fix Go's insertion-ordered map representation so map iteration works. This
   is now the largest Go blocker.
6. Add `NS8030`/`NS8031` and other gap codes to the ledger as they are
   consumed (already in `plannedCodes`).

### P1 — close the managed-subset gaps

7. Rust: implement `Task`/`Channel`, `defer`, `spawn`, `fail`, function types,
   function-pointer calls, multi-error effects, `@export_as`, and
   safe-checked/arbitrary integer policies.
8. Rust: implement cross-module imports.
9. Rust: implement `@script:rust`.
10. Go: implement cross-module imports, generic instantiations, and
    `export`/`@export_as`.
11. Go: widen cgo to non-scalar C types (`str`, `bytes`, arrays, maps,
    tuples, nominal types) or reject them with stable codes.
12. Lua: implement `Task`/`Channel`, `defer`, function types, and the `luarocks:`
    adapter.
13. Ruby: implement FFI (beyond the raising stub), Fiber/Thread lowering, and
    the `gem:` adapter.
14. Java: implement JNI marshalling, `Task`/`Channel`, and the `maven:` adapter.
15. All: add `@export_as` C ABI exports where the target supports them.

### P2 — widen target coverage

16. Add Lua, Ruby, and Java to `astra build` with toolchain resolution.
17. Add Web Workers code generation (JS/TS first, then other targets).
18. Add Wasm toolchain to CI and produce real `.wasm` binaries.
19. Add Wasm `wasm-import` interop tests.
20. Add machine-code backend: register allocation, GC stack maps, object-file
    formats (ELF/Mach-O/PE), and linking.

### P3 — parity and polish

21. Add source maps to Rust/Go/Lua/Ruby/Java output.
22. Add `astra doctor` for every target.
23. Add example projects for each target (Rust already has
    `examples/rust-interactive/`).
24. Add NoPM adapters for `luarocks:`, `gem:`, `maven:`, and complete the
    `go:` adapter.
25. Add lockfile parity tests for all 1.4 surfaces.
26. Add `@script:python` (planned for 1.7) and `@script:wasm`, `@script:java`.
27. Add C++ and ASM targets (planned for 1.7).

### P4 — optional / long-term

28. Machine-code backend full parity (multi-year).
29. Web Workers for all targets.
30. Hosted playground compilation.
31. Thread pool performance layer.

## 7. Conformance requirements for gap closure

Each closed gap must ship with:

1. A shared conformance case that passes on the C backend and on the new
   backend, or a documented, ledger-tracked gap entry.
2. A reject case for every construct the backend does not support, with a
   stable `NS8xxx` code.
3. A gap ledger entry that fails CI if a gap starts passing silently.
4. A real toolchain run (not just structural emission) in CI where a
   toolchain is available, or a documented skip with a reason.
5. An update to `Docs/todo.md`, `Docs/roadmap.md`, and the error-code ledger.
6. An example project under `examples/`.

## 8. Risks

- **Backend divergence.** The spec forbids silent emulation. Every new backend
  must either implement a construct fully or reject it with a stable code.
  The gap ledger is the enforcement mechanism.
- **Shared-file conflicts.** The 1.4 surfaces share `compiler-client`, CLI, and
  manifest files. Each surface must merge `master` after landing to avoid
  long-lived divergence.
- **Toolchain availability.** Lua, Ruby, and Wasm toolchains are not installed
  in the repo. CI must either install them or document the skip explicitly.
- **Manual memory.** Only C supports it. Managed targets reject it by design.
  This must be stated clearly in the public support table so users are not
  surprised.
- **Scope creep.** The machine-code backend and Wasm execution are multi-year
  projects. They must not block the 1.7/1.8 releases.

## 9. Summary

The C backend is the only production-grade backend. JavaScript and TypeScript
are mature managed backends. Rust is the most complete 1.4 surface. Go is
usable and now lowering fallible calls; map iteration is still the open blocker. Lua, Ruby, and Java are
managed-subset emitters with embedded runtimes. Wasm and machine code are
early scaffolding.

The highest-value work is wiring Rust and Go into `astra build`, fixing Go's
fallible-call lowering, and adding a shared conformance runner. Everything
else is incremental and should be tracked through the gap ledger so nothing
rots silently.## 10. Backend type-map summary

Each backend maps Neo Astra types to host types. The C backend is the
reference; deviations are listed per backend.

### 10.1 C / native (reference)

- `i8..i64`, `u8..u64`, `usize`, `isize`, `f32`, `f64`, `bool` map to
  same-width C primitives.
- `str` maps to `NS_Str { data, len }`; `bytes` maps to `NS_Bytes`.
- `[T]` / `[T; N]` map to `NS_Array` / fixed C arrays (where supported).
- `{K: V}` maps to `NS_Map` (insertion-ordered).
- `(A, B)` maps to a C struct.
- `Option<T>` / `Result<T, E>` map to tagged C structs.
- `Ptr<T>` / `Region` map to raw pointers / arena (manual memory only).
- `Task` / `Channel` map to `NS_Task_Core` / `NS_Channel`.
- `fn(...) -> T ! E` maps to a C function returning a result struct.

### 10.2 JavaScript / TypeScript

- `i8..i64`, `u8..u64` map to `number` (with checked integer methods).
- `str` maps to JS `string`; `bytes` maps to `Uint8Array`.
- `[T]` maps to `Array<T>`; `{K: V}` maps to `Map` or object.
- `(A, B)` maps to array or tuple.
- `Option<T>` / `Result<T, E>` map to tagged objects.
- `Ptr<T>` / `Region` / manual memory are **rejected** (`NS8003`).
- `Task` / `Channel` map to async/Promise-based wrappers.
- `fn(...) -> T ! E` maps to a function returning `{ ok, value, error }`.

### 10.3 Rust

- `i8..i64`, `u8..u64`, `usize`, `isize`, `f32`, `f64`, `bool` map to
  same-width Rust primitives.
- `str` maps to `String`; `bytes` maps to `Vec<u8>`.
- `[T]` / `[T; N]` map to `Vec<T>` / `[T; N]`.
- `{K: V}` maps to `astra_rt::OrderedMap<K, V>` (insertion-ordered).
- `(A, B)` maps to `(A, B)`.
- `Option<T>` / `Result<T, E>` map to std `Option` / `Result`.
- `Ptr<T>` / `Region` / manual memory are **rejected** (`NS8001`).
- `Task` / `Channel` are **not implemented** (gap).
- `fn(...) -> T ! E` maps to `Result<T, E>`.

### 10.4 Go

- `i8..i64`, `u8..u64` map to fixed-width Go ints.
- `str` maps to `string`; `bytes` maps to `[]byte`.
- `[T]` maps to `[]T`; `{K: V}` maps to an ordered map wrapper (Go maps
  are unordered).
- `(A, B)` maps to a tuple struct (only arities 2 and 3).
- `Option<T>` / `Result<T, E>` map to wrapper structs.
- `Ptr<T>` / `Region` / manual memory are **rejected**.
- `Task` / `Channel` map to goroutines / channels (documented, not fully
  emitted).
- `fn(...) -> T ! E` is **rejected** (no multi-value lowering).

### 10.5 Lua

- `i8..i64`, `u8..u64` map to numbers (64-bit precision limits documented).
- `str` maps to Lua string; `bytes` maps to userdata/string wrapper.
- `[T]` / `{K: V}` map to tables with insertion-order metadata.
- `Option<T>` / `Result<T, E>` map to tagged tables.
- `Ptr<T>` / `Region` / manual memory are **not emitted**.
- `Task` / `Channel` are **not implemented**.
- `fn(...) -> T ! E` maps to `error`/`pcall` style (tagged).

### 10.6 Ruby

- `i8..i64`, `u8..u64` map to Ruby integers (truncating).
- `str` maps to Ruby string (byte length); `bytes` maps to byte array.
- `[T]` / `{K: V}` map to arrays/hashes.
- `Option<T>` / `Result<T, E>` map to tagged wrappers / nominal error classes.
- `Ptr<T>` / `Region` / manual memory are **not emitted**.
- `Task` / `Channel` are **not implemented** (Fiber/Thread follow-up).
- `fn(...) -> T ! E` maps to a raising stub.

### 10.7 Java

- `i8..i64`, `u8..u64` map to Java primitives/wrappers.
- `str` maps to `String`; `bytes` maps to `byte[]`.
- `[T]` maps to `AstraList<T>`; `{K: V}` maps to `AstraMap<K,V>`.
- `Option<T>` / `Result<T, E>` map to `AstraOption` / `AstraResult`.
- `Ptr<T>` / `Region` / manual memory are **not emitted**.
- `Task` / `Channel` are **not implemented**.
- `fn(...) -> T ! E` maps to checked exceptions / result wrappers.

### 10.8 WebAssembly

- `i8..i64`, `u8..u64` map to Wasm integer types.
- `str` / `bytes` / arrays / maps map to linear memory with managed GC.
- `Option<T>` / `Result<T, E>` map to tagged structs in linear memory.
- `Ptr<T>` / `Region` / manual memory are **not emitted**.
- `Task` / `Channel` are **not implemented**.
- `fn(...) -> T ! E` maps to a result struct in linear memory.

### 10.9 Machine code

- Only constant-return functions emit real bytes. No type map beyond integer
  constants.

## 11. Conformance case inventory

Shared conformance corpus (`conformance/cases`) is run against every backend
that claims support. Per-backend results:

| Backend | Shared cases passing | Owned gaps (ledger-tracked) |
|---|---|---|
| C / native | Full set | None (reference) |
| JavaScript | Full set | None |
| TypeScript | Full set | None |
| Rust | 17 | `channels`, `channel_messages`, `defer_order` |
| Go | Structural (22 tests) | fallible calls, map iteration, tuples>3, exports |
| Lua | Structural (33 tests) | Task/Channel, defer, function types |
| Ruby | Structural (41 tests) | FFI, Fiber/Thread, defer |
| Java | Structural (31 tests) | JNI, Task/Channel, defer |
| WebAssembly | Structural only | All execution |
| Machine code | Structural only | All beyond constants |

## 12. Diagnostic code inventory for backend gaps

Codes that are specifically about backend limitations:

- `NS8001` � backend/target does not support the construct (general).
- `NS8002` � malformed backend request/response.
- `NS8003` � manual memory not supported by JS/TS.
- `NS8011` � historical: `spawn` unsupported by C first slice.
- `NS8012` � historical: `@memory:manual` unsupported by C managed subset.
- `NS8017` � calling this callee unsupported by C first slice.
- `NS8018` � generic function requires monomorphization.
- `NS8019` � imports not supported by C first slice.
- `NS8020` � C member error: undeclared enum, argument-less variant, missing field.
- `NS8021` � C `for`-loop iteration limited to arrays/maps/bytes.
- `NS8022` � fixed-size arrays not supported by C first slice.
- `NS8024` � printing this value type not supported by C first slice.
- `NS8025` � tuple type unavailable for this tuple expression in C.
- `NS8030` � cross-module generic call unsupported by C backend (planned).
- `NS8031` � duplicate script export symbol (planned).
- `NS8099` � `Never` as a stored type (C cannot emit).
- `NV0001` � manual memory unsupported by Nova.
- `NV0003` � unsupported runtime feature or host adapter (Nova).
- `NV0008` � foreign script requires a production target (Nova).
- `NS8100` � machine-code backend unsupported construct (planned).

## 13. Toolchain and package adapter status

| Backend | Toolchain resolution | NoPM adapter | Lockfile parity |
|---|---|---|---|
| C / native | Yes (pinned Zig) | `sys:` source | Yes |
| JavaScript / TypeScript | Node/npm (existing) | npm/Cargo/etc. | Yes |
| Rust | Yes (`ASTRA_RUSTC` ? rustup ? PATH) | Cargo adapter (integrity/lifecycle tested) | Partial (generated binary links local path package) |
| Go | Partial (`go` on PATH) | `go:` adapter documented, follow-up | No |
| Lua | Not resolved | `luarocks:` follow-up | No |
| Ruby | Not resolved | `gem:` follow-up | No |
| Java | Not resolved | `maven:` follow-up | No |
| WebAssembly | Not resolved | N/A | No |
| Machine code | N/A (no toolchain) | N/A | No |

## 14. Appendix A � full gap ledger

| ID | Backend | Gap | Status | Target release |
|---|---|---|---|---|
| G-01 | JS/TS | Manual memory and regions | By design | � |
| G-02 | JS/TS | Raw pointers | By design | � |
| G-03 | JS/TS | Native FFI / static libs | By design | � |
| G-04 | JS/TS | OS-thread tasks | Staged (Web Workers) | 1.7+ |
| G-05 | JS/TS | Web Workers codegen | Staged | 1.7+ |
| G-06 | Nova | Manual memory | By design (dev runtime) | � |
| G-07 | Nova | Production scripts | By design | � |
| G-08 | Nova | Some runtime features | Partial | 1.5 |
| G-09 | Rust | Cross-module imports | Open | 1.5 |
| G-10 | Rust | Inline scripts | Open | 1.5 |
| G-11 | Rust | Task/Channel | Open | 1.5 |
| G-12 | Rust | Ptr/Region/manual memory | By design (Rust owns allocs) | � |
| G-13 | Rust | Multi-error effects | Open | 1.5 |
| G-14 | Rust | Function types/pointers | Open | 1.5 |
| G-15 | Rust | `defer` | Open | 1.5 |
| G-16 | Rust | `spawn` | Open | 1.5 |
| G-17 | Rust | `fail` | Open | 1.5 |
| G-18 | Rust | Safe-checked/arbitrary int policy | Open | 1.5 |
| G-19 | Rust | `channels` conformance | Open | 1.5 |
| G-20 | Rust | `channel_messages` conformance | Open | 1.5 |
| G-21 | Rust | `defer_order` conformance | Open | 1.5 |
| G-22 | Rust | `@export_as` | Open | 1.5 |
| G-23 | Rust | `@script:rust` | Deferred | 1.7+ |
| G-24 | Rust | CLI build integration | Open | 1.7 |
| G-25 | Go | Fallible calls (`?`/multi-value) | Open (blocker) | 1.7 |
| G-26 | Go | Non-literal patterns | Open | 1.7 |
| G-27 | Go | Map iteration | Open (blocker) | 1.7 |
| G-28 | Go | Tuple arities > 3 | Open | 1.7 |
| G-29 | Go | `export`/`@export_as` | Open | 1.7 |
| G-30 | Go | Cross-module imports | Open | 1.7 |
| G-31 | Go | Generic instantiations | Open | 1.7 |
| G-32 | Go | cgo non-scalar types | Open | 1.7 |
| G-33 | Go | Manual memory | By design | � |
| G-34 | Go | Task/Channel runtime | Open | 1.7 |
| G-35 | Go | NoPM `go:` adapter | Follow-up | 1.7 |
| G-36 | Go | CLI build integration | Open | 1.7 |
| G-37 | Lua | Manual memory | By design | � |
| G-38 | Lua | Task/Channel | Open | 1.7 |
| G-39 | Lua | `defer` | Open | 1.7 |
| G-40 | Lua | Function types/pointers | Open | 1.7 |
| G-41 | Lua | Native FFI (only `require`) | Open | 1.7 |
| G-42 | Lua | `luarocks:` adapter | Follow-up | 1.7 |
| G-43 | Lua | CLI build integration | Open | 1.7 |
| G-44 | Ruby | Manual memory | By design | � |
| G-45 | Ruby | Task/Channel (Fiber/Thread) | Open | 1.7 |
| G-46 | Ruby | Native FFI (raising stub) | Open | 1.7 |
| G-47 | Ruby | `@export_as` / gem emission | Open | 1.7 |
| G-48 | Ruby | `defer` | Open | 1.7 |
| G-49 | Ruby | Function types/pointers | Open | 1.7 |
| G-50 | Ruby | `gem:` adapter | Follow-up | 1.7 |
| G-51 | Ruby | CLI build integration | Open | 1.7 |
| G-52 | Java | Manual memory | By design | � |
| G-53 | Java | Task/Channel | Open | 1.7 |
| G-54 | Java | JNI marshalling | Open | 1.7 |
| G-55 | Java | `@export_as` | Open | 1.7 |
| G-56 | Java | `defer` | Open | 1.7 |
| G-57 | Java | Function types/pointers | Open | 1.7 |
| G-58 | Java | `maven:` adapter | Follow-up | 1.7 |
| G-59 | Java | CLI build integration | Open | 1.7 |
| G-60 | Wasm | `.wasm` binary (no toolchain) | Open | 1.7+ |
| G-61 | Wasm | Manual memory | By design | � |
| G-62 | Wasm | FFI (only wasm-import) | Open | 1.7+ |
| G-63 | Wasm | Threads/tasks | Staged (Web Workers) | 1.7+ |
| G-64 | Wasm | `@export_as` C ABI | Open | 1.7+ |
| G-65 | Wasm | CLI build integration | Open | 1.7+ |
| G-66 | Machine code | Full parity | Open (multi-year) | Post-1.8 |
| G-67 | Machine code | Register allocation | Open | Post-1.8 |
| G-68 | Machine code | GC stack maps | Open | Post-1.8 |
| G-69 | Machine code | Object-file formats | Open | Post-1.8 |
| G-70 | Machine code | Linking/loading | Open | Post-1.8 |
| G-71 | C | Fixed-size arrays (`NS8022`) | Open | 1.5 |
| G-72 | C | Printing some value types (`NS8024`) | Open | 1.5 |
| G-73 | C | Tuple type in some expressions (`NS8025`) | Open | 1.5 |
| G-74 | C | `Never` as stored type (`NS8099`) | Open | 1.5 |
| G-75 | C | Web Workers codegen | Staged | 1.7+ |
| G-76 | All | Source maps for non-C/JS/TS | Open | 1.7 |
| G-77 | All | `astra doctor` for non-Rust targets | Open | 1.7 |
| G-78 | All | Example projects per target | Open | 1.7 |
| G-79 | All | Lockfile parity tests | Open | 1.7 |
| G-80 | All | Python/C++/ASM targets | Planned | 1.7 |
| G-81 | All | `@script:python/wasm/java` | Planned | 1.7 |

## 15. Appendix B � roadmap integration

| Gap group | Roadmap entry | Status |
|---|---|---|
| G-01..G-03, G-33, G-37, G-44, G-52, G-61 | By design | Not scheduled |
| G-09..G-23, G-71..G-74 | 1.5.0 full language suite | Open |
| G-24..G-69, G-75..G-81 | 1.7.0 target matrix + deferred backlog | Open |
| G-66..G-70 | Post-1.8 / machine-code backend | Open |
| 1.8.0 engine features | `spec-v0.3.md` | Planned |

## 16. Closing note

The C backend is the only production-grade backend. JavaScript and TypeScript
are mature managed backends. Rust is the most complete 1.4 surface. Go is
usable and now lowering fallible calls; map iteration is still the open blocker. Lua, Ruby, and Java are
managed-subset emitters with embedded runtimes. Wasm and machine code are
early scaffolding.

The highest-value work is (1) wiring Rust and Go into `astra build`, (2)
fixing Go's fallible-call lowering and map iteration, and (3) adding a shared
conformance runner so gap ledgers cannot rot. Everything else is incremental
and should be tracked through the gap ledger in this document.
