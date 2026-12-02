# PV-03 — Semantic policies

**Status:** Proven
**Pillar:** `math.integers` and `strings.model` are explicit manifest policies, not modes.

## Original promise

> Modes do not rewrite core syntax or core semantics. Semantic policies can change observable behavior, but only when explicitly set in the manifest and recorded in build metadata.
> — `Docs/archive/architecture.md` §3.4

## What we can currently show

- Both policies are specified in `Docs/spec-v0.1.md` and validated by both CLIs with
  `NS9012` on an unknown value.
- `integerPolicy` and `stringsModel` are plumbed through `CompileRequest`,
  `ProjectCheckRequest`, `ProjectCompileRequest`, and the `compiler-client` types.
- Build metadata records both selected policies for JS/TS and native builds.
- `astra explain` is unchanged across all three manifests: policies do not leak
  into capability selection.
- Targets that cannot honor a policy reject with `NS8001` instead of silently
  degrading.

## Backend coverage

| Policy | JS | TS | C / native |
|---|---|---|---|
| `math.integers: wrapping` | Yes (`$i32` wrap helpers) | Yes | Yes (`astra_*` wrap helpers) |
| `math.integers: safe-checked` | Yes (`$checked_i32` traps) | Yes | Rejected explicitly (`NS8001`) |
| `math.integers: arbitrary` | Yes (`BigInt`) | Yes | Rejected explicitly (`NS8001`) |
| `strings.model: utf8` | Yes (UTF-8 byte helpers) | Yes | Yes (pointer + length) |
| `strings.model: native` | Yes (UTF-8 byte contract preserved) | Yes | Yes (platform-native UTF-8 bytes preserved) |

`strings.model` changes representation only where a backend has a choice. Both
values preserve `len()`, `char_count()`, and byte semantics as required by
`spec-v0.1.md` §6.3. Today the backends use one representation for both values;
the selected value is still explicit in the manifest and recorded in metadata.

## Proof program

One source file, three build manifests.

`conformance/vision/pv03-policy.ns` (the same bytes in every project):

```ns
module app.main

pub fn main() {
    let x: i32 = 2147483647
    println(x + 1)
    println("héllo😀".len())
}
```

| Fixture | `math.integers` | `strings.model` | Expected |
|---|---|---|---|
| A | `wrapping` | `utf8` | `-2147483648`, `10` |
| B | `safe-checked` | `utf8` | trap on overflow, policy recorded in build metadata |
| C | `wrapping` | `native` | `-2147483648`, `10` byte length still observable |

A fourth generated case uses `arbitrary` on JS to show `2147483648`, then the
same manifest is built for native and must reject with `NS8001`.

## Gate

1. `astra explain` reports the same mode for A, B, and C — policies did not leak into capability selection.
2. Build metadata records the selected policy in all three runs.
3. Targets that cannot honor a policy reject explicitly instead of silently degrading.
4. `stringsModel` is added to `CompileRequest` / `ProjectCheckRequest` / `compiler-client` types.

## Task list

- [x] Audit every backend for `math.integers` and record a coverage table.
- [x] Audit every backend for `strings.model` and record a coverage table.
- [x] Add `stringsModel` to `CompileRequest`, `ProjectCheckRequest`, and `compiler-client` types if missing.
- [x] Add fixtures A (wrapping/utf8), B (safe-checked/utf8), and C (wrapping/native).
- [x] Verify `astra explain` reports the same mode for all three manifests.
- [x] Verify build metadata records the selected policy in all three runs.
- [x] Verify unsupported policy/target combinations reject explicitly.
- [x] Record evidence and change status to `Proven`.

## Evidence

- Driver: `node conformance/vision/run-pv03.mjs` (also `npm run conformance:pv03`).
- Report: `conformance/vision/pv03-report.md`.
- Source / snapshots: `conformance/vision/pv03-policy.ns`, `conformance/vision/pv03.explain.txt`,
  and `conformance/vision/pv03/{a,b,c}/`.
- Rust guards: `cargo test -p astra-compiler-api pv03` covers metadata propagation and
  explicit C-backend rejection.
- Negative control: switching a copy of the safe-checked project back to `wrapping`
  removes the runtime trap and restores normal output, so the trap is caused by the
  manifest policy rather than the source or the frozen snapshot.

## Release code

`PV-03`. Release target: `1.3.0`.
