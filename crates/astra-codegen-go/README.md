# astra-codegen-go

Go 1.21 backend for the checked Neo Astra 1.4 language surface. It emits one
self-contained `main.go` file plus a minimal `go.mod`.

## Hardening behavior (1.4 gap closure)

- **Maps:** native `map[K]V` is retained, but `map.get(k)` lowers to
  `astraMapGet` (an `astraOption[V]`), `get`/`contains`/`contains_key` all use
  presence-aware helpers, `map[k]` panics on a missing key via `astraMapIndex`,
  and `insert` reports the previous value through `astraMapInsert`. Iteration
  over a map is **rejected with `NS8021`** because Go's native range order is
  hash order, not the language's insertion order.
- **Error effects:** every call to a function/builtin/foreign function that
  declares an error effect is rejected with `NS8021` (or `NS8001` for a
  non-FFI-safe foreign signature). Multi-value `(v, err)` lowering does not
  exist in this slice, so no fallible call is emitted as a single expression.
- **Option/Result:** `None`, `Some`, `Ok`, and `Err` use checker annotations
  (and declared binding types for `None`/`Err` payloads) to instantiate
  `astraNone[T]`, `astraSome[T]`, `astraOk[T]`, and `astraErr[T]`.
- **Expressions:** `if` and block expressions in value position become
  immediately-invoked `func() T { ... }()`; statement-position `if` remains a
  real Go `if` so `return`/`break`/`continue` still target the enclosing
  function or loop.
- **Methods:** `checked_*`, `byte_at`/`char_at`, `str.slice`/`chars`, unknown
  methods, and unsupported `wrapping_*` are rejected with `NS8021`.
  `wrapping_add/sub/mul/div` map directly to Go's wrapping arithmetic.
- **cgo:** only scalar C types are emitted; `str`, `bytes`, arrays, maps,
  tuples, nominal types, unit parameters, and error effects are rejected with
  `NS8001`. C symbol spelling is preserved verbatim (no Go capitalization).
- **Hygiene:** user identifiers colliding with the `astra*` helper namespace
  are mangled with `astraUser_`; generated temporaries skip user names.
- **Tuples:** only arities 2 and 3 have helpers; others are rejected with
  `NS8001`. `export`/`@export_as` are rejected with `NS8021`.
- **Semantic types:** `Unknown`, `Error`, and function types are rejected with
  `NS8001` instead of being degraded to `interface{}`.

## Remaining follow-ups

- Insertion-ordered map representation (the current slice rejects iteration).
- `(v, err)` call lowering, pattern matching beyond literals/wildcards,
  cross-module imports, and generic instantiations are still unsupported.
- The Go toolchain is not installed in this repository, so verification is
  structural (emitted-source assertions and stable rejection codes).
