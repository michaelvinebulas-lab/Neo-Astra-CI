# 1.4 first-party machine-code backend — first slice evidence

**Status:** implemented on `work/1.4-language-surfaces`. Target id: `mc`.

## What landed

- New crate `crates/astra-codegen-mc` introduces an SSA-like IR below typed
  HIR: `Value::{Const,Param,Temp}` and `Inst::{Const,Add,Sub,Mul,Ret}`.
- `verify()` checks single assignment and definition-before-use, and requires a
  terminating return, with stable `NS8100` diagnostics.
- Tier-1 target descriptions for x86-64 (`x86_64-unknown-linux-gnu`, 14 integer
  registers, `rax` return) and aarch64 (`aarch64-apple-darwin`, 14 integer
  registers, `x0` return).
- Lowering from the checked AST for the constant-integer slice, with a
  deterministic textual IR listing for golden snapshots (`emit_text`).
- **Real machine-code object emission** for constant-return functions:
  - x86-64 `return 42` → `B8 2A 00 00 00 C3` (`mov eax,42; ret`),
  - aarch64 `return 42` → `40 05 80 52 C0 03 5F D6` (`movz w0,#42; ret`).
- Unsupported statements/constructs fail with `NS8001`/`NS8021` rather than
  emitting incorrect code.

## Tests

`cargo test --manifest-path crates/astra-codegen-mc/Cargo.toml` passes 5/5:
lowering/verify, verifier rejection, exact x86-64 bytes, exact aarch64 bytes,
and unsupported-statement rejection.

## Migration status

The C backend remains the reference oracle and default. The machine-code
backend is opt-in for the constant-return slice; parity on the full conformance
corpus, register allocation for general expressions, GC stack maps, and object
formats (COFF/ELF/Mach-O) with symbol tables are the remaining work encoded in
`Docs/Report/LanguageSurfaces-1.4.md` (`LS-MC-*`). This slice deliberately does
not claim those gates are cleared.
