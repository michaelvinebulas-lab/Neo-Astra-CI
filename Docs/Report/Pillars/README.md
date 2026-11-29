# Vision pillars

**Status:** Active proof backlog. One file per pillar, worked through one at a time.

This folder turns the founding idea into executable proofs. Each file records:

- the original promise, quoted from the founding record;
- what the tree can currently show, and an honest status;
- a concrete `.ns` / manifest proof program and the exact commands that run it;
- the gate that must pass before the pillar is called proven;
- a release code used to track it in the queue.

The codes are `PV-01` … `PV-09`. They are stable identifiers, **not** version commitments. A release slot is assigned when the proof is scheduled.

## Conformance cases

- [`PV-01` — one semantic contract](../../../conformance/vision/pv01-contract.ns): frozen stdout in
  [`pv01-contract.expected`](../../../conformance/vision/pv01-contract.expected), driver
  [`run-pv01.mjs`](../../../conformance/vision/run-pv01.mjs), and captured evidence
  [`pv01-report.md`](../../../conformance/vision/pv01-report.md).
- [`PV-02` — modes as capabilities](../../../conformance/vision/pv02/): shared
  [`lib/util.ns`](../../../conformance/vision/pv02/lib/util.ns), web/system consumers,
  a widening fixture, frozen reason trees, driver
  [`run-pv02.mjs`](../../../conformance/vision/run-pv02.mjs), and captured evidence
  [`pv02-report.md`](../../../conformance/vision/pv02-report.md).
- [`PV-03` — semantic policies](../../../conformance/vision/pv03-policy.ns): frozen
  [`pv03.explain.txt`](../../../conformance/vision/pv03.explain.txt), three policy
  manifests in [`pv03/`](../../../conformance/vision/pv03/), driver
  [`run-pv03.mjs`](../../../conformance/vision/run-pv03.mjs), and captured evidence
  [`pv03-report.md`](../../../conformance/vision/pv03-report.md).
- [`PV-04` — GC + manual memory](../../../conformance/vision/pv04-managed.ns): managed,
  manual, and boundary sources with manifests in
  [`pv04/`](../../../conformance/vision/pv04/), driver
  [`run-pv04.mjs`](../../../conformance/vision/run-pv04.mjs), and captured evidence
  [`pv04-report.md`](../../../conformance/vision/pv04-report.md).
- [`PV-05` — structured concurrency](../../../conformance/vision/pv05-tasks.ns):
  tasks/join/detached sources with manifests in
  [`pv05/`](../../../conformance/vision/pv05/), driver
  [`run-pv05.mjs`](../../../conformance/vision/run-pv05.mjs), the browser harness
  [`browser-runner.mjs`](../../../conformance/vision/pv05/browser-runner.mjs), and captured evidence
  [`pv05-report.md`](../../../conformance/vision/pv05-report.md).

## Index

| Code | Pillar | Status | Release target |
|---|---|---|---|
| `PV-01` | One semantic contract | Proven | `1.2.0` |
| `PV-02` | Modes as capabilities | Proven | `1.3.0` |
| `PV-03` | Semantic policies | Proven | `1.3.0` |
| `PV-04` | GC + manual memory | Proven | `1.3.0` |
| `PV-05` | Structured concurrency | Proven | `1.3.0` |
| `PV-06` | Polymorphic FFI | Partial | `1.3.0` |
| `PV-07` | NoPM | Partial | `1.3.0` |
| `PV-08` | Nova parity | Unproven | `1.3.0` |
| `PV-09` | Explainability | Strong-ish | `1.3.0` |

## Rules

1. A pillar is not “done” because a feature exists. It is done when its proof program passes on every target the promise names.
2. Do not add a new `.ns` feature to a pillar file. These documents test the contract; `spec-v0.1.md` / `spec-v0.2.md` define the language.
3. When a proof passes, update its status, record the evidence, and add a link to the conformance case.
4. When a proof fails because of a real gap, the gap goes into `Docs/todo.md` under the pillar code, not into a vague “later” list.

## Relationship to releases

`1.2.0` (browser playground) was the first **frontend/tooling** proof. It closed `PV-01` and covered part of `PV-07` and `PV-09`. `1.3.0` is the pillar release: the remaining codes are taken up in order, one proof at a time, and a code is closed only when its gate passes on every named target. See [`../Playground-v1.2.md`](../Playground-v1.2.md) for the prior release and `Docs/todo.md` for the active queue.
