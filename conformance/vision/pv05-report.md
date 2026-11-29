# PV-05 evidence report (partial)

Generated: 2026-11-29T13:04:20.027Z
Sources: `conformance/vision/pv05-tasks.ns`, `pv05-join.ns`, and `pv05-detached.ns`.
Manifests: `conformance/vision/pv05/{tasks,join,detached}/`.
Compiler: `<repo>/target/debug/astra-compiler.exe` (set as `ASTRA_COMPILER_BIN` when present).

## Implemented-subset checks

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

## Open gaps (pillar not proven)

- Web Workers are not generated: spec-v0.1 §9.4 defers them; JS spawn is eager inline. Gate 2 cannot pass.
- C backend miscompiles postfix `!` error propagation inside a spawn body (NS_Result_Unit_* vs NS_Unit); fixtures handle channel results with explicit `match` instead.
- Scope-exit cancellation has no observable end-to-end diff: all proof tasks are joined, and JS spawn has already run eagerly. Only the runtime/codegen machinery is exercised.

## Verdict

PARTIAL — the implemented scoped-task/channel subset is consistent across native and JS, and detached task handles are rejected with NS4019. Web Worker execution, cross-target cancellation of unjoined tasks, and C-backend `!` propagation in spawn bodies remain open, so PV-05 is not Proven.
