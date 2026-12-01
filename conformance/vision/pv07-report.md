# PV-07 evidence report

Generated: 2026-11-30T14:59:19.328Z
Fixtures: `conformance/vision/pv07-project/` and `conformance/vision/pv07-consumer/`.
Runner: `node conformance/vision/run-pv07.mjs` (`npm run conformance:pv07`).

## Gate

| Check | Result | Evidence |
|---|---|---|
| clean-cache lock is byte-identical | PASS | packages=3, bytes=1861 |
| install --locked succeeds twice | PASS | install |
| target-scoped path packages resolve | PASS | web=["web"], native=["native"] |
| lifecycle scripts disabled by default | PASS | 3 packages |
| removing a dependency changes the lockfile | PASS | 2 packages after removal |
| no registry gateway configured | PASS | path sources only |
| path publish/install/lock round-trip | PASS | path package locked by second project |
| locked install rejects a stale build manifest | PASS | {<br>  "ok": false,<br>  "diagnostics": [<br>    {<br>      "code": "NP0009",<br>      "message": "Lockfile is stale. Expected sha256:0 |
| locked install rejects changed path-package bytes | PASS | {<br>  "ok": false,<br>  "diagnostics": [<br>    {<br>      "code": "NP0011",<br>      "message": "Path package 'path:packages/local' c |
| locked install rejects lifecycle scripts and ghost dependencies | PASS | {<br>  "ok": false,<br>  "diagnostics": [<br>    {<br>      "code": "NP0008",<br>      "message": "Locked package 'path:packages/local' |
| unselected target dependencies are ignored before resolution | PASS | status 0 |
| toolchain path is environment-independent | PASS | toolchain path normalized to basename |

## Notes

- Dependency-level `targets` are now honored during target-scoped resolution.
- `nopm publish` is not implemented. The public claim is narrowed to path-package round-trips; the registry gateway remains optional and is never contacted by this proof.
- Integrity verification and lifecycle-script refusal are enforced by the store, and all locked packages here record `lifecycleScripts: false`.

## Verdict

PROVEN — NoPM produces a byte-identical lockfile from clean caches, honors target scopes, keeps lifecycle scripts disabled, shows lockfile diffs when dependencies change, and round-trips a path package into a second project without a gateway.
