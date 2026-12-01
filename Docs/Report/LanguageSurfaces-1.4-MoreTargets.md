# 1.4 remaining language surfaces — first-slice evidence

All targets below are integrated into the compiler API `compile` command and
`astra check` target selection. Every generator consumes the shared checked
AST/HIR/annotation boundary and rejects unsupported constructs with stable
`NS8001`/`NS8021` diagnostics instead of emitting incorrect code.

## Go — `LS-GO-*`

- Crate `crates/astra-codegen-go` emits Go source plus `go.mod`.
- Type map: see the [consolidated type maps](LanguageSurfaces-1.4-TypeMaps.md).
  Fixed-width ints, `string`, `[]byte`, `[]T`, maps, tuple structs, and
  `Option`/`Result` wrappers are emitted. Error-effect calls are rejected until
  multi-value `(T, error)` handling is implemented; non-literal patterns are
  also rejected with `NS8021`.
- Foreign modules emit cgo-style declarations; `io` host helpers map to stdin.
- 22 tests pass after hardening (emission, rejects, determinism, presence-aware
  map helpers, typed constructors, cgo safety, expression lowering, plus an
  optional real `go build`/run check).
- Go 1.27 was installed for this pass, so emitted Go is compiled and executed
  by an optional regression test; structural tests still cover all hosts.
  NoPM `go:` adapter and goroutine/channel lowering are documented as
  follow-up work, not claimed as executed.

## Lua — `LS-LUA-*`

- Crate `crates/astra-codegen-lua` emits Lua source with a dependency-free
  embedded `Astra` runtime (tagged Option/Result, ordered maps, helpers).
- Arrays/maps are tables; match lowers to an `if`/`elseif` IIFE chain; foreign
  modules become `require` namespaces with `pcall`-style error helpers.
- 33 tests pass after hardening: statement-position control flow,
  tagged error effects, width-aware arithmetic, pattern guards, map iteration,
  name hygiene, and nil map values are covered. Lua/LuaJIT are not installed,
  Lua 5.4 was installed for this pass, so emitted Lua is parsed with `luac -p`
  and executed by an optional regression test. `luarocks:` adapter is
  follow-up work.

## Ruby — `LS-RUBY-*`

- Crate `crates/astra-codegen-ruby` emits Ruby source with `AstraRT` wrappers,
  struct classes, enum modules, `case`/`when` match, ordered hashes, and
  foreign modules (a raising stub was rejected instead of silently changing
  behaviour). See the [consolidated type maps](LanguageSurfaces-1.4-TypeMaps.md).
- 41 tests pass after hardening: Option/Result-returning helpers, signed
  wrapping, truncating division, byte-length strings, name hygiene,
  inference-only type rejection, wildcard-order checks, nominal error classes,
  and real foreign-module delegation are covered. Ruby 3.4 was installed for
  this pass, so generated programs are checked with `ruby -c` and executed by
  the interpreter when available. `gem:` adapter and Fiber/Thread lowering are
  follow-up work.

## Java — `LS-JAVA-*`

- Crate `crates/astra-codegen-java` emits Java 21 source into one public final
  class with an embedded runtime (`AstraList`, `AstraMap`, `AstraOption`,
  `AstraResult`), nested struct classes, enum payload classes, switch-expression
  match, native declarations for foreign modules, and a Java `main` wrapper.
- 31 tests pass after hardening, including `javac` compile checks that produce
  class files on this host. Captured helpers, type-aware literals, builtin
  signatures, switch eligibility, reserved names, and `main` validation are
  covered. `maven:` adapter and JNI marshalling are follow-up work.

## WebAssembly — `LS-WASM-*`

See [`LanguageSurfaces-1.4-Wasm.md`](LanguageSurfaces-1.4-Wasm.md). WAT with a
managed linear-memory allocator and mark-sweep GC is emitted and structurally
validated; compiling WAT to `.wasm` needs a wasm toolchain not present here.

## Machine code — `LS-MC-*`

See [`LanguageSurfaces-1.4-MachineCode.md`](LanguageSurfaces-1.4-MachineCode.md).
SSA IR, verifier, target descriptions, textual dumps, and exact machine-code
bytes for constant-return functions are implemented and tested. Full parity,
register allocation, GC stack maps, and object-file formats remain explicit
follow-up work.

## Verification

`cargo test --workspace` passes with zero failures after integration. The
compiler API emits `go-source`/`go-manifest`, `lua-source`/`lua-manifest`,
`ruby-source`/`ruby-manifest`, `java-source`/`java-manifest`, `wat-source`, and
`machine-code` artifacts, all covered by protocol tests.
