# 1.4 adversarial hardening pass

After the initial 1.4 slices were integrated, 18 read-only agents were run:
two per target family (one adversarial breaker and one static correctness/
security auditor) across Rust, Go, Lua, Ruby, Java, WebAssembly, machine code,
C/native, and JS/TS. The agents could not edit repository files; every fix
below was applied in the shared working tree by the main agent.

`cargo test --workspace` passes with zero failures after all edits. Java is
compiled with the installed `javac`; Rust stress programs are built with
`cargo build --release`. Go, Lua, Ruby, and WAT execution remain manual
Tier-1 release checks because those toolchains are not installed here.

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
  `f64::INFINITY`.
- **Ruby:** numeric suffixes/separators are stripped; keyword/Unicode
  identifier collisions are removed; `unless … elsif` now emits `if !(…)`;
  foreign modules are rejected instead of emitting an always-raising stub;
  unsupported builtins are rejected; `unwrap_or`/`bytes.new` runtime helpers
  are corrected.
- **Wasm:** `memory.grow` compares byte addresses to `memory.size << 16`,
  loops until enough pages, and handles failure; free-list reuse checks block
  size; constant folding is wrapping `i32` and out-of-range constants are
  rejected; only `i32` zero-arg functions are emitted; `main` is required.
- **Machine code:** `checked_neg/div/rem` and shift bounds prevent panics;
  binary/suffixed literals parse; the verifier requires exactly one final
  terminator; only `i32` returns are supported; empty modules are rejected and
  listing names are escaped.
- **Java:** tuple literals now carry type arguments rather than values; module
  stems are keyword-checked.
- **C/native:** struct fields and enum members share one canonical, keyword-
  and Unicode-safe spelling; non-literal `panic`/`abort` messages are rejected.
- **JS/TS:** script source maps no longer apply a stale two-line header;
  source-map generation is linear instead of quadratic; `checkProject`/
  `compileProject` honor `timeoutMs`.

## Documented remaining gaps

These were reported and are deliberately **not claimed as fixed** in this
slice. Where a construct could silently miscompile, the backend should be
tightened to reject it with a stable code before enabling it:

- **Lua:** statement-position `if`/`match` still use IIFEs, which trap
  `return`/`break`/`continue`; error effects use an invisible exception path;
  `checked_*`, byte/array slicing, map iteration, `Astra` namespace shadowing,
  tuple-struct calls, and nil map values remain first-slice gaps.
- **Java:** helper methods for `if`/block/map expressions do not capture
  enclosing locals; numeric literal widths, switch eligibility for
  bool/float/payload-enum scrutinees, runtime builtin signatures, and reserved
  runtime class names are incomplete.
- **Go:** native maps do not preserve insertion order; cgo string/array
  marshalling is not implemented; error-effect calls and rich patterns are
  rejected rather than lowered.
- **Rust:** generated temporaries are not hygienic against user `__astra_tmp_*`
  names; user redefinitions of builtin names and generic trait bounds are not
  fully resolved; the full FFI ABI remains follow-up work.
- **C/native:** cross-module generic instantiation, unique header guards,
  script translation-unit typedefs, and global `@export_as` uniqueness remain
  follow-up work.
- **JS/TS:** a synchronous infinite loop inside the runner iframe can still
  block the parent event loop; a `Worker`-based runner with external
  termination is required for a hard timeout.

A consolidated target-by-target type map is in
[`LanguageSurfaces-1.4-TypeMaps.md`](LanguageSurfaces-1.4-TypeMaps.md).
