# Engine Features 1.8 (OOP + ECS)

**Status:** Design accepted for planning; the normative language contract is
[`spec-v0.3.md`](../spec-v0.3.md).
**Target release:** 1.8.0, shipping with edition `0.3`.
**Date:** 2026-11-30
**Depends on:** 1.7.0 target matrix expansion and deferred backlog
(`MutSlice<T>`, pointer/slice iteration, C++/ASM/Python targets and interop).
**Supersedes:** the earlier "ECS as a library only, tiny hooks" position. The
storage half of that position is retained; the compiler-awareness half is not.

## 1. Summary

OOP-style features and ECS are not rivals. They do different jobs:

- **OOP-style features organize APIs and behavior**: methods, interfaces,
  resources, tools, and plugin points.
- **ECS organizes game data and simulation**: many entities updated in bulk.

The design makes ECS the engine's core data model and gives the language the
OOP features needed to write clean engine and gameplay code around it. ECS
storage stays in the engine, chosen per target; the compiler owns only the
layout contract and the query semantics.

## 2. Why the compiler is involved

A plain library cannot expose a system's read/write set to the scheduler
without reflection. Typed system parameters make that set a compile-time fact:

```ns
@system
fn move(q: Query<(mut Position, Velocity)>, dt: Time) { ... }
```

The compiler reads `Query<...>` and the resource parameter types, so the
scheduler can run non-conflicting systems in parallel. This is the strongest
reason for ECS awareness in the compiler. It does **not** require the compiler
to choose archetype versus sparse-set storage, so the backend-divergence
concern is avoided: the language guarantees layout and query semantics, while
the engine owns storage.

`@component` on a struct produces compile-time metadata (stable type id, size,
alignment, field offsets and types, managed/POD classification). Serialization,
editor inspection, and hot reload derive from that metadata rather than from
runtime guesses.

## 3. Decisions

### 3.1 Take most of OOP, but not inheritance

- `impl` blocks with `self` are the base for everything else. Methods are
  statically dispatched, monomorphized for generics, and must never change a
  struct's memory layout.
- Traits/interfaces with bounds are required for a public engine: plugin
  authors must be able to write generic code against engine types without
  knowing the concrete implementation. Static dispatch is the default.
- `dyn Trait` is opt-in and explicitly creates a vtable pointer. Runtime
  polymorphism is useful for editor tools and plugins; code that does not use
  it pays nothing. Object safety and cross-library vtable symbols are part of
  the contract.
- Real references (`&T` / `&mut T`) with a simple lexical borrow rule. `self`
  without a mutable reference is awkward, and the read/write rules the ECS
  scheduler needs depend on it. No explicit lifetimes in this release.
- `init` and `drop` hooks matter on the `@memory(manual)` side. `Memory.free`
  stays explicit for raw `Ptr<T>`; `drop` owns resources through a wrapper
  type, so the deterministic-free story is not doubled.
- Composition over inheritance; enums plus `match` for closed sets of
  variants. No `class`, `extends`, or virtual inheritance.

### 3.2 ECS: language hooks, engine-owned storage

- `@component` on a struct generates metadata with a stable type id. The id is
  a hash of the qualified name plus a schema version, never a pointer identity,
  so shared libraries and hot reload agree.
- Components are classified as POD/manual-safe or GC-managed. `Memory.alloc<T>`
  forbids managed element types (`NS6002`), so a target that stores components
  in manual memory must reject managed components explicitly.
- `@system` parameters define the access set. Resources such as `dt: Time`
  count as accesses too. Explicit `@before` / `@after` express dependencies;
  a declared dynamic-query escape hatch opts out of parallel scheduling.
- Query iteration order is unspecified (or entity-id sorted) so archetype and
  sparse-set storage both comply without changing observable results.
- `@repr(c)` lets C, C++, and Rust code share component layouts with Neo Astra
  scripts with no conversion. It composes with `@export_as`.
- Supporting features: `MutSlice<T>`, pointer/slice iteration, and a fixed
  derive set (`Serialize`, `Inspect`) generated from metadata. A general
  proc-macro/reflection system is deliberately out of scope.

## 4. Non-goals for 1.8

- Class inheritance, virtual methods, and multiple inheritance.
- Higher-kinded types, specialization, associated types, and blanket trait
  impls.
- A general compile-time reflection or proc-macro facility.
- Compiler-owned ECS storage or a compiler-owned scheduler thread pool.
- Any change to the capability modes (`core`, `app`, `web`, `system`) or to the
  `Mode::allows` containment relation.
- Any semantic change to edition `0.1` or edition `0.2` programs.

## 5. Responsibility split

| Concern | Owner |
|---|---|
| Method/type checking, borrow rules, trait bounds | Compiler frontend |
| Vtable layout and object safety | Compiler + backend contract |
| Component metadata, query access sets, scheduling hints | Compiler frontend |
| Archetype/sparse-set storage, query execution, threads | Engine library |
| `@repr(c)` layout and C ABI exports | Compiler + backend contract |
| Serialization, editor inspection, hot reload | Derived from compiler metadata |
| Targets that cannot support a construct | Explicit rejection (`NS8026`) |

## 6. Staging

Design all contracts now; implement in this order so each phase is testable.

1. **Foundation:** `impl`/`self`, lexical references, `MutSlice<T>` and slice
   iteration. Exit: method and borrow conformance passes on every target.
2. **Component metadata:** `@component`, stable type ids, `@repr(c)`, fixed
   derive set. Exit: C/C++/Rust round-trip test and editor-inspection fixture.
3. **Scheduling:** `@system`, `Query<...>`, access sets, ordering annotations,
   dynamic-query escape hatch. Exit: determinism proof with two storage
   strategies.
4. **Traits:** declarations, impls, bounds, coherence, static dispatch. Exit:
   plugin generic-code fixture.
5. **`dyn Trait`:** object safety, vtable ABI, cross-library test. Exit: plugin
   loaded from a shared library on every target that claims support, with
   explicit `NS8026` rejection elsewhere.

## 7. Risks and mitigations

- **ABI drift:** pin vtable and component layouts with a schema version
  recorded in `core.lock.json`; bumping it is an incompatible change.
- **Borrow rules versus raw pointers:** keep `Ptr<T>` raw and outside the
  borrow checker; conversion to `&T`/`&mut T` requires an explicit manual-memory
  scope and system mode.
- **Determinism across storage strategies:** define query order as unspecified;
  forbid order-dependent constructs unless the system declares an explicit
  ordering constraint.
- **Backend divergence:** every backend must declare support for each 0.3
  construct or reject with `NS8001`; silent emulation is forbidden.
- **Scope creep:** traits and `dyn Trait` are last; cut them before shipping if
  parity evidence is not green.

## 8. Open questions

- Whether to allow associated types once plugin fixtures demand them (likely a
  1.9 decision, not 1.8).
- Whether `@before`/`@after` is sufficient or a staged scheduler is needed.
- Exact vtable symbol mangling across Windows DLLs, Wasm, and JS/TS.

## 9. Relationship to 1.7 and V2

1.7 delivers the target matrix (C++, ASM, Python targets and interop) and the
former deferred backlog, including `MutSlice<T>` and pointer/slice iteration,
which are prerequisites for this design. 1.8 is edition `0.3` and is additive:
edition `0.1` and `0.2` programs must remain valid. The V2 orchestrator rewrite
stays an independent, unversioned track; it does not gate 1.7 or 1.8.
