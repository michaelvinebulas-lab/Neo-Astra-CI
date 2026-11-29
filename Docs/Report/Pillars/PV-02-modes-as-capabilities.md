# PV-02 — Modes as capabilities

**Status:** Proven
**Pillar:** One grammar, compile-time capability layers, least-privileged inference, explainable selection.

## Original promise

> Modes add or remove capabilities. They do not change core syntax or core semantics.
> — `Docs/archive/Design/V1/01-language-design.md` §10.4

> Fluid at development time, deterministic at build time.
> — `Docs/archive/architecture.md` §4.5

## What we can currently show

- `core`, `app`, `web`, `system` are implemented with least-privileged inference and `astra explain`.
- Native-order side-effect rejection (`NS5007`) is verified.
- Public matrix: `core` stable, `app` partial, `web`/`system` preview, `high` planned.
- `conformance/vision/run-pv02.mjs` now proves the same core library under `web` and `system`, snapshots both reason trees, rejects a silent widening with `NS5001`, and checks that web JavaScript carries no system imports.

## Proof program

`conformance/vision/pv02/lib/util.ns` (shared by both consumers):

```ns
module lib.util

pub fn classify(n: i32) -> str {
    if n > 0 { return "positive" }
    return "other"
}
```

`conformance/vision/pv02/web/src/main.ns`:

```ns
@tags(fetch)
module app.web
import { classify } from "lib.util"

pub fn main() {
    println(classify(3))
}
```

`conformance/vision/pv02/system/src/main.ns`:

```ns
@tags(fs)
module app.system
import { classify } from "lib.util"

pub fn main() {
    println(classify(-1))
}
```

A third project, `conformance/vision/pv02/widen/`, attempts a silent widening: a `@requires(core)` module that imports a `system` function without an explicit boundary.

## Gate

1. `astra check <web|system> --json` (which calls `check_project`) resolves `web` and `system` modes from the same `lib.util` without changing its source.
2. `astra explain` prints a reason tree naming the exact source tags that forced each mode.
3. The widening case fails with the documented mode diagnostic (`NS5001`/`NS5006` family), not a silent build.
4. The generated JS for `pv02/web/src/main.ns` contains no system capability imports.

## Work implied

1. Build the three-file fixture and an expected-explanation snapshot.
2. Verify that `app` and `web`/`system` claims in public docs match the checker, or narrow the claims.
3. Record any capability that is accepted but not enforced as a gap under this code.

## Task list

- [x] Add the core library, web consumer, system consumer, and widening fixture.
- [x] Run `check_project` and confirm the same library resolves under both modes.
- [x] Snapshot `astra explain` reason trees for web and system.
- [x] Verify the widening case fails with the documented `NS5001`/`NS5006` diagnostic.
- [x] Verify generated JS for the web consumer contains no system capability imports.
- [x] Reconcile the public mode matrix with what the checker actually enforces.
- [x] Record evidence and change status to `Proven`.

## Evidence

- Driver: `node conformance/vision/run-pv02.mjs` (also exposed as `npm run conformance:pv02`).
- Report: `conformance/vision/pv02-report.md`.
- Fixture: `conformance/vision/pv02/` with `lib/util.ns`, `web/`, `system/`, and `widen/`.
- Rust guard: `cargo test -p astra-compiler-api pv02` covers the same library under both modes and the rejected widening.
- The driver also removes `@tags(fetch)` from a copy of the web consumer and verifies that the resolved mode is no longer `web`. The tag, not the frozen snapshot, is what forces the mode.

## Release code

`PV-02`. Release target: `1.3.0`.
