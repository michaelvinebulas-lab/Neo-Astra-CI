# Language Suite 1.5

**Status:** Planning started. No 1.5 gate has been run or claimed yet.
**Baseline:** `work/1.4-language-surfaces` at `c96092d`, which already contains
released `master` (`148ae1a`) plus the Rust, Go, Lua, Ruby, Java, Wasm, and
first-party machine-code surfaces.
**Task list:** [`../todo.md`](../todo.md) section `1.5.0`, codes `SUITE-01` …
`SUITE-07`.
**Workflow:** continue on this branch; merge `master` into it after each landed
slice. Do not create a parallel 1.5 branch.

## Why this document exists

`1.3.0` proved the vision pillars. `1.4` added more language surfaces. `1.5`
makes the mode, tag, dependency, package, standard-library, ABI, and tooling
story complete and consistent **across every target**, rather than leaving each
surface as an isolated feature that works only on its own backend.

`high` mode remains reserved for `1.6.0`.

## Target baseline inherited from 1.4

The 1.5 matrix must include all of these, not just the 1.3 set:

- Native and C (`native`, `c`)
- JavaScript and TypeScript (`js`, `ts`)
- Rust (`rust`)
- Go (`go`)
- Lua (`lua`)
- Ruby (`ruby`)
- Java (`java`)
- WebAssembly (`wasm`, `wasm-web`, `wasm-wasi`)
- First-party machine code (`mc`, `mc-x86_64`, `mc-aarch64`)
- Nova as the development interpreter

Any item that says “every target” below means this full list. An item that is
not supported on a target must fail with a stable diagnostic and be recorded in
the target/mode matrix; silent degradation is a defect.

## Suite map

| Code | Area | Gate summary |
|---|---|---|
| `SUITE-01` | Mode matrix | Every mode/target pair is `PASS` with evidence or `UNSUPPORTED` with a stable code. |
| `SUITE-02` | Tags and inference | `@requires`/`@tags` enforced across modules and packages; full `astra explain` reasons. |
| `SUITE-03` | NoPM suite | All adapters, lockfile parity, registries, workspaces, CLI/playground parity. |
| `SUITE-04` | Standard library | Shared API with target-specific unsupported subsets made explicit. |
| `SUITE-05` | API/ABI | Versioned compiler boundary, deterministic artifacts, FFI ownership/encoding. |
| `SUITE-06` | Tooling | LSP/formatter/explain/plugin/playground parity and green public gates. |
| `SUITE-07` | Exit gate | Evidence and red-team break/fix loop for every checkbox. |

## Current state

- [x] Expanded the six-line 1.5 queue into `SUITE-01` … `SUITE-07`.
- [x] Synced this branch from `master` so the expanded task list is present here.
- [ ] Populate the SUITE-01 target/mode matrix from actual compiler behaviour.
- [ ] Triage the red-team breaker and auditor findings now running against this baseline.
- [ ] Apply fixes centrally, then record evidence against each suite code.
- [ ] Keep merging `master` into this branch after each landed slice.

## Evidence rules

1. A checkbox is not done because a feature exists. It needs a committed driver,
   fixture, report, or generated matrix.
2. Every positive gate needs a negative control that fails for the right reason.
3. Every unsupported combination must be an explicit diagnostic, never silence.
4. Public claims stay sanitized and go through the `source` branch PR; private
   history is never pushed to public `origin`.
5. Real gaps stay in `../todo.md` under their suite code.
