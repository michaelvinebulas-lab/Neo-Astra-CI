# PV-09 evidence report

Generated: 2026-12-01T16:16:19.482Z
Snapshots: `conformance/vision/pv09/{check,ast,explain}.json`.

## Gate

| Check | Result | Evidence |
|---|---|---|
| check snapshot | PASS | conformance/vision/pv09/check.json |
| ast snapshot | PASS | conformance/vision/pv09/ast.json |
| explain snapshot | PASS | conformance/vision/pv09/explain.json |
| ast deterministic across runs | PASS | 768 bytes |
| explain names the forcing tag | PASS | Resolved mode: web (inferred)<br>  - web via capability tag 'fetch' (6..11) [fetch]<br>  - app via console built-in 'println' (49..61) [console] |
| ast deterministic across native and wasm cores | PASS | 768 bytes |
| fmt --check stable and idempotent | PASS | 64 bytes |
| canonical and migrate agree on deprecated spelling | PASS | canonical=NS2009, migrateChanged=true |
| LSP and CLI diagnostics agree | PASS | lsp=[NS4001\|Type mismatch: expected 'i32', found 'str'. Convert the value explicitly; Neo Astra has no implicit coercion.], cli=[NS4001\|Type mismatch: expected 'i32', found 'str'. Convert the value explicitly; Neo Astra has no implicit coercion.] |
| LSP is packaged by release scripts | PASS | package.mjs copy + package-npm.mjs bin entry |

## Verdict

PROVEN — structured JSON snapshots are stable, the canonical AST matches across native and Wasm cores, explain names the exact tag, formatting is idempotent, canonical/migrate agree, and LSP diagnostics match the CLI.
