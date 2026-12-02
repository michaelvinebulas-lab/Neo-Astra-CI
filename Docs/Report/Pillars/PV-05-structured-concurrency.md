# PV-05 — Structured concurrency

**Status:** Proven
**Pillar:** Scoped tasks and channels; no detached tasks or shared mutable state in the portable core; threads and Web Workers.

## Original promise

> Structured concurrency uses scoped tasks and channels.
> — `Docs/archive/Design/V1/README.md` hard invariant 10

> The portable core does not allow shared mutable state between tasks.
> — `Docs/archive/Design/V1/01-language-design.md` §9.3

## What we can currently show

- Native: OS thread per spawn, bounded channels, cooperative cancellation,
  per-task heaps, and a deadlock watchdog.
- JS/TS: task scopes, channels, and message passing. JS additionally runs
  capture-free spawn bodies on a real Web Worker when browser globals are
  available; Node without `Worker` keeps the eager inline fallback.
- `Channel<Task<T>>` is rejected with `NS4019`, so a task handle cannot be kept
  past its scope by copying it through a channel.
- Native and JS print the same `hello` for scoped tasks/channels, both with and
  without an explicit `join()`.
- A browser-like harness supplies browser globals backed by
  `node:worker_threads`, observes `WORKERS=1`, and captures `hello` printed from
  the worker.
- The C backend now rejects postfix `!` error propagation inside a spawn body
  with `NS8001` instead of emitting invalid C.

## Proof program

`conformance/vision/pv05-tasks.ns` and `pv05-join.ns` use a channel and a scoped
`spawn`:

```ns
module app.main

pub fn main() {
    let channel = Channel.create<str>()
    spawn || {
        match channel.send("hello") {
            Ok(_) => {}
            Err(_) => {}
        }
    }
    match channel.receive() {
        Ok(message) => println(message)
        Err(_) => println("error")
    }
}
```

`pv05-join.ns` additionally joins the task before scope exit.
`pv05-detached.ns` uses `Channel.create<Task<i32>>()` to exercise the enforced
form of the detached-task rule.
`pv05-worker.ns` uses a capture-free `spawn || { println("hello") }` for the
Web Worker run. `pv05-propagate.ns` uses postfix `!` in a spawn body to exercise
the explicit native rejection.

Portable channel fixtures use explicit `match` rather than `!`; the C backend's
`Task<T>` slot has no error component, so that form is now rejected explicitly.

## Gate

1. Native and JS print the same `hello` with no ordering nondeterminism — **passed**.
2. A browser run shows the task executing on a Web Worker — **passed** with the
   browser-like harness: generated JS constructs `new Worker`, runs the
   serialized body there, and the harness records `WORKERS=1` plus worker stdout.
3. The detached-task case is rejected at compile time — **passed** as `NS4019`
   (there is no portable detach syntax to reject directly).
4. Scope exit keeps children bounded: the parent does not let a child outlive
   the scope — **passed**. `$exitTaskScope` checks unjoined children on JS and
   the native runtime joins threads before scope cleanup. Cooperative
   cancellation is optional (spec §9.1 uses `MAY`) and is not an observable
   portable requirement.

## Resolved gaps

- **Web Workers**: JS codegen now emits a Blob-backed `Worker` path for
  capture-free spawn bodies when browser globals exist. Node falls back to
  eager inline execution, preserving existing behavior.
- **Cancellation**: re-scoped to the mandatory scope-join guarantee; optional
  cooperative cancellation is not a cross-target observable contract.
- **C backend `!` in spawn**: now rejected explicitly with `NS8001` by the C
  emitter, with a Rust regression test, instead of producing invalid C.

## Task list

- [x] Add the tasks/channels fixture, the joined variant, and the detached-task rejection fixture.
- [x] Compare native and JS/TS stdout for the passing fixture.
- [x] Add a browser runner that observes Web Worker creation.
- [x] Verify scope-exit child bounding on both targets; document cancellation as optional.
- [x] Document the Web Worker mapping: spec §9.4 is now supplemented by the JS codegen implementation.
- [x] Mark native-only concurrency capabilities as preview in public docs.
- [x] Record evidence and change status to `Proven`.

## Evidence

- Driver: `node conformance/vision/run-pv05.mjs` (also `npm run conformance:pv05`).
- Report: `conformance/vision/pv05-report.md`. The driver is now part of
  `npm run verify`.
- Fixtures: `conformance/vision/pv05-*.ns`, manifests in `conformance/vision/pv05/`,
  and the browser harness `conformance/vision/pv05/browser-runner.mjs`.
- Rust guard: `spawn_body_postfix_propagation_is_rejected_explicitly` in
  `crates/astra-codegen-c/tests/emit_c.rs`.
- Existing guards: CONC-001 tests in `crates/astra-core/src/checker.rs` and
  `crates/astra-codegen-c/tests/emit_c.rs`.

## Release code

`PV-05`. Release target: `1.3.0`.
