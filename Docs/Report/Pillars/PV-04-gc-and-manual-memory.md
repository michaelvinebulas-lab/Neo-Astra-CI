# PV-04 — GC + manual memory

**Status:** Proven
**Pillar:** Managed core by default; explicit manual memory in `system`; JS rejects manual memory.

## Original promise

> GC by default, manual memory by choice.
> — `Docs/archive/Design/V1/03-runtime-and-memory.md`

> Portable code must not be able to observe when memory is reclaimed.
> — `Docs/archive/architecture.md` §6.2

## What we can currently show

- The C17 backend has a managed arena, precise root frames, mark-sweep GC with
  stress mode, boundary pinning, `Memory.alloc`/`free`, pointer `read`/`write`,
  and `Region`.
- JS/TS reject manual-memory scopes through `manualMemoryScopes` in `ModuleIr`
  with `NS8003` and emit no artifacts.
- Manual memory infers `system` mode; the managed program stays in `app` mode.
- `ASTRA_GC_STRESS=1` produces identical output to a normal run on both managed
  and manual native programs.
- The §8.4 element boundary rejects a GC-managed pointee with `NS6002` on every
  target before code generation.

## Proof program

`conformance/vision/pv04-managed.ns`:

```ns
module app.main

pub fn main() {
    let values = [1, 2, 3]
    println(values[1])
}
```

`conformance/vision/pv04-manual.ns` (pinned against `spec-v0.1.md` §8.4):

```ns
module app.manual

pub fn main() {
    {@memory:manual;
        let buf = Memory.alloc<i32>(2)
        buf.write(0, 2)
        println(buf.read(0))
        Memory.free(buf)
    }
}
```

`conformance/vision/pv04-ns6002.ns` allocates `Memory.alloc<str>(1)` inside the
manual scope and must be rejected. The JS/TS rejection uses the same manual
source as the native success case, so there is no second copy to drift.

Note: this implementation's `Memory.alloc<T>` returns `Ptr<T>` directly (not a
fallible result), so the proof does not use postfix `!`. `defer` is available but
not required; `Memory.free` remains explicit.

## Gate

1. Managed and manual programs print the same result (`2`) on their allowed targets.
2. `js` and `ts` builds of the manual program fail with `NS8003` and no emitted artifacts.
3. The GC stress run produces identical output to the normal run.
4. A manual allocation whose element type holds GC-managed references is rejected
   with `NS6002` (spec §8.4). This is the concrete boundary rule; the earlier
   wording about a managed function holding a raw pointer was not a distinct
   diagnostic in this implementation.

## Task list

- [x] Pin the manual-memory syntax against `spec-v0.1.md` §8.4.
- [x] Add the managed and manual fixtures with matching observable output.
- [x] Add the JS/TS manual-memory rejection fixture.
- [x] Run the GC stress variant and diff against the normal run.
- [x] Verify the `NS6002` element-type boundary with a fixture.
- [x] Add a memory behavior matrix to conformance: managed/manual x target x stress.
- [x] Record evidence and change status to `Proven`.

## Evidence

- Driver: `node conformance/vision/run-pv04.mjs` (also `npm run conformance:pv04`).
- Report: `conformance/vision/pv04-report.md`.
- Fixtures: `conformance/vision/pv04-managed.ns`, `pv04-manual.ns`, `pv04-ns6002.ns`,
  and `conformance/vision/pv04/{managed,manual,ns6002}/`.
- Existing Rust guards: `manual_memory_pointer_access_runs` and the `NS6002`
  checker tests in `crates/astra-codegen-c/tests/emit_c.rs` and
  `crates/astra-core/src/checker.rs`.
- `scripts/ci.mjs` already runs the C conformance tests with `ASTRA_GC_STRESS=1`;
  the driver adds an end-to-end stress diff for both managed and manual programs.
- Negative control: the managed program builds for JS without `NS8003`, so the
  rejection is tied to the explicit manual scope rather than to every build.

## Release code

`PV-04`. Release target: `1.3.0`.
