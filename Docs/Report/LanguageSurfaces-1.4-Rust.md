# 1.4 Rust surface — first slice evidence

**Status:** implemented first slice on `work/1.4-language-surfaces` (commit
pending). This is the first language surface in
[`LanguageSurfaces-1.4.md`](LanguageSurfaces-1.4.md).

## Decision record (`LS-RUST-01`)

- **Target id:** `rust`. Accepted by `astra check --target rust` and by the
  compiler API `compile` command.
- **Modes:** `core` and `app` for the managed subset; `system` additionally
  permits `foreign module` declarations. `web` is not special-cased in this
  slice (no host bridge yet).
- **ABI:** `foreign module` functions are emitted as `unsafe extern "C"` in a
  module namespace. The manifest must supply the matching symbol; there is no
  automatic Rust-name mangling.
- **Unsupported in this slice:** cross-module imports, inline `@script:*`,
  `Task`/`Channel`, `Ptr`/`Region`/manual memory, multi-error effects, function
  types, `defer`, `spawn`, `fail`, function-pointer calls, safe-checked and
  arbitrary integer policies. Each fails with a stable `NS8001`/`NS8021`
  diagnostic before emission.

## Type boundary (`LS-RUST-02`)

| Neo Astra | Rust |
| --- | --- |
| `i8…i64`, `u8…u64`, `usize`, `isize`, `f32`, `f64`, `bool` | same-width Rust primitives |
| `str` | `String` (UTF-8, owned) |
| `bytes` | `Vec<u8>` |
| `[T]` / `[T; N]` | `Vec<T>` / `[T; N]` |
| `{K: V}` | `astra_rt::OrderedMap<K, V>` (insertion-ordered) |
| `(A, B)` | `(A, B)` |
| `Option<T>` | `Option<T>` |
| `Result<T, E>` | `Result<T, E>` |
| `fn(...) -> T ! E` | `Result<T, E>` when an error effect is declared |
| user struct / tuple struct | `struct` with public fields / tuple struct |
| user enum variant | tuple enum variant (named variant fields are positional) |
| builtin errors | `astra_rt::{ParseIntError, OverflowError, SliceError, ChannelError, TaskError}` |

Integer overflow follows the project `wrapping` policy. `+%` maps to
`wrapping_add`; `checked_add` / `checked_sub` map to the inherent Rust methods
with `OverflowError`. String slicing is byte-based with UTF-8 boundary checks,
matching the shared conformance corpus.

## GC and ownership (`LS-RUST-03`)

Rust owns its generated allocations. The emitted runtime never shares Neo Astra
managed memory with the Rust allocator: values crossing an `extern "C"` boundary
must be marshalled by the manifest binding. `@memory(manual)` is rejected
(`NS8001`) rather than silently reinterpreted, because Rust's ownership model
cannot express the manual-memory contract safely in this slice. The
host-GC/Neo-GC root-registration triple from `11-c-abi.md` §5.1 is therefore not
emitted; that remains part of `LS-RUST-08` follow-up work.

## Error and panic mapping (`LS-RUST-08`)

- Recoverable effects become `Result<T, E>`; `expr!` becomes `Ok(expr?)` inside a
  result-returning function so the error propagates unchanged.
- `panic` maps to Rust `panic!`; `abort` prints the message and calls
  `std::process::abort()`.
- Foreign calls are wrapped in `unsafe { ... }`; no foreign exception crosses
  into generated code untranslated in this slice (no `@script:*` support).

## Integration points (`LS-RUST-04`, `LS-RUST-05`)

- New crate `crates/astra-codegen-rust` consumes the same `ast` + `hir` +
  `annotations` + integer-policy boundary as `astra-codegen-c`.
- `FrontendCompiler::compile` accepts `target: "rust"`, emits typed IR plus
  `rust-source` and `rust-manifest` artifacts, and records target metadata.
- `astra check` maps a manifest default target `rust` to the compiler API's
  `rust` target; `parse_target` accepts the name.
- Generated source is dependency-free; `rustc --edition 2021 main.rs` builds it
  and emits a `main` wrapper that exits with the program's `i32` result.

## Conformance (`LS-RUST-09`)

`crates/astra-codegen-rust/tests/conformance_rust.rs` runs the shared
`conformance/cases` corpus. Results on the current host:

- **17 cases passed** end to end (emit → `rustc` → run → stdout/`RETURN=n`
  compared with `.expected`).
- **3 explicit gaps**, with owning tasks:
  - `channels` — `LS-RUST-08` Task/Channel runtime.
  - `channel_messages` — `LS-RUST-08` Task/Channel runtime.
  - `defer_order` — `LS-RUST-09` defer lowering.

The ledger fails if a listed case starts emitting, so gaps cannot rot into
permanent skips.

## Large programs and real Rust binaries

`crates/astra-codegen-rust/tests/stress.rs` generates two large Neo Astra
programs (721 and 1,391 source lines: dozens of helper functions, 120/250 map
entries, struct/enum values, UTF-8 strings, error matches, and loops). Each is
compiled through the shared typed IR, written with its generated `Cargo.toml`
into a standalone crate, built with `cargo build --release --offline`, and the
resulting **release binary** is executed and compared with exact expected
stdout. This answers the "does the Rust binary actually compile?" question
directly rather than relying on `rustc` smoke tests.

`crates/astra-codegen-rust/tests/interactive.rs` compiles
`examples/rust-interactive/main.ns` through the compiler API to `rust-source`
and `rust-manifest`, builds the release binary, and drives it with piped stdin:

- `echo 6` → `Enter a number:` / `720`, exit `0`.
- `echo -4` → `Enter a number:` / `invalid input`, exit `1`.

The `io` foreign module maps to `astra_rt::read_line` / `astra_rt::read_int`, so
there is no hard-coded input in the program or the test.

## Toolchain, packages, and release docs

- `LS-RUST-06`: `astra doctor --target rust` resolves `rustc` through
  `ASTRA_RUSTC`, an optional `rustup` pin (`RUSTUP_TOOLCHAIN`), then PATH. It
  never downloads a compiler, so offline resolution is the normal path.
- `LS-RUST-07`: the Cargo adapter test asserts checksum integrity and disabled
  lifecycle scripts; `cargo_parity.rs` builds a generated Rust binary against a
  local `path` package and links its `extern "C"` function.
- `LS-RUST-10`: the public target matrix lists the Rust preview, both
  CHANGELOGs record it, and `examples/rust-interactive/` is a runnable example.

## Remaining work in this surface

- Task/channel runtime and `defer` lowering (the three conformance gaps above).
- Multi-module Rust project emission; the compiler API project-graph path is
  still C-only.
- `@script:rust` inline foreign blocks.
