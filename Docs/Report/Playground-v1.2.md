# Playground v1.2 — Plan

**Status:** Draft for principal review
**Progress:** S0-S7 features landed (2026-11-28): compiler core command, Worker protocol, public repo + Pages CI, virtual project editor, compiler panels, edition controls, target codegen, sandbox runner, code-editor-style UI, and browser-safe NoPM resolution. Open verification: S3 native-diagnostic parity, S4 migration pairs, S5 CLI byte-parity, S6 runaway-loop checks, and S7 lockfile parity fixtures.
**Date:** 2026-11-28

## Task list

Mark items `[x]` only when the stated evidence exists. Do not mark a slice done from intent.

### S0 - Protocol
- [x] Add `canonical` request/response types to `astra-compiler-api`.
- [x] Wire `canonical` into `process_json` and `initialize`.
- [x] Add edition-gating tests for the canonical command.
- [x] Add `orchestrator/packages/playground/src/protocol.ts` with Worker message shapes.
- [x] Export `./protocol` from the playground package.
- [x] Verify: `cargo test -p astra-compiler-api`, `cargo fmt --all --check`, `cargo clippy -p astra-compiler-api --all-targets -D warnings`, `npx tsc -b orchestrator/packages/playground`.

### S1 - Repo skeleton
- [x] Create `luminousvalentine-cell/Neo-Astra-Playground` as a public repo.
- [x] Add `scripts/public-playground.mjs` that emits a sanitized standalone tree.
- [x] Verify the export contains no private docs, tests, `.vscode/`, or `test_comparison/`.
- [x] Use a dedicated local clone pinned to the playground remote; the private tree was never pushed to `origin`. (A Windows-executable pre-push hook was not portable, so the dedicated clone and branch protection carry this guard.)
- [x] Add `playground.yml` CI: install `wasm32-unknown-unknown`, build `astra-wasm`, build the app.
- [x] Add Pages deployment on `main` and `v*` tags.
- [x] Deploy a placeholder page and verify it returns HTTP 200.
- [x] Verify the served JS uses a relative import and `protocol.js` is present.

### S2 - Virtual project
- [x] Implement the in-memory file tree with add/rename/delete.
- [x] Add JSON and TOML manifest parsing with strict key validation.
- [x] Add duplicate-JSON-key detection and wrong-manifest-key diagnostics.
- [x] Add the `core.lock.json` panel with Web Crypto SHA-256 integrity.
- [x] Verify the manifest validation cases (12 tests, including the required 10).
- [x] Move app source into `playground-app/` in the private tree so regeneration preserves it.
- [x] Merge PR #1 in the playground repo and verify the live page.

### S3 - Compiler panels
- [x] Implement the Worker transport with timeout and termination.
- [x] Wire `check_project` and render per-module diagnostics with codes/spans/hints.
- [x] Wire per-file `format`, `ast`, and `explain`.
- [x] Derive edition/target/mode/integer policy from the virtual manifests.
- [x] Remove duplicated bridge/protocol source from the public app; share the package via import map and rewrite Worker imports at build time.
- [x] Merge PR #2 and verify the live Worker script and panels.
- [ ] Verify diagnostics byte-match the native CLI fixture set.

### S4 - Edition controls
- [x] Add the `0.1`/`0.2` edition toggle with auto fallback to the manifest.
- [x] Add target, mode, and integer-policy overrides with auto fallback.
- [x] Wire the `canonical` command into the compiler panel.
- [x] Add `migrate` preview with a line diff.
- [x] Add `migrate` apply with `changeEdition` and manifest edition promotion.
- [x] Heavy UI rework: settings bar, grouped file/project actions, editor metadata, tabbed result panels, dedicated compiler action bar, extracted `ui.ts` and `settings.ts`.
- [x] Merge PR #3 and verify the live page.
- [ ] Verify all `conformance/v0.2` migration pairs.

### S5 - Codegen
- [x] Generate JS and TS per module from `ModuleIr`.
- [x] Map module keys to import-map specifiers for browser loading.
- [x] Add a Compile button that shows generated output for the selected target.
- [x] Merge PR #4 and verify the staged `codegen-js` modules are served.
- [ ] Verify generated ESM is byte-identical to CLI output for the fixture set.

### S6 - Runner
- [x] Add the sandboxed iframe with a stdout/stderr `runtime` shim.
- [x] Enforce a hard wall-clock timeout by terminating the iframe.
- [x] Block DOM, network, storage, and filesystem access (`sandbox="allow-scripts"`).
- [x] Add an optional expected-output box that reports pass/fail for simple tests.
- [x] Treat native/wasm targets as check-only in the browser and say so explicitly.
- [x] Code-editor UI: line-number gutter, syntax-highlight overlay, tab insertion, synchronized scrolling.
- [x] Invoke the exported `main()` after import so generated programs actually run.
- [ ] Verify runaway loops are killed and sample programs print correctly in a browser.

### S7 - NoPM
- [x] Extract a browser-safe resolver core with no Node imports (`nopm/src/core.ts`).
- [x] Implement virtual path packages and Git declaration/injection.
- [x] Implement explicit npm and Cargo fetch with Web Crypto integrity and CORS fallback.
- [x] Add declare-only adapters for PyPI, NuGet, OCI, and `nova`/`sys`.
- [x] Add honest status diagnostics for unmounted packages.
- [x] Add a Packages tab and Resolve button using the shared `formatLockfile`.
- [x] Merge PR #8 and verify the live `nopm-core/core.js` asset.
- [ ] Verify lockfile parity with native `nopm` fixtures.

### S8 - Release
- [x] Lockstep bump all tracked packages to `1.2.0`.
- [x] Update root CHANGELOG, public overlay docs, roadmap, todo, state, and context.
- [x] Verify `npm run verify` and native parity 15/15 on the release tree.
- [x] Regenerate the sanitized source tree and merge public PR #12.
- [x] Publish `v1.2.0`: release run `46175573248`, three archives plus `.sha256`, four npm packages with SLSA provenance.
- [x] Tag the playground repo `v1.2.0` and verify Pages serves it.
- [ ] Mark this plan `Released` and check off every item above.
**Release:** `1.2.0` (lockstep with the compiler)
**Public repo:** `luminousvalentine-cell/Neo-Astra-Playground` (to be created after this plan is approved)

---

## 1. Why this release

The browser playground is the first release that **demonstrates the frontend and tooling half of the original Neo Astra thesis** rather than extending the language surface. It proves, in public and without a server:

- one parser and one semantic contract — the Rust core runs in Wasm, nothing re-parses `.ns` in TypeScript;
- capability modes and semantic policies are explainable — `check_project` metadata carries the mode tree, and `canonical`/`migrate` make edition choices visible;
- generated JavaScript is readable ESM, produced by the same TypeScript codegen used by the CLI;
- Nova-style direct execution is honest — a core-only sandboxed runner, with web capabilities deferred until a `web` profile exists;
- NoPM is one graph and one lockfile across every ecosystem, even when the browser can only fetch from some registries.

Recent syntax and diagnostics work becomes visible here instead of being another round of language churn.

This release does **not** close the semantic-contract pillars. `PV-01` through `PV-08` remain open in [`Pillars/README.md`](Pillars/README.md); `1.2` advances part of `PV-09` and `PV-07` only.

---

## 2. Locked decisions

| Decision | Choice |
|---|---|
| Editor scope | Full virtual project: file tree, real `core.json`/`core.toml` and `build.json`/`build.toml`, multi-module imports |
| Manifest formats | JSON and TOML |
| Package surface | Local modules, virtual path packages, and the full NoPM adapter vocabulary |
| Live package fetch | npm and Cargo only, behind explicit action, with Web Crypto integrity checks; others declared and injected |
| Edition controls | First-class: `0.1`/`0.2` toggle, canonical lint, `migrate` preview/apply |
| Canonical lint exposure | New `canonical` JSON-RPC command; `check` response shape unchanged |
| Sandbox runner | Core-only now; no DOM, network, or filesystem; web APIs in a later release |
| Hosting | Separate `Neo-Astra-Playground` repo, GitHub Actions → Pages |
| Versioning | Tag `v1.2.0` in the playground repo, aligned with compiler `1.2.0` |
| Distribution rule | No server, no private tree pushed to `origin`, no binary blob committed to a public repo |

---

## 3. Architecture

```text
Browser main thread
  ├─ virtual project store (files + manifests + lockfile)
  ├─ file tree / editors / controls / diagnostics gutter
  └─ postMessage ───────────────┐
                                ▼
Worker (single compiler host)
  ├─ CompilerBridge → astra_wasm.wasm (JSON-RPC over raw ABI)
  │    check_project, check, format, ast, explain, canonical, migrate
  ├─ browser-safe NoPM resolver + virtual store
  │    path / git / npm / cargo / pypi / nuget / oci adapters
  ├─ codegen-js / codegen-ts → per-module ESM with relative specifiers
  └─ sandboxed iframe runner with runtime shim and hard timeout
```

### 3.1 Boundaries

- `astra_wasm.wasm` is built from `crates/astra-wasm` for `wasm32-unknown-unknown`. It owns parsing, resolution, type checking, mode inference, canonical lint, migration, and typed IR.
- The browser never implements a second `.ns` parser. All syntax knowledge lives in the Rust core.
- TypeScript codegen consumes `ModuleIr` exactly as the CLI does. For multi-module projects it computes `moduleSpecifiers` from virtual paths, mirroring `orchestrator/packages/cli/src/index.ts`.
- Package resolution is browser-safe TypeScript. The Rust `astra-nopm` binary is not compiled into the Wasm module for 1.2.
- The main thread only renders. Compiler calls, codegen, package fetch, and program execution live in the Worker so a hang can be terminated.

### 3.2 Virtual project model

The project is an in-memory `Map<string, string>` keyed by project-relative path. It contains:

- `.ns` source files;
- exactly one core manifest (`core.json` or `core.toml`);
- an optional build manifest (`build.json` or `build.toml`);
- `core.lock.json` generated by the browser NoPM resolver.

Module keys passed to `check_project` are project-relative paths, matching CLI behavior. Package roots from the virtual store are added to the same graph through an `importMap`, as the CLI does for linked path packages.

### 3.3 Manifest handling

Reuse the browser-safe parts of `orchestrator/packages/manifest`:

- `CORE_KEYS`, `BUILD_KEYS`, `isCoreManifestName`, `isBuildManifestName`;
- `parseManifestSource` (JSON via `JSON.parse`, TOML via `smol-toml`);
- `validateManifestKeys` (rejects keys in the wrong manifest);
- duplicate-key detection for JSON.

Node-only helpers (`findCoreManifest`, `readManifest`, Taplo formatting) stay out of the browser bundle. TOML formatting in the playground is emitted by a deterministic serializer, not by `@taplo/lib`.

### 3.4 New compiler API command

Add `canonical` to `astra-compiler-api` and `crates/astra-wasm`:

```json
{
  "jsonrpc": "2.0",
  "id": 7,
  "method": "canonical",
  "params": {
    "apiVersion": "1.0",
    "source": { "path": "src/main.ns", "text": "..." },
    "edition": "0.2",
    "target": "js"
  }
}
```

Response:

```json
{
  "apiVersion": "1.0",
  "ok": true,
  "diagnostics": []
}
```

It wraps the existing `astra_core::canonical::check_canonical`. `check` remains unchanged. `migrate` is reused as-is for preview/apply, including `changeEdition`.

### 3.5 NoPM in the browser

A new browser-safe core module is extracted from `orchestrator/packages/nopm` with no Node imports:

- `parsePackageId`, `formatPackageId`, `parseDependencyRequest`, `createDescriptor`;
- `resolveDependencyGraph`, `resolveDependencyGraphForTarget`, `resolveForTargets`;
- `createLockfile`, `formatLockfile`, `isLockfileCurrent`;
- SHA-256 integrity via `crypto.subtle.digest` instead of `node:crypto`.

Adapter behavior:

| Source | 1.2 behavior |
|---|---|
| `path` | Fully resolved from the virtual tree |
| `git` | Declared and resolved; contents injected by URL/paste; no browser Git protocol |
| `npm` | Explicit live fetch from `registry.npmjs.org` + tarball; integrity verified |
| `cargo` | Explicit live fetch from crates.io + tarball; integrity verified |
| `pypi`, `nuget`, `oci` | Declared and locked; contents injected; clear “not fetched in browser” hint |
| `sys` | Declared only; never executed |

If a live fetch fails because of CORS or network policy, the UI keeps the resolved lock entry and offers upload/paste with the same integrity check. It never silently degrades.

### 3.6 Runtime sandbox

Generated modules are loaded in a sandboxed iframe with:

- no DOM, `fetch`, `WebSocket`, `indexedDB`, or storage;
- a `runtime` shim providing `stdout`/`stderr` capture and a deterministic clock if needed;
- a hard wall-clock timeout enforced by terminating the iframe/Worker;
- manual memory rejected by the checker for `js`/`ts` targets as usual.

`spawn`/channels are visible in check output but not executed in the 1.2 runner.

---

## 4. Repository and distribution

1. Create `luminousvalentine-cell/Neo-Astra-Playground` **after** this plan is approved.
2. Add `scripts/public-playground.mjs` in the private tree. It writes a sanitized standalone tree containing:
   - `apps/playground/` UI, worker, and shared browser-safe packages;
   - `packages/manifest`, `packages/nopm`, `packages/compiler-client` (browser-safe subset), `packages/codegen-js`, `packages/codegen-ts`;
   - `crates/astra-wasm` source and a CI script that builds the Wasm artifact;
   - no private docs, tests, conformance corpus, `.vscode/`, or `test_comparison/`;
   - no source comments, matching the existing public mirror policy.
3. The playground repo gets its own local clone with its own pre-push hook. The existing `-source` clone keeps its `source`/`master`-only rule. Nothing from the private tree is pushed to `origin` directly.
4. CI workflow `playground.yml`:
   - install Rust `wasm32-unknown-unknown`;
   - `cargo build --release -p astra-wasm --target wasm32-unknown-unknown`;
   - optional `wasm-opt -Oz`; warn (do not fail) above a 6 MB budget;
   - build the TypeScript app;
   - deploy `dist/` to Pages on pushes to `main` and on `v*` tags;
   - run browser smoke tests on every PR.
5. Tag `v1.2.0` in the playground repo only after the compiler `1.2.0` release is green.

---

## 5. Work slices

| Slice | Deliverable | Gate |
|---|---|---|
| S0 — Protocol | `canonical` command in compiler API + Wasm bridge types + Worker message protocol | Native `astra explain`/`canonical` unit tests green; bridge smoke green |
| S1 — Repo skeleton | Sanitized export script, empty public repo, CI Wasm build, Pages deployment of a placeholder page | Public tree contains no private paths; Pages URL returns 200 |
| S2 — Virtual project | File tree, editors, JSON/TOML manifest parsing and validation, lockfile panel | 10 manifest cases pass, including wrong-file keys and duplicate JSON keys |
| S3 — Compiler panels | `check_project`, per-file `format`, `ast`, `explain`, inline diagnostics with codes/spans/hints | Diagnostics byte-match native CLI on the playground fixture set |
| S4 — Edition controls | Edition toggle, canonical diagnostics, `migrate` preview/apply | All `conformance/v0.2` migration pairs behave as in CLI |
| S5 — Codegen | Per-module JS/TS generation, relative module specifiers, source-map-free readable output | Generated ESM is byte-identical to CLI output for the fixture set |
| S6 — Runner | Core-only sandboxed iframe, runtime shim, timeout, stdout capture | Sample programs run; timeout kills runaway loops; no network/DOM access |
| S7 — NoPM | Browser-safe resolver, virtual store, npm/Cargo fetch with integrity, declare-only adapters | Lockfile parity with native `nopm` for local/virtual fixtures; CORS fallback honest |
| S8 — Release | Lockstep `1.2.0` bump, docs, tags, npm/GitHub release, playground `v1.2.0` tag | Full release checklist green; Pages live |

Order is fixed. Do not move S5 ahead of S3, or codegen will be generated from unchecked IR.

---

## 6. Definition of done

- Public playground repo exists, Pages is live, and the static app needs no server.
- A user can create a multi-file project, edit both manifest formats, check/format/view AST/explain, switch editions, preview migration, generate JS/TS, and run core-only programs.
- Generated output and diagnostics match the native CLI for the fixture set — this is the vision proof.
- NoPM produces the same `core.lock.json` shape as native `nopm`; live fetch is explicit, integrity-checked, and falls back honestly.
- The compiler `1.2.0` and playground `v1.2.0` tags are in sync.
- The plan explicitly states that `1.2` is a frontend/tooling proof, not a semantic-contract proof; the remaining pillars stay in [`Pillars/`](Pillars/README.md).

---

## 7. Risks

| Risk | Mitigation |
|---|---|
| Wasm size / compile time exceeds budget | Release build + `wasm-opt`; warn at 6 MB; profile before adding features |
| npm/Cargo CORS or tarball layout differences | Explicit fetch only; upload/paste fallback with the same integrity check |
| Browser TOML formatting differs from Taplo | Deterministic serializer, documented as playground-only; CLI remains authoritative |
| Runaway generated code | Terminate iframe and Worker; wall-clock timeout; no shared mutable state |
| Accidental private-source leak | Dedicated export script, dedicated clone, review diff before first push |
| Scope creep into `web` mode | Runner stays core-only; web capabilities are a later release |

---

## 8. Out of scope for 1.2

- `high` mode and its implicit entry point (`1.3.0`).
- Wasm execution backend, direct machine code, and new language targets.
- Browser Git/OCI protocol implementations.
- A hosted registry or user accounts.
- Running `spawn`/channels in the playground sandbox.
- Any change to `spec-v0.1.md` or `spec-v0.2.md`.
- The semantic-contract pillars `PV-01` through `PV-08` except for the tooling subset described above. They are tracked in [`Pillars/`](Pillars/README.md) and worked one at a time.

---

## 9. Next action

Get approval on this plan, then start S0 (`canonical` command + Worker protocol) in the private tree. The public repo is not created until S1 begins.
