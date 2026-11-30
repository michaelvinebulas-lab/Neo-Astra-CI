# 1.4 adversarial hardening pass

After the initial 1.4 slices were integrated, 18 read-only agents were run:
two per target family (one adversarial breaker and one static correctness/
security auditor) across Rust, Go, Lua, Ruby, Java, WebAssembly, machine code,
C/native, and JS/TS. The agents could not edit repository files; every fix
below was applied in the shared working tree by the main agent.

`cargo test --workspace` passes with zero failures after all edits, and
`npm test` passes 248/248. Java is compiled with `javac`; Rust stress programs
are built with `cargo build --release`. Ruby 3.4, Go 1.27, Lua 5.4, and wabt
1.0.39 were installed for this hardening pass, so optional tests now execute
generated Ruby/Go/Lua programs and validate generated WAT with `wat2wasm`.
Full conformance execution in a browser/WASI runtime remains a manual Tier-1
release check.

## Fixed concrete defects

### Security / injection
- **Ruby string interpolation RCE:** `#` is now escaped in generated Ruby
  string and character literals, so `"#{system(...)}"` stays literal text.
- **Header/comment injection:** module names are sanitized in the Go, Wasm,
  and machine-code header/comment emitters.
- **WAT identifier injection:** user function names are validated and reserved
  `astra_*`/import names are rejected; compiler-API artifact stems are filtered.
- **C string corruption:** hex escapes now insert a literal boundary before a
  following ASCII hex digit (`"éa"` no longer becomes `\xA9a`).
- **Path containment:** manifest `outDir` components are stripped of absolute
  prefixes and `..`, and toolchain version strings reject separators.
- **`@export_as` symbols:** C keywords and reserved `astra_*`/`NS_*`/`main`
  names are rejected by the checker.
- **Playground runner:** stdout/stderr/transcript are capped incrementally,
  only an explicit `done` message completes a run, and shared-URL overrides
  are whitelisted.
- **`migrate --check --dry-run`:** no longer rewrites the manifest edition.

### Miscompiles and malformed output
- **Go:** user function calls now resolve to `exported(name)`; `io` calls map
  to embedded host helpers; foreign names cannot hijack ordinary calls;
  unsupported patterns and error-effect calls are rejected with `NS8021`;
  `main` is validated; char literals escape control characters; `usize` is
  unsigned `uint`.
- **Rust:** Unicode identifiers are preserved; error-effect propagation emits
  `(inner)?` and returns are wrapped in `Ok(...)`; scoped statements emit real
  Rust blocks; non-FFI-safe foreign signatures/effects are rejected; display
  impls cover errors, tuples, arrays, and fixed arrays; `main` is validated and
  a default wrapper is emitted when absent; overflowing float literals become
  `f64::INFINITY`. A second pass added hygienic temporaries, user-builtin
  resolution, reserved-name rejection, generic-bound rejection, turbofish
  emission, range/`Never` handling, `io` signature validation, control-char
  escaping, and scoped items as nested modules (19 new regression tests).
- **Ruby:** numeric suffixes/separators are stripped; keyword/Unicode
  identifier collisions are removed; `unless … elsif` now emits `if !(…)`;
  foreign modules are rejected instead of emitting an always-raising stub;
  unsupported builtins are rejected; `unwrap_or`/`bytes.new` runtime helpers
  are corrected. A second pass added Option-returning map/array access,
  Result-returning byte-based `slice`/`parse_int`, signed wrapping and
  truncating division, byte-length strings, per-scope name uniquification,
  inference-only type rejection, wildcard-order validation, real foreign-module
  delegation, nominal error classes with `_0` payloads, and optional `ruby -c`
  plus execution checks (41 tests). Ruby 3.4 was installed for this pass.
- **Wasm:** `memory.grow` compares byte addresses to `memory.size << 16`,
  loops until enough pages, and handles failure; free-list reuse checks block
  size; constant folding is wrapping `i32` and out-of-range constants are
  rejected; only `i32` zero-arg functions are emitted; `main` is required.
- **Machine code:** `checked_neg/div/rem` and shift bounds prevent panics;
  binary/suffixed literals parse; the verifier requires exactly one final
  terminator; only `i32` returns are supported; empty modules are rejected and
  listing names are escaped.
- **Go:** presence-aware map helpers, typed `Option`/`Result` constructors,
  expression-position `if`/block lowering, scalar-only cgo declarations,
  helper-name reservation, `export_as`/`Export` rejection, and precise type
  rejections were added (21 tests).
- **Lua:** statement-position control flow no longer uses trapping IIFEs;
  fallible functions return tagged `Astra.ok`/`Astra.err` and `?` is rejected;
  `checked_*`/`wrapping_*` are width-aware; nested pattern guards, bare `None`,
  map iteration, `unwrap_or`, strict `parse_int`, identifier hygiene, field
  sanitization, tuple structs, assignment evaluation, UTF-8 escapes, header
  injection, `let` annotations, and nil map values are fixed (33 tests).
  Generated Lua is now also parsed with `luac -p` and executed by an optional
  test.
- **Java:** tuple literals now carry type arguments rather than values; module
  stems are keyword-checked. A second pass added capturing typed helpers,
  type-aware/range-checked literals, narrowed `i8`/`i16` arithmetic, builtin
  signature alignment, switch eligibility gates, reserved-name checks, `main`
  validation, `>4` tuple rejection, generic struct inference, payload-enum
  syntax, export-form rejection, and Unicode-safe identifiers (31 tests).
- **C/native:** struct fields and enum members share one canonical, keyword-
  and Unicode-safe spelling; non-literal `panic`/`abort` messages are rejected.
  A second pass added qualified script exports/typedefs, unique header guards,
  sanitized module stems, global `NS8031` export uniqueness, `NS8030` rejection
  for cross-module generics, and signed `MIN/-1` div/rem helpers (10 new tests).
- **JS/TS:** script source maps no longer apply a stale two-line header;
  source-map generation is linear instead of quadratic; `checkProject`/
  `compileProject` honor `timeoutMs`. A second pass added a central injective
  name boundary, validated literal payloads, collision-free script aliases,
  `ASTRA_TSC_BIN` version checks, stable `NS9002` for unknown editions, and a
  Worker-based playground runner with nonce filtering, external termination,
  capability stripping, and incremental output caps. Runtime-declared nominal
  error types keep their prelude names in TypeScript annotations while value
  bindings still use the injective encoding. `npm test` passes 248/248 with
  the installed TypeScript toolchain.
- **Integration:** the compiler API and CLI now accept explicit
  `wasm-web`/`wasm-wasi` and `mc-x86_64`/`mc-aarch64` targets instead of
  inferring them from capability mode or hardcoding x86-64; fatal native build
  reports no longer claim backend `"js"`.

## Documented remaining gaps

These were reported and are deliberately **not claimed as fixed** in this
slice. Where a construct could silently miscompile, the backend should be
tightened to reject it with a stable code before enabling it:

- **Lua:** ordinary arithmetic with no recoverable width still uses Lua's
  64-bit integers; checked/wrapping helpers at 64-bit widths and unannotated
  `parse_int` are rejected; byte/array slicing remains first-slice behavior.
- **Java:** captured locals in expression helpers are passed by value, so
  assigning to an enclosing `mut` local from inside a helper affects only the
  copy; `wrapping_div` defines divide-by-zero as `0`. Other unsupported
  constructs remain explicit `NS8001`/`NS8021` rejections.
- **Go:** map iteration is rejected rather than lowered to an ordered wrapper;
  rich patterns, cross-module imports, generic instantiation, and `(v, err)`
  call lowering remain follow-up work; cgo accepts scalar C types only.
- **C/native:** script `@impl` bodies must now define the qualified
  `ns_<module>_script_<script>_<export>` symbol; distinct keys that collapse to
  the same sanitized stem (e.g. `"a b"` vs `"a_b"`) still share guards/symbols.
- **WebAssembly:** the runtime GC is explicitly a marker-only stub — no typed
  tracing, root table, or emitted call sites; reliance on allocation/collection
  is rejected with `NS8001`. `wat2wasm` validation now runs with wabt 1.0.39;
  browser/WASI conformance execution remains a Tier-1 check.
- **Machine code:** multi-function objects are rejected until a symbol table/
  object format exists; AArch64 immediates are limited to 16-bit `MOVZ`/`MOVN`;
  integer policy is documented as unobservable for pure constants.
- **JS/TS:** browsers without module `Worker` support still use the iframe
  fallback, where a synchronous loop can consume CPU until removal. The Worker
  loader also rewrites each module into its own blob URL, so cyclic imports can
  instantiate a module more than once; this is acceptable for the playground
  but is not a full module-graph loader.

A consolidated target-by-target type map is in
[`LanguageSurfaces-1.4-TypeMaps.md`](LanguageSurfaces-1.4-TypeMaps.md).
