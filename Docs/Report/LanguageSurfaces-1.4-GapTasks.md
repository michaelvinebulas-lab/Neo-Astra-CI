# 1.4 gap-closing task list

This is the working backlog after the first 1.4 implementation slices and the
adversarial hardening pass. Each item is a concrete, independently closable
task. Items are grouped by language surface and then by the ecosystem/port
work that follows them. A checked box means the item is complete and backed by
evidence; an unchecked box means it is still open.

Evidence sources:
- `LanguageSurfaces-1.4-Rust.md`
- `LanguageSurfaces-1.4-MoreTargets.md`
- `LanguageSurfaces-1.4-Wasm.md`
- `LanguageSurfaces-1.4-MachineCode.md`
- `LanguageSurfaces-1.4-Hardening.md`
- `LanguageSurfaces-1.4-TypeMaps.md`

## Rust backend (`crates/astra-codegen-rust`)

- [ ] Thread the full FFI ABI instead of rejecting every non-FFI-safe type and
      effect; lower `str`, `bytes`, slices, maps, tuples, and error effects to a
      documented C ABI with safe wrappers.
- [ ] Make generated temporaries unconditionally hygienic against all user names,
      including names beginning with `__astra_`.
- [ ] Resolve user redefinitions of builtin names (`print`, `println`, `assert`,
      `dbg`) with explicit precedence or a stable diagnostic.
- [ ] Emit required trait bounds for generic bodies, or reject the construct
      before codegen with a stable code.
- [ ] Implement `Sem::Range` as `std::ops::Range`/`RangeInclusive` or reject it
      in every inferred position.
- [ ] Emit `Sem::Never` bindings safely (omit the annotation or reject never-
      typed bindings).
- [ ] Honour the declared `io` foreign-module return and error types instead of
      validating them against fixed host helpers.
- [ ] Fully qualify `std::string::String` in generated code so user types named
      `String` cannot shadow it.
- [ ] Confirm every generated helper is covered by `cargo test` and a real
      `rustc` build, not only substring checks. **Measured 2026-12-02:** all
      six `astra-codegen-rust` test files invoke a real toolchain and assert
      `status.success()`, with no skip or availability guard in any of them —
      `emit_rust` 5/9 and `hardening_rust` 10/19 through a `rustc` helper,
      `conformance_rust` 1/1 through `rustc`, and `cargo_parity` 1/1,
      `interactive` 1/1 and `stress` 2/2 through `cargo` (`stress` runs
      `cargo build --release --offline` and executes the binary). That is 20
      of 33 tests building for real; the other 13 assert on substrings only.
      What remains is the per-helper half: showing that no generated helper is
      *only* ever substring-tested.

## Go backend (`crates/astra-codegen-go`)

- [ ] Implement insertion-ordered maps (slice of entries with get/insert/keys/
      len) instead of rejecting map iteration.
- [ ] Implement `(v, err)` call lowering for fallible functions and builtins,
      or keep it explicitly rejected until the slice is ready.
- [ ] Implement rich pattern matching (constructor payloads, tuples, bindings)
      instead of rejecting non-literal patterns.
- [ ] Implement cross-module imports and generic instantiation.
- [ ] Implement cgo string/bytes/array/map/tuple marshalling, or reject those
      signatures with a stable code before emission.
- [ ] Preserve C symbol spelling and honour `@export_as` in foreign declarations.
- [ ] Reject all unsupported semantic types at the boundary instead of emitting
      `interface{}`.
- [ ] Reserve or mangle helper names (`astraNone`, `astraPrintln`, etc.) so
      user identifiers cannot shadow them.
- [ ] Support tuple arities other than 2 and 3, or reject them consistently.
- [ ] Honour `export_as` and `Export` items, or reject them with a stable code.
- [ ] Implement `str.chars` with the correct `[str]` element type.
- [ ] Make `Option`/`Result` constructor instantiation use checker annotations
      for unannotated `None`/`Err` values.
- [ ] Reconcile the README claim that the Go toolchain is unavailable with the
      installed 1.27 toolchain and the optional build test.

## Lua backend (`crates/astra-codegen-lua`)

- [ ] Make ordinary arithmetic respect fixed widths when a width is recoverable,
      and reject checked/wrapping helpers at 64-bit widths honestly.
- [ ] Implement byte/array slicing semantics (currently first-slice behavior).
- [ ] Remove the invisible exception path completely: every fallible function
      and `?` must use tagged `Astra.ok`/`Astra.err` or be rejected.
- [ ] Implement a real `pcall`-style foreign-module error mapping, or document
      that foreign modules are rejected.
- [ ] Implement real Lua statement lowering for `if`/`match`/`block` in every
      position, not just expression IIFEs.
- [ ] Reject control transfer that crosses a generated function boundary.
- [ ] Make user identifiers unable to shadow `Astra` or generated temporaries.
- [ ] Use one canonical field spelling across shape declaration, init, and access.
- [ ] Implement tuple-struct construction, or reject it cleanly.
- [ ] Escape U+0080..U+009F as valid UTF-8 bytes.
- [ ] Make generated temporary names collision-free.
- [ ] Disambiguate keyword sanitization collisions (`end` vs `end_`).
- [ ] Sanitize module names and `toml_string` control characters.
- [ ] Visit `StmtKind::Let::ty` annotations and use them for inference.
- [ ] Handle nil/unit map values and missing-key semantics explicitly.
- [ ] Keep runtime claims honest: `utf8` is only available on Lua 5.3+ hosts.

## Ruby backend (`crates/astra-codegen-ruby`)

- [ ] Implement real foreign-module binding beyond namespace delegation, or keep
      it explicitly rejected.
- [ ] Make builtin error types nominal structs with typed fields instead of
      `AstraRT::AstraError` subclasses carrying only `_0`.
- [ ] Make `Array.get` and `Map.get` return `AstraRT::Option` with presence
      tracking.
- [ ] Make `Map.insert` return the previous value as `Option`.
- [ ] Implement byte-offset `str.slice` returning `AstraRT::Result` with UTF-8
      boundary checks.
- [ ] Implement strict decimal `parse_int` returning `AstraRT::Result`.
- [ ] Add `byte_at`/`char_at` returning `Option`.
- [ ] Sign-extend signed wrapping arithmetic at the correct width.
- [ ] Implement truncating division/remainder semantics.
- [ ] Use byte length for `str.len()`.
- [ ] Use array slicing for arrays/bytes, not the string helper.
- [ ] Make identifier sanitization collision-free across a scope.
- [ ] Validate Ruby constants/classes/modules and uppercase-starting names.
- [ ] Keep generated temporaries out of user namespaces.
- [ ] Scope foreign function names by module.
- [ ] Sanitize attribute and module names in comments.
- [ ] Reject inference-only uses of `Task`/`Channel`/`Ptr`/`Region`.
- [ ] Validate match wildcard ordering and unreachable arms.
- [ ] Add Ruby execution tests for runtime helpers, not just `ruby -c`.

## Java backend (`crates/astra-codegen-java`)

- [ ] Pass captured locals by reference where assignment is required, or reject
      capturing forms with a stable code.
- [ ] Emit type-aware, range-checked numeric literals for every width.
- [ ] Cast i8/i16 arithmetic back to `byte`/`short`.
- [ ] Make bare `return` in `-> ()` functions valid.
- [ ] Align every builtin method with checker signatures.
- [ ] Gate switch expressions to switchable scrutinee types and use
      `instanceof` chains otherwise.
- [ ] Qualify enum labels when the selector type is `Object`.
- [ ] Use `throw new AssertionError` for non-exhaustive matches.
- [ ] Reserve all runtime class names and reject collisions.
- [ ] Validate `main` parameters, return type, and error effects.
- [ ] Detect exported and scoped `main`.
- [ ] Reject tuples with more than four elements.
- [ ] Use checker annotations for generic struct initialization.
- [ ] Emit valid syntax for single-variant payload enums.
- [ ] Reject `ExportForm::List`/`All`/`DefaultValue` and explicit type arguments.
- [ ] Remove Unicode identifier collisions.
- [ ] Keep runtime claim wording precise: builtins reject with `NS8021`, while
      unknown function identifiers are rejected earlier by the checker.

## WebAssembly backend (`crates/astra-codegen-wasm`)

- [ ] Document the GC as a marker-only stub, not a collector.
- [ ] Emit host imports only when referenced, or provide default stubs.
- [ ] Validate and escape public module/function names.
- [ ] Reject unsupported non-function items.
- [ ] Implement free-list splitting and coalescing correctly.
- [ ] Keep alignment claims at 16 bytes.
- [ ] Accept or reject legal constant forms precisely.
- [ ] Thread target selection through the compiler API instead of capability
      mode.
- [ ] Add external `wat2wasm` validation where available.

## Machine-code backend (`crates/astra-codegen-mc`)

- [ ] Reject functions with parameters.
- [ ] Reject non-i32 local and parameter types.
- [ ] Reject multi-function modules until a symbol table exists.
- [ ] Make AArch64 target descriptions match emitted code.
- [ ] Support negative constants consistently on both targets.
- [ ] Make `emit_text` verify IR before emitting.
- [ ] Use the most recent binding for duplicate `let` names.
- [ ] Document integer policy as unobservable for pure constants.
- [ ] Add tests for the new rejections and exact bytes.
- [ ] Update `LanguageSurfaces-1.4.md` checkboxes so LS-MC-03..11 do not claim
      features that remain future work.

## C / native backend (`crates/astra-codegen-c`)

- [ ] Reject or implement cross-module calls to generic functions.
- [ ] Derive header guards from the unique module key.
- [ ] Sanitize module keys with spaces and Unicode.
- [ ] Emit required typedefs into script translation units.
- [ ] Qualify script export symbols and artifact filenames.
- [ ] Diagnose duplicate script export names.
- [ ] Validate `@export_as` uniqueness across the artifact.
- [ ] Handle signed `MIN / -1` and `MIN % -1` under wrapping policy.
- [ ] Fix fatal native reports to use the selected backend.
- [ ] Add conformance cases for the above.

## JavaScript / TypeScript ecosystem (`orchestrator/packages/*`, `playground-app/*`)

- [ ] Make the playground runner terminate synchronous loops with a Worker.
- [ ] Validate all names and literal payloads centrally.
- [ ] Verify `ASTRA_TSC_BIN` version explicitly.
- [ ] Report unknown manifest editions instead of silently defaulting.
- [ ] Keep diagnostics XSS-safe and path containment strict.
- [ ] Update stale tests that assert old source-map line offsets.
- [ ] Make script specifier rewriting parse-aware.
- [ ] Fix `spawn` capture mismatch between browser and Node.
- [ ] Prevent user types from shadowing runtime nominal types.

## Ecosystem port (starts after gap closure)

The emitters exist, but ecosystem support is incomplete. This phase ports the
target-specific package/build/runtime ecosystems so generated projects can
actually be built, linked, installed, and run in their native environments.

- [ ] Rust: Cargo adapter integrity, crate linking, `rustup` pin support,
      `foreign module` and `@script:rust`.
- [ ] Go: `go:` adapter, goroutine/channel lowering, module/runtime support.
- [ ] Lua: `luarocks:` adapter, runtime/module support.
- [ ] Ruby: `gem:` adapter, Fiber/Thread lowering, foreign-module binding.
- [ ] Java: `maven:` adapter, JNI marshalling.
- [ ] WebAssembly: Wasm toolchain integration and browser/WASI execution.
- [ ] Machine code: object formats, linker invocation, debug info.
- [ ] JavaScript/TypeScript: browser playground, Web Workers, package export.
- [ ] C/native: package manager adapters, native libraries, export attributes.
- [ ] Cross-target triples with the pinned toolchain.
- [ ] Shared NoPM adapters and cross-module uniqueness.
- [ ] Playground and LSP integration for all new targets.
- [ ] Conformance and fuzzing for each ecosystem.
- [ ] Documentation and examples for each target.