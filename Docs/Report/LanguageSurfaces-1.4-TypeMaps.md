# Neo Astra 1.4 — consolidated type mapping

This document is the single place to look up how the 1.4 backends spell Neo
Astra types. The tables describe the **declared AST/HIR type** mapping in each
backend; dynamic backends additionally use checker annotations (`Sem`) to pick
runtime helpers. Unsupported types are rejected with stable `NS8001`/`NS8021`
diagnostics rather than silently degraded.

## Primitive and scalar types

| Astra | Rust | Go | C / native | Java | Lua | Ruby |
|---|---|---|---|---|---|---|
| `i8` | `i8` | `int8` | `int8_t` | `Byte` | dynamic integer | dynamic `Integer` |
| `i16` | `i16` | `int16` | `int16_t` | `Short` | dynamic integer | dynamic `Integer` |
| `i32` | `i32` | `int32` | `int32_t` | `Integer` | dynamic integer | dynamic `Integer` |
| `i64` | `i64` | `int64` | `int64_t` | `Long` | dynamic integer | dynamic `Integer` |
| `u8` | `u8` | `uint8` | `uint8_t` | `Integer` | dynamic integer | dynamic `Integer` |
| `u16` | `u16` | `uint16` | `uint16_t` | `Integer` | dynamic integer | dynamic `Integer` |
| `u32` | `u32` | `uint32` | `uint32_t` | `Long` | dynamic integer | dynamic `Integer` |
| `u64` | `u64` | `uint64` | `uint64_t` | `Long` | dynamic integer | dynamic `Integer` |
| `usize` | `usize` | `uint` | `size_t` | `Long` | dynamic integer | dynamic `Integer` |
| `isize` | `isize` | `int` | `intptr_t` | `Long` | dynamic integer | dynamic `Integer` |
| `f32` | `f32` | `float32` | `float` | `Float` | dynamic number | dynamic `Float` |
| `f64` | `f64` | `float64` | `double` | `Double` | dynamic number | dynamic `Float` |
| `bool` | `bool` | `bool` | `bool` | `Boolean` | dynamic boolean | dynamic `true`/`false` |
| `char` | `char` | `rune` | `uint32_t` | `Character` | dynamic string/number | dynamic 1-char `String` |
| `str` | `String` | `string` | `NS_Str` | `String` | Lua string | Ruby `String` |
| `bytes` | `Vec<u8>` | `[]byte` | `NS_Bytes` | `byte[]` | byte table / string | byte `Array` |
| `()` / unit | `()` | `struct{}` | `NS_Unit` | `Void` | `nil` | `nil` |

## Composite and nominal types

| Astra | Rust | Go | C / native | Java | Lua | Ruby |
|---|---|---|---|---|---|---|
| `[T]` | `Vec<T>` | `[]T` | `NS_Vec` / `T*` + len | `AstraList<T>` | table | `Array` |
| `[T; N]` | `[T; N]` | `[N]T` | fixed buffer | `AstraList<T>` | table | `Array` |
| `{K: V}` | `astra_rt::OrderedMap<K, V>` | `map[K]V` (see note) | ordered map representation | `AstraMap<K, V>` | ordered table with key/value arrays | insertion-ordered `Hash` |
| `(A, B, …)` | Rust tuple | `struct { F0 … }` | `NS_Tuple*` | `AstraTuple2/3/4` | table | `AstraRT::Tuple*` / array |
| `Option<T>` | `Option<T>` | `astraOption[T]` | `NS_Option_*` | `AstraOption<T>` | tagged `Astra` table | `AstraRT::Option` |
| `Result<T, E>` | `Result<T, E>` | `astraResult[T]` | `NS_Result_*` | `AstraResult<T, E>` | tagged `Astra` table | `AstraRT::Result` |
| `ParseIntError`, `OverflowError`, `SliceError`, `ChannelError`, `TaskError` | `astra_rt::*` | `error` | `NS_Error_*` | nested error classes | tagged error table | `AstraRT::AstraError` subclass |
| user `struct` | generated `struct` | generated Go struct | `NS_<prefix><name>` typedef | nested static class | shape table | generated class |
| user `enum` | generated `enum` | tag + value struct | tagged union | nested enum/payload classes | tagged table | module + payload classes |
| type alias | `type` alias | named type or alias | `typedef` | nested alias/comment | annotation only | annotation/comment |
| `Task`, `Channel`, `Ptr`, `Region` | rejected | rejected | manual-memory only | rejected | rejected | rejected |
| function type | rejected | rejected | rejected | rejected | rejected | rejected |

## WebAssembly and machine code

These two targets expose a deliberately narrow first slice. The compiler API
also accepts explicit variants `wasm-web`/`wasm-wasi` and `mc-x86_64`/
`mc-aarch64`; plain `wasm` and `mc` keep their previous defaults (WASI unless
capability mode is `web`, and x86-64 respectively).

| Astra | Wasm (`wat`) | Machine code (`mc`) |
|---|---|---|
| `i32` | `(result i32)` and `(i32.const …)` | `i32` return; 32-bit `mov`/`movz` |
| `i64`, `u*`, `f*`, `str`, composites | rejected `NS8001` | rejected `NS8001` |
| functions with parameters | rejected `NS8001` | rejected `NS8001` |
| integer policy | `wrapping` only, folded as wrapping `i32` | constants only; wrapping operators rejected |

The managed Wasm allocator uses 16-byte-aligned headers and byte-based
`memory.grow` checks. Its marker functions are a mark-bit stub, not a tracing
collector; the evidence doc describes that limitation explicitly.

## JS / TypeScript

The JS/TS path emits untyped JavaScript modules. `codegen-ts` additionally
emits declarations from the same annotations; the runtime representation is:

- integers/floats → JS `number`;
- `str` → JS `string`, `bytes` → `Uint8Array`;
- arrays/fixed arrays → `Array`, maps → insertion-ordered `Map`;
- tuples → arrays (or generated tuple helpers), `Option`/`Result` → tagged
  runtime objects;
- `Task`, `Channel`, `Ptr`, `Region`, manual memory → rejected `NS8001`.

## Notes and current gaps

- Go maps use native `map[K]V` with presence-aware helper wrappers for
  `get`/`contains`/`insert`/index, but **map iteration is rejected with
  `NS8021`** rather than emitted with nondeterministic order. The Go first
  slice also rejects non-literal pattern matching, cross-module generics, and
  error-effect calls that would require multi-value handling. cgo signatures
  accept scalar C types only.
- Lua/Ruby/Java are dynamic or wrapper-based: declared types still drive
  validation, conversion helpers, and which builtin methods are emitted.
- Java numeric literals are type-directed; `i64`/`u32`/`f32` suffixes and
  out-of-range values are handled at annotation time.
- Unsupported builtins are rejected with `NS8021` rather than emitted as
  calls to nonexistent target methods.
