# Neo Astra Language Specification v0.3 (edition 0.3)

**Status:** Planned and normative target for release `1.8.0`; not yet
implemented. `spec-v0.1.md` remains normative for `edition = "0.1"` and
`spec-v0.2.md` for `edition = "0.2"` until 1.8 ships.
**Date:** 2026-11-30
**Decision source:** [`Report/Engine-1.8.md`](Report/Engine-1.8.md)
**Prerequisites:** 1.7.0 (C++/ASM/Python targets and interop; deferred backlog,
including `MutSlice<T>` and pointer/slice iteration).
**Freeze note:** This document is a planned contract. Do not implement against
it until the 1.8 planning gate is green. Feature text is written in normative
MUST/SHOULD/MAY form so it can be promoted to frozen status unchanged.

## 0. Scope

### 0.1 What edition 0.3 is

Edition `0.3` adds two coordinated feature sets:

- **OOP-style organization**: `impl` methods with `self`, lexical references,
  traits with static dispatch, opt-in `dyn Trait`, and `init`/`drop` hooks.
- **ECS data model**: `@component` metadata, typed `@system` parameters with
  `Query<...>`, engine-owned storage, and `@repr(c)` layout.

All new syntax is edition-gated. Edition `0.3` builds on edition `0.2`; it does
not deprecate or rewrite any `0.2` spelling.

### 0.2 What edition 0.3 is not

- It does not add class inheritance, virtual dispatch by default, higher-kinded
  types, specialization, associated types, or blanket trait impls.
- It does not add a general reflection or proc-macro facility.
- It does not put ECS storage or the scheduler thread pool in the compiler.
- It does not change capability modes or `Mode::allows`.
- It does not change the meaning of any edition `0.1` or `0.2` program.

### 0.3 Compatibility

- A missing `edition` field still means `"0.1"`. `"0.3"` MUST be declared
  explicitly in `core.json` / `core.toml`.
- `astra migrate` MUST support `--to 0.3` without rewriting semantics.
- The frozen `0.1` and `0.2` conformance corpora MUST remain valid unchanged.
- Manifest key ownership from `spec-v0.1.md` §12 is unchanged. Edition-0.3
  build metadata (engine ABI version, component schema version) belongs in the
  build manifest and the lockfile, never in the package manifest.

## 1. Edition gating

| Construct | Minimum edition |
|---|---|
| `impl` blocks, `self`, method call syntax on user structs | `0.3` |
| `&T` / `&mut T` reference types and lexical borrows | `0.3` |
| `trait`, `impl Trait for T`, `T: Trait` bounds | `0.3` |
| `dyn Trait` | `0.3` |
| `init` / `drop` hooks | `0.3` |
| `@component`, `@system`, `Query<...>`, `@before` / `@after` | `0.3` |
| `@repr(c)` on structs and enums | `0.3` |
| `MutSlice<T>`, pointer/slice iteration | `0.2` with the 1.7.0 surface defined |

An edition-0.3-only construct used under edition `0.1` or `0.2` MUST be
rejected with `NS2008` and a hint naming edition `0.3`.

## 2. OOP-style features

### 2.1 `impl` blocks and methods

```ns
struct User {
    id: u64
    name: str
}

impl User {
    fn greet(self: &User) -> str { ... }
    fn rename(self: &mut User, name: str) { ... }
}
```

- `self` is a contextual keyword, valid only as the first parameter of a
  function inside an `impl` block. A missing or misplaced `self` is `NS4020`.
- A method is a namespaced function with the receiver as its first parameter.
  It MUST NOT add stored fields, a hidden pointer, or any other layout change
  to the receiver type.
- Dispatch is static. A generic method is monomorphized per call site; there is
  no virtual call unless `dyn Trait` is used explicitly.
- Method lookup resolves by receiver type, then generic substitution, then
  trait bounds. No applicable method is `NS4021`.
- Methods follow the visibility of the impl target: a `pub` struct's public
  methods are importable; private methods are module-local (`NS3010` applies).
- Multiple `impl` blocks for the same type are allowed in one module. Two
  methods with the same name and compatible receiver types are a duplicate
  error (`NS3011`).
- Inheritance is not supported: `class`, `extends`, and `super` are not
  keywords. Use composition and enums with `match` for closed variant sets.

### 2.2 References and lexical borrows

- `&T` is a shared borrow; `&mut T` is an exclusive borrow. `&` in type
  position is edition-0.3 syntax; in expression position it remains bitwise
  and.
- Borrows are lexical: a borrow lives until the end of the scope in which it
  is introduced. No explicit lifetime parameters exist in this edition.
- A borrow MUST NOT escape its declaring scope, be stored in a struct, or be
  sent through a channel or `spawn`. Violations are `NS4024`.
- At a given program point, a place may have either one `&mut` borrow or any
  number of `&` borrows, never both.
- `Ptr<T>` is a raw manual pointer and is outside the borrow checker.
  Converting `Ptr<T>` to `&T` or `&mut T` MUST occur inside a manual-memory
  scope in system mode; existing mode gates (`NS5004`) still apply.
- References are boundary-safe values for FFI and scripts only when the
  pointed-to type is boundary-safe under `spec-v0.1.md` §10.

### 2.3 Traits

```ns
trait Drawable {
    fn draw(self: &Self)
}

fn render<T: Drawable>(item: &T) {
    item.draw()
}
```

- A trait declares method signatures only; it MUST NOT contain stored data.
- `impl Trait for Type` provides the methods. An impl MUST be in the same
  module as either the trait or the type. Two overlapping impls are `NS4025`.
- A bound `T: Trait` makes the trait's methods available on `T`; an
  unsatisfied bound is `NS4022`.
- Dispatch is static by default: bounds are resolved at monomorphization.
- Not in this edition: higher-kinded types, specialization, associated types,
  blanket impls, and supertraits.
- Trait requirements do not change capability modes. A trait method that uses
  system facilities still needs an explicit mode boundary.

### 2.4 `dyn Trait`

```ns
fn draw_all(items: &[&dyn Drawable]) { ... }
```

- `dyn Trait` is an explicit, opt-in trait object. It MUST NOT be implied by a
  generic bound.
- Only object-safe traits may be used as `dyn Trait`; a trait with a generic
  method or a `Self`-returning signature is rejected with `NS4023`.
- The representation is two words (data pointer plus vtable pointer) with a
  defined C ABI. Vtable symbols MUST be stable across compilation units and
  shared libraries; `@export_as` governs their external names.
- A backend that cannot provide this representation MUST reject `dyn Trait`
  with `NS8026` rather than emulate it.
- A trait object is GC-managed by default. Placing one in manual storage needs
  an explicit manual-memory scope in system mode and obeys `NS6002`.

### 2.5 `init` and `drop`

- `init` is an optional constructor hook called once when an owned value is
  created. It MUST NOT escape a reference to the value being initialized.
- `drop` is an optional hook called deterministically when an owned value
  leaves scope, in reverse order of initialization.
- `drop` is valid only on types that own a resource. Raw `Ptr<T>` MUST NOT
  implement `drop`; freeing a raw pointer remains an explicit `Memory.free`
  call under `spec-v0.1.md` §8.4. Violations are `NS6003`.
- A type with a `drop` hook MUST NOT be copied unless it declares an explicit
  ownership policy; implicit copying of an owning value is `NS4001`.

## 3. ECS features

### 3.1 `@component` and metadata

```ns
@component
@repr(c)
struct Position {
    x: f32
    y: f32
}
```

- `@component` is valid only on a struct. Other targets are `NS2020`.
- The compiler generates compile-time metadata: stable type id, size,
  alignment, field names, types and offsets, and a managed/POD classification.
- The type id MUST be a hash of the qualified type name plus a component
  schema version. It MUST NOT be a pointer identity or per-compilation
  counter, so shared libraries and hot reload agree.
- A component containing a GC-managed field (`str`, bytes, dynamic array, map,
  channel, task, or a struct containing them) is classified managed. Such a
  component MUST NOT be placed in manual storage; attempts are `NS6004`.
- `Serialize` and `Inspect` are the fixed derive set available from this
  metadata. A general derive/proc-macro mechanism is out of scope.

### 3.2 Storage contract

- Storage is owned by the engine library, not the compiler. Archetype,
  sparse-set, or another strategy MAY be chosen per target.
- The language guarantees the layout contract of `@repr(c)` components and
  the semantics of `Query<...>`; it does not guarantee one storage strategy.
- Query iteration order is unspecified, or entity-id sorted where the engine
  chooses to promise more. Programs MUST NOT depend on iteration order unless
  they declare an explicit `@before` / `@after` constraint.
- Targets that cannot support a declared component layout or query construct
  MUST reject with `NS8026`.

### 3.3 Typed systems and scheduling

```ns
@system
fn move_all(q: Query<(mut Position, Velocity)>, dt: Time) {
    for p in q { ... }
}
```

- `@system` is valid only on a function. Its parameter types define its
  access set: `mut T` is a write, `T` is a read, and a resource type such as
  `Time` is an access to that resource.
- Systems with disjoint access sets MAY run in parallel. A system MAY also run
  sequentially; observable results MUST be identical under either choice.
- Overlapping access sets where at least one is a write are a conflict. The
  scheduler MUST serialize conflicting systems.
- `@before` / `@after` add explicit ordering edges between named systems.
- Runtime component ids and other dynamic queries are allowed only through an
  explicitly declared dynamic-query parameter, which forces serial scheduling.
  An undeclared dynamic query is `NS8028`.
- Depending on unspecified query order is `NS8027`.
- A system has no implicit capability privileges: its body obeys the active
  mode and the normal checker rules.

### 3.4 `@repr(c)` and interop

- `@repr(c)` is valid on structs and enums. It fixes field order, alignment,
  and padding to the platform C ABI. An enum uses a `u32` discriminant by
  default, followed by its payload with C alignment.
- A `@repr(c)` component MUST be shareable with `@script:c`, `@script:cpp`
  (1.7 target support), and C/C++/Rust code with no conversion.
- `@repr(c)` composes with `@export_as`; a type that cannot satisfy the C
  layout contract is rejected with `NS8029`.
- Layout and schema versions MUST be recorded in `core.lock.json` so engine
  and plugin builds agree.

## 4. Capability and memory interaction

- Capability modes are unchanged: `core`, `app`, `web`, and `system` keep the
  `Mode::allows` containment relation from `spec-v0.1.md` §10.
- OOP and ECS constructs do not widen or narrow modes. `@system`, `impl`, and
  trait bounds are legal in any mode whose body satisfies the normal rules.
- Manual memory rules are unchanged: `Memory.alloc` requires a manual-memory
  scope in system mode, and managed element types remain forbidden (`NS6002`).

## 5. Backend contract

Every backend (C/native, JavaScript, TypeScript, Wasm, Nova, and the 1.7
C++/ASM/Python targets) MUST declare support for each edition-0.3 construct it
accepts and reject the rest explicitly with `NS8026`. Silent emulation or
semantic drift is forbidden, as required by `spec-v0.1.md` §1.

## 6. Diagnostics

| Code | Meaning |
|---|---|
| `NS2020` | Malformed `impl`, `trait`, `@component`, or `@system` declaration |
| `NS4020` | Invalid `self` parameter in an `impl` method |
| `NS4021` | No method matches the receiver and arguments |
| `NS4022` | Trait bound is not satisfied |
| `NS4023` | `dyn Trait` used with a trait that is not object-safe |
| `NS4024` | Borrow rule violation: escaping borrow or shared/exclusive conflict |
| `NS4025` | Conflicting or duplicate trait impls |
| `NS6003` | `drop` on a raw `Ptr<T>` or a type that owns no resource |
| `NS6004` | Managed component placed in manual storage |
| `NS8026` | Active target does not support the requested 0.3 construct |
| `NS8027` | Order-dependent use of an unspecified query iteration order |
| `NS8028` | Undeclared dynamic query forces unsupported parallel scheduling |
| `NS8029` | Type cannot satisfy the `@repr(c)` layout contract |

Existing codes keep their meanings; in particular `NS8001` remains the general
unsupported-construct diagnostic, `NS8026` is its edition-0.3-specific form,
and `NS5004` remains the manual-memory mode gate.

## 7. Conformance requirements

Before 1.8 ships, the following MUST pass across every target that claims the
feature:

1. Method call, generic method, visibility, and trait-bound cases.
2. Borrow rule reject cases: escaping borrow, `&mut` alias conflict, raw
   pointer conversion outside a manual scope.
3. Component metadata fixture: stable type id across two compilation units,
   `Serialize` / `Inspect` output, managed/POD classification.
4. `@repr(c)` round trip with C, C++, and Rust.
5. Scheduler determinism: the same program with two storage strategies and
   with parallel versus sequential scheduling.
6. `dyn Trait` plugin loaded from a shared library where the target supports
   it; explicit `NS8001` rejection where it does not.
7. Edition compatibility: the frozen `0.1` and `0.2` corpora remain green.

## 8. Implementation order

The design document [`Report/Engine-1.8.md`](Report/Engine-1.8.md) records the
staging order and exit criteria: foundation (`impl`/references/`MutSlice`),
component metadata and `@repr(c)`, scheduling, traits, then `dyn Trait` last.
