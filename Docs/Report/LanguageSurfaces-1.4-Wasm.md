# 1.4 WebAssembly managed target — first slice evidence

**Status:** implemented on `work/1.4-language-surfaces`. Target ids:
`wasm32-web` and `wasm32-wasi`.

## What landed

- New crate `crates/astra-codegen-wasm` emits WebAssembly text (WAT) from the
  shared checked AST/HIR boundary.
- `RUNTIME_WAT` implements the managed heap in linear memory:
  - a 16-byte header and 16-byte-aligned payload from a bump allocator with a
    free list that splits large blocks and coalesces on sweep (`$astra_alloc`),
  - byte-based `memory.grow` checks that loop until enough pages are available
    and surface allocation failure,
  - mark-bit headers, `$astra_gc_mark`, and `$astra_gc_sweep` as a
    **documentary marker-only stub**: there is no typed tracing, no root table,
    and no emitted call site. Any expression relying on allocation/collection
    is rejected with `NS8001`; a real collector remains follow-up work,
  - one-page memory with an exported `memory` and a `funcref` table for
    indirect calls,
  - no host imports: the supported constant-return subset has no call sites, so
    modules instantiate without an import dictionary. `Target` only selects the
    reported target name.
- Constant-integer function lowering with an exported `astra_main` wrapper.
- Stable rejections (`NS8001`) for safe-checked/arbitrary integer policies,
  manual memory, and non-constant function bodies.

## Tests

`cargo test --manifest-path crates/astra-codegen-wasm/Cargo.toml` passes 16/16:
managed runtime layout, no host imports, marker-only GC documentation,
free-list splitting/coalescing, legal constant forms, precise range rejection,
reserved/duplicate names, missing main, manual-memory and integer-policy
rejections, and an optional `wat2wasm` check that skips when wabt is absent.

## Manual gate

`wat2wasm` (wabt 1.0.39) was installed for this pass, so an optional test now
validates the emitted module with a real WAT parser. No `clang`/`zig`/`wasm-ld`
or browser/WASI runtime is installed here, so executing the compiled binary and
the conformance corpus remains a **manual Tier-1 release check**. The automated
gate is structural WAT validation, real `wat2wasm` validation when available,
and the shared compiler-IR boundary. This is recorded honestly rather than
claimed as executed.
