# PV-02 evidence report

Generated: 2026-11-29T13:43:40.139Z
Fixture: `conformance/vision/pv02/` (`lib/util.ns`, `web/`, `system/`, `widen/`).
Command surface: `astra check <dir> --json` (which calls `check_project`), `astra explain <dir> --json`, and `astra build <dir> --target js`.

## Gate

| Check | Result | Evidence |
|---|---|---|
| same library source | PASS | sha256 1ade26e7cc797d3c4c19fc38807799e5d42df3412f4e7ab34078195613e39196 |
| web check | PASS | [] |
| system check | PASS | [] |
| web explain | PASS | Resolved mode: web (inferred)<br>  - web via capability tag 'fetch' (span) [fetch]<br>  - app via console built-in 'println' (span) [console] |
| system explain | PASS | Resolved mode: system (inferred)<br>  - system via capability tag 'fs' (span) [fs]<br>  - app via console built-in 'println' (span) [console] |
| web js build | PASS | built js -> <project>/web/dist/js/src/main.js |
| system js build | PASS | built js -> <project>/system/dist/js/src/main.js |
| web output has no system imports | PASS | ../lib/util.js |
| library output is mode-independent | PASS | sha256 6867204bb5e644c0a097fb3ef0ffe58c49774415c5ddeda890fc668dba39c392 |
| silent widening rejected | PASS | NS5001 |
| negative control: tag removal loses web | PASS | mode app |

## Captured reason trees

### web

```text
Resolved mode: web (inferred)
  - web via capability tag 'fetch' (span) [fetch]
  - app via console built-in 'println' (span) [console]
```

### system

```text
Resolved mode: system (inferred)
  - system via capability tag 'fs' (span) [fs]
  - app via console built-in 'println' (span) [console]
```

## Captured widening diagnostics

```json
[
  {
    "code": "NS5001",
    "severity": "error",
    "message": "Project requires 'system' mode, but an explicit module requirement is 'core'.",
    "hint": "Raise the explicit requirement to 'system' or remove the excess capability usage.",
    "line": 1,
    "column": 26
  }
]
```

## Captured web imports

```text
../lib/util.js
```

## Verdict

PROVEN — one core library resolves under web and system, both reason trees name the forcing tags, the web output carries no system imports, and the silent widening fails with a mode diagnostic.
