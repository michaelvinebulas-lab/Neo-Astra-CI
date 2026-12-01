# PV-04 evidence report

Generated: 2026-12-01T18:19:41.304Z
Sources: `conformance/vision/pv04-managed.ns`, `pv04-manual.ns`, and `pv04-ns6002.ns`.
Manifests: `conformance/vision/pv04/{managed,manual,ns6002}/`.
Compiler: `<repo>/target/debug/astra-compiler.exe` (set as `ASTRA_COMPILER_BIN` when present).

## Gate

| Check | Result | Evidence |
|---|---|---|
| managed check | PASS | [] |
| manual check | PASS | [] |
| manual memory selects system mode | PASS | mode system |
| managed js output | PASS | 2 |
| managed native output | PASS | 2 |
| manual native output matches managed | PASS | 2 |
| js rejects manual memory | PASS | codes NS8003; output null |
| js leaves no runnable artifact | PASS | dist cleaned on rejection |
| ts rejects manual memory | PASS | codes NS8003; output null |
| ts leaves no runnable artifact | PASS | dist cleaned on rejection |
| negative control: managed js builds | PASS | no NS8003 without a manual scope |
| GC stress preserves managed output | PASS | 2 |
| GC stress preserves manual output | PASS | 2 |
| NS6002 boundary rejected | PASS | NS6002 |
| NS6002 blocks js and native builds | PASS | js 1, native 1 |

## Memory behavior matrix

| Program | JS | TS | Native | Native + `ASTRA_GC_STRESS=1` |
|---|---|---|---|---|
| managed (GC) | `2` | (not run) | `2` | `2` |
| manual (`@memory:manual`) | NS8003 | NS8003 | `2` | `2` |
| GC-managed pointee | NS6002 | NS6002 | NS6002 | (not run) |

## Verdict

PROVEN — managed and manual memory preserve observable results on their allowed targets, manual scopes are rejected explicitly by JS/TS with no artifacts, GC stress does not change output, and the §8.4 element boundary reports NS6002.
