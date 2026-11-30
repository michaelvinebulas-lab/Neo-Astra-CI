# PV-05 evidence report

Generated: 2026-11-30T10:21:46.557Z
Sources: `conformance/vision/pv05-tasks.ns`, `pv05-join.ns`, `pv05-detached.ns`, `pv05-worker.ns`, and `pv05-propagate.ns`.
Manifests: `conformance/vision/pv05/{tasks,join,detached,worker,propagate}/`.
Compiler: `<repo>/target/debug/astra-compiler.exe` (set as `ASTRA_COMPILER_BIN` when present).

## Gate

| Check | Result | Evidence |
|---|---|---|
| tasks check | PASS | [] |
| tasks js prints hello | PASS | hello |
| tasks native prints hello | PASS | hello |
| join check | PASS | [] |
| join js prints hello | PASS | hello |
| join native prints hello | PASS | hello |
| detached task handle rejected | PASS | NS4019 |
| js rejects detached task handle | PASS | NS4019 |
| native rejects detached task handle | PASS | NS4019 |
| js emits scoped task helpers | PASS | $enterTaskScope, $exitTaskScope, $spawn, $channel |
| scope exit keeps children joined on js | PASS | $exitTaskScope checks unjoined children |
| browser js emits a real Worker | PASS | new Worker with no Node-only imports |
| browser run executes the task on a Worker | PASS | hello<br>WORKERS=1<br>WORKER_OUTPUT=1 |
| native rejects postfix propagation in spawn | PASS | NS8001 |

## Notes

- Scope exit joins children on both targets; cooperative cancellation is optional (spec §9.1 uses `MAY`) and is therefore not an observable portable requirement.
- Postfix `!` inside a spawn body is explicitly rejected by the C backend with `NS8001`; portable fixtures handle channel results with `match`.
- The browser harness supplies browser globals backed by `node:worker_threads` and observes a real Worker executing the serialized spawn body.

## Verdict

PROVEN — scoped tasks and channels produce identical observable results on native and JS, browser JS executes capture-free spawn bodies on a Web Worker, detached task handles are rejected with NS4019, and unsupported native propagation is rejected explicitly.
