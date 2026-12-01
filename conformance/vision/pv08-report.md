# PV-08 evidence report

Generated: 2026-12-01T16:16:09.718Z
Sources: `conformance/vision/pv01-contract.ns`, `pv08-{parse,type,mode,web}.ns`.

## Gate

| Check | Result | Evidence |
|---|---|---|
| nova stdout matches frozen PV-01 contract | PASS | overflow<br>-2147483648<br>len<br>10<br>parse<br>bad age |
| diagnostic parity: parse | PASS | 1 diagnostics |
| diagnostic parity: type | PASS | 1 diagnostics |
| diagnostic parity: mode | PASS | 3 diagnostics |
| mode parity on inferred web capability | PASS | nova=web, explain=web |
| explain names the forcing tag | PASS | Resolved mode: web (inferred)<br>  - web via capability tag 'fetch' (6..11) [fetch]<br>  - app via console built-in 'println' (49..61) [console] |

## Diagnostic comparison

### parse (match)

- Nova:
  - {"code":"NS2001","severity":"error","message":"Expected an identifier.","hint":"Use a valid name.","line":4,"column":9}
- Compiler:
  - {"code":"NS2001","severity":"error","message":"Expected an identifier.","hint":"Use a valid name.","line":4,"column":9}

### type (match)

- Nova:
  - {"code":"NS4001","severity":"error","message":"Type mismatch: expected 'i32', found 'str'.","hint":"Convert the value explicitly; Neo Astra has no implicit coercion.","line":4,"column":18}
- Compiler:
  - {"code":"NS4001","severity":"error","message":"Type mismatch: expected 'i32', found 'str'.","hint":"Convert the value explicitly; Neo Astra has no implicit coercion.","line":4,"column":18}

### mode (match)

- Nova:
  - {"code":"NS5001","severity":"error","message":"Module requires 'app' mode, but its explicit requirement is 'core'.","hint":"Change '@requires(core)' to '@requires(app)' or remove the excess capability usage.","line":null,"column":null}
  - {"code":"NS5001","severity":"error","message":"Function/constant requires 'app' mode, but its explicit requirement is 'core'.","hint":"Change the explicit requirement to 'app'.","line":4,"column":5}
  - {"code":"NS5001","severity":"error","message":"Project requires 'app' mode, but an explicit module requirement is 'core'.","hint":"Raise the explicit requirement to 'app' or remove the excess capability usage.","line":5,"column":5}
- Compiler:
  - {"code":"NS5001","severity":"error","message":"Function/constant requires 'app' mode, but its explicit requirement is 'core'.","hint":"Change the explicit requirement to 'app'.","line":4,"column":5}
  - {"code":"NS5001","severity":"error","message":"Module requires 'app' mode, but its explicit requirement is 'core'.","hint":"Change '@requires(core)' to '@requires(app)' or remove the excess capability usage.","line":null,"column":null}
  - {"code":"NS5001","severity":"error","message":"Project requires 'app' mode, but an explicit module requirement is 'core'.","hint":"Raise the explicit requirement to 'app' or remove the excess capability usage.","line":5,"column":5}

## Notes

- Nova's CLI exposes the inferred mode but not a reason tree; both consumers share the same capability inference library, and `astra explain` names the exact tag.
- Diagnostics are compared as sets of code/severity/message/hint/line/column; order and OS path formatting are not part of the parity contract.

## Verdict

PROVEN — Nova reproduces the frozen contract stdout, matches compiler diagnostics for parse/type/mode failures, and agrees on inferred mode.
