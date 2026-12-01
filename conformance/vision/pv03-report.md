# PV-03 evidence report

Generated: 2026-12-01T04:53:31.346Z
Source: `conformance/vision/pv03-policy.ns` (identical bytes in all three projects).
Manifests: `conformance/vision/pv03/{a,b,c}/`.
Compiler: `<repo>/target/debug/astra-compiler.exe` (set as `ASTRA_COMPILER_BIN` when present).

## Gate

| Check | Result | Evidence |
|---|---|---|
| a explain snapshot | PASS | Resolved mode: app (inferred)<br>  - app via console built-in 'println' (span) [console]<br>  - app via console built-in 'println' (span) [console] |
| b explain snapshot | PASS | Resolved mode: app (inferred)<br>  - app via console built-in 'println' (span) [console]<br>  - app via console built-in 'println' (span) [console] |
| c explain snapshot | PASS | Resolved mode: app (inferred)<br>  - app via console built-in 'println' (span) [console]<br>  - app via console built-in 'println' (span) [console] |
| mode unchanged by policies | PASS | Resolved mode: app (inferred)<br>  - app via console built-in 'println' (span) [console]<br>  - app via console built-in 'println' (span) [console] |
| a build metadata | PASS | {"integerPolicy":"wrapping","stringsModel":"utf8"} |
| a observable output | PASS | -2147483648<br>10 |
| c build metadata | PASS | {"integerPolicy":"wrapping","stringsModel":"native"} |
| c observable output | PASS | -2147483648<br>10 |
| c records native string model | PASS | {"integerPolicy":"wrapping","stringsModel":"native"} |
| a records utf8 string model | PASS | {"integerPolicy":"wrapping","stringsModel":"utf8"} |
| b build metadata | PASS | {"integerPolicy":"safe-checked","stringsModel":"utf8"} |
| b emits an explicit checked trap | PASS | $checked_i32 + integer overflow |
| b traps at runtime | PASS | 1: file:///<project>/b/dist/js/src/main.js:3 |
| negative control: removing safe-checked removes trap | PASS | -2147483648<br>10 |
| string model does not change generated source | PASS | sha256 6540f51939339093d4bdeafb1e910a1c030242214a3ed7407b468e9fa2feb14d |
| native rejects safe-checked | PASS | NS8001 |
| native rejects arbitrary | PASS | NS8001 |
| js honors arbitrary integers | PASS | 2147483648<br>10 |
| bad-integer rejected | PASS | NS9012 |
| bad-string rejected | PASS | NS9012 |
| misspelled policy keys are rejected | PASS | NS9012 |

## Snapshot

```text
Resolved mode: app (inferred)
  - app via console built-in 'println' (span) [console]
  - app via console built-in 'println' (span) [console]
```

## Captured build metadata

```json
{
  "a": {
    "integerPolicy": "wrapping",
    "stringsModel": "utf8"
  },
  "b": {
    "integerPolicy": "safe-checked",
    "stringsModel": "utf8"
  },
  "c": {
    "integerPolicy": "wrapping",
    "stringsModel": "native"
  }
}
```

## Captured outputs

- A stdout: `-2147483648
10`
- C stdout: `-2147483648
10`
- B exit: `1`
- Native B diagnostics: `NS8001`
- Native arbitrary diagnostics: `NS8001`

## Verdict

PROVEN — policies are explicit in the manifest, recorded in build metadata, do not leak into mode inference, change observable behavior only when the target honors them, and are rejected explicitly when they cannot be honored.
