# 1.4 WebAssembly managed target — first slice evidence

**Status:** implemented on `work/1.4-language-surfaces`. Target ids:
`wasm32-web` and `wasm32-wasi`.

## What landed

- New crate `crates/astra-codegen-wasm` emits WebAssembly text (WAT) from the
  shared checked AST/HIR boundary.
- `RUNTIME_WAT` implements the managed heap in linear memory:
  - 8-byte-aligned bump allocator with a free list (`$astra_alloc`),
  - mark-bit headers and `$astra_gc_mark`,
  - a sweeping collector `$astra_gc_sweep` (GC-001 Phase D),
  - one-page memory with growth and an exported `memory`,
  - a `funcref` table for indirect calls,
  - host imports for web (`env.astra_print`) and WASI
    (`wasi_snapshot_preview1.fd_write`).
- Constant-integer function lowering with an exported `astra_main` wrapper.
- Stable rejections (`NS8001`) for safe-checked/arbitrary integer policies,
  manual memory, and non-constant function bodies.

## Tests

`cargo test --manifest-path crates/astra-codegen-wasm/Cargo.toml` passes 3/3:
managed runtime symbols present, WASI import selection, policy rejection.

## Manual gate

No `clang`/`zig`/`wasm-ld` toolchain is installed on this host, so compiling
the emitted WAT to a `.wasm` binary and executing the conformance corpus in a
browser/WASI runtime remains a **manual Tier-1 release check**. The automated
gate here is structural WAT validation plus the shared compiler-IR boundary.
This is recorded honestly rather than claimed as executed.
