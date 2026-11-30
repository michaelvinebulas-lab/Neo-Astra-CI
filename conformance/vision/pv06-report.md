# PV-06 evidence report

Generated: 2026-11-30T10:22:12.155Z
Sources: `conformance/vision/pv06-ffi.ns`, `pv06-fallible.ns`.
Bindings: `conformance/vision/pv06/{math-bridge.js,math_lib.c}`.

## Gate

| Check | Result | Evidence |
|---|---|---|
| js foreign add prints 5 | PASS | 5 |
| ts foreign add prints 5 | PASS | 5 |
| native foreign add prints 5 | PASS | 5 |
| js uses manifest ESM binding | PASS | import + rewritten call |
| js and ts bindings are byte-identical | PASS | sha256 9ee0183637a37085ee030f8760b2690ea6568fb0edc600e7002ee9a06e48a39f |
| js fallible boundary maps the error | PASS | ffi error |
| native rejects fallible foreign function | PASS | NS8001 |
| missing mapping rejected with NS7007 | PASS | NS7007 |

## Verdict

PROVEN — one foreign declaration resolves to native C ABI and JS/TS ESM bindings with identical output; explicit error mapping works on JS, fallible native functions are rejected, and missing mappings fail with NS7007.
