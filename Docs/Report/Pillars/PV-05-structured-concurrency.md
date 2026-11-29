# PV-05 — Structured concurrency

**Status:** Partial
**Pillar:** Scoped tasks and channels; no detached tasks or shared mutable state in the portable core; threads and Web Workers.

## Original promise

> Structured concurrency uses scoped tasks and channels.
> — `Docs/archive/Design/V1/README.md` hard invariant 10

> The portable core does not allow shared mutable state between tasks.
> — `Docs/archive/Design/V1/01-language-design.md` §9.3

## What we can currently show

- Native: OS thread per spawn, bounded channels, cooperative cancellation,
  per-task heaps, and a deadlock watchdog.
- JS/TS: eager inline spawn, task scopes, channels, and message passing. The
  generated runtime contains `$enterTaskScope`, `$exitTaskScope`, `$spawn`, and
  `$channel` helpers.
- `Channel<Task<T>>` is rejected with `NS4019`, so a task handle cannot be kept
  past its scope by copying it through a channel.
- The matching tasks/join programs print `hello` on both native and JS.
- Web Workers are explicitly deferred in `spec-v0.1.md` §9.4 (Web/JS is
  "eager inline in v0.1"). The browser mapping is therefore a recorded gap,
  not an implemented feature.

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
`conformance/vision/pv05-detached.ns` uses `Channel.create<Task<i32>>()` to
exercise the enforced form of the detached-task rule.

Note: channel results are handled with explicit `match` instead of postfix `!`
because of the C-backend defect recorded below.

## Gate

1. Native and JS print the same `hello` with no ordering nondeterminism — **passed**.
2. A browser run shows the task executing on a Web Worker — **open**. Spec §9.4
   defers Web Workers; JS spawn is eager inline.
3. The detached-task case is rejected at compile time — **passed** as `NS4019`
   (there is no portable detach syntax to reject directly).
4. Cancellation at scope exit is deterministic on both targets — **open** for
   observable end-to-end behavior. All proof tasks are joined, and JS spawn has
   already run eagerly, so only the codegen/runtime machinery is exercised.

## Open gaps

- Web Worker code generation and browser execution are deferred by the spec.
- The C backend miscompiles postfix `!` error propagation inside a spawn body:
  it emits `NS_Result_Unit_ChannelError` for `main` but `(NS_Unit){ .ok = ... }`
  in the lifted body, so gcc rejects it. The fixtures use `match` instead.
- `channel.send`/`channel.receive` on a full/empty bounded channel panic on JS
  because single-threaded inline tasks cannot make progress; native blocks with
  a watchdog. This is a documented target difference, not portable behavior.

## Task list

- [x] Add the tasks/channels fixture, the joined variant, and the detached-task rejection fixture.
- [x] Compare native and JS/TS stdout for the passing fixture.
- [ ] Add a browser runner that observes Web Worker creation. **Blocked**: Web Workers are deferred by spec §9.4.
- [ ] Verify scope-exit cancellation is deterministic on both targets with unjoined tasks. **Open**.
- [x] Document the Web Worker mapping in the spec: §9.4 already records it as a deferred gap.
- [x] Mark native-only concurrency capabilities as preview in public docs.
- [ ] Record evidence and change status to `Proven`. **Not done**: the pillar remains `Partial`.

## Evidence

- Driver: `node conformance/vision/run-pv05.mjs` (also `npm run conformance:pv05`).
- Report: `conformance/vision/pv05-report.md`. The driver exits 1 because the
  full gate is not met, so it is intentionally not part of `npm run verify`.
- Fixtures: `conformance/vision/pv05-tasks.ns`, `pv05-join.ns`, `pv05-detached.ns`,
  and manifests in `conformance/vision/pv05/`.
- Existing Rust guards: `spawn_capture_task_rejected`, `spawn_result_task_rejected`,
  and CONC-001 tests in `crates/astra-core/src/checker.rs` and
  `crates/astra-codegen-c/tests/emit_c.rs`.

## Release code

`PV-05`. Release target: `1.3.0` (blocked; cannot close until the open gaps above are addressed).
