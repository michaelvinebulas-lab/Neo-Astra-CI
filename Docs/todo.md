# Todo

Every open task, grouped by the version it lands in (same names as the
roadmap). Check items off as they are done and prune them at each release.
Completed work is summarized at the bottom; the full history is in
`Docs/archive/` and `CHANGELOG.md`.

## 1.0.0 - complete the stack

### Project layout and packages

- [x] Finish the two-manifest project layout: strict rejection of keys in the
      wrong file, one read path with no fallback to the other manifest,
      canonical key ordering per manifest kind, the restored core-order test,
      a CLI-level rejection test, and the migrated fixtures - then commit it.
- [x] Manifest edit API: add and remove a dependency without destroying
      formatting or comments, canonical output, duplicate rejection, JSON and
      TOML forms.
- [x] `nopm add`: resolve a package, edit the package manifest, rewrite the
      lockfile, install; `--json` and `--dry-run` (dry-run writes nothing).
- [x] `nopm remove`, with the same edit guarantees.
- [x] End-to-end package tests: path source through the CLI (add, remove,
      dry-run, rollback, lockfile and store); git and npm stay covered by their
      adapter tests so the gate needs no network.
- [x] System package-manager source: winget (Windows), brew (macOS), apt, dnf,
      zypper (Linux) as an explicit `sys:` source; elevation handled by the
      adapter; exact command lines unit-tested with no real installs in CI;
      `sys:` entries never land in the dependency list.
- [x] Bootstrap script delegates to the system source with unchanged dry-run
      output and no duplicated install logic.
- [x] Validate the `sys:` tool name before the installed check, so an unknown
      tool that happens to exist on `PATH` is rejected with `NP0015` instead of
      reported as already installed.
- [x] Toolchain section in the build manifest: parse it, resolve in order
      (manifest pin, local cache, PATH), honor `ASTRA_CC`, and record the
      resolved toolchain in the lockfile with a single writer.
- [x] `astra doctor`: print the resolution ladder result (rung, path, version),
      refuse unknown pins, and support `--no-download` for frozen resolution.
- [x] Build uses the resolved compiler instead of ad-hoc detection; existing
      native tests still pass on the PATH rung.
- [x] Pinned toolchain download: per-OS/arch artifact table with SHA-256,
      download through the package transport, verify, unpack into the local
      cache, and lockfile record. Zig 0.13.0 is pinned; `zig cc` compiles and
      `zig ar` archives.
- [x] Download failure behavior: checksum mismatch, truncated archive, bad
      archive, missing binary, offline/HTTP failure, invalid cache, and
      `--no-download` all fail clearly with manual instructions and never
      elevate.

### Runtime

- [x] Multithreaded concurrency: one OS thread per spawn bound to its
      structured scope, with the eager inline model kept for browser, JS, and
      interpreter targets.
- [x] Park blocked channel operations instead of spinning; add the deadlock
      watchdog (5 second runtime constant, test override via an environment
      variable).
- [x] Per-task heaps: every execution context owns an `NS_Heap`, TLS selects
      it, and captured values plus task results are deep-copied across heaps.
- [x] (1.0 blocker, D28) Thread-safe shared heap for channel storage, reused
      for interned strings and static descriptors when they exist. A sender
      never allocates into another task's single-threaded heap.
- [x] Cooperative cancellation at collection safepoints and during blocked
      channel operations; cancellation of a finished or dead task is a no-op.
- [x] (1.0 blocker, D28) `TaskError`: `join() -> T`; a child panic or
      cancellation before a value raises a structured `TaskError`; a child
      returning `Result<T, E>` keeps that value; `canceled()` reports accepted
      cancellation without joining; a late cancel is not recorded; value wins
      over cancellation and panic wins over cancellation at join.
- [x] JavaScript backend completeness: map index read/write (a missing key
      panics), `break`/`continue`/`return` through value-position expression
      blocks, and `abort` through the host termination primitive, with success
      and failure tests.
- [x] Remove the non-shipped LSP and direct Wasm/LLVM scaffolds so no stub
      package ships; V1 machine code stays on the C toolchain.
- [x] Re-pin the concurrency conformance case for the new blocking semantics
      and run the threaded matrix on Linux, macOS, and Windows.
- [x] (1.0 blocker, D28) Channel messages: deep-copy managed values for the
      receiving task's heap (spec 9.3); primitives and scalars move by value.
      The conformance case sends a heap-built `bytes` value and receives it
      after the sender heap is released.
- [x] (1.0 blocker, D28) Spawn captures resolve free names through the full
      scope chain, not a flat locals map, so an out-of-scope shadowed local is
      never captured.
- [x] (1.0 blocker, D28) A task handle nested inside a composite (struct,
      array, option, result) is rejected at every copy boundary: channel
      elements, spawn captures, and spawn results all report `NS4019`; the
      emitter no longer treats `Task` as a shared capture. A future
      single-owner shared-handle design is a separate principal decision.

### Release

- [x] Version check in the gate: all package versions and the workspace version
      must agree.
- [x] Release script: lockstep bump, changelog section move, dry-run mode.
- [x] Packaging: build every package and the native compiler; verify the
      bootstrap install from a clean machine. Every package `main`/`types`/`bin`
      entry exists, the release compiler answers an `initialize` request with
      `coreVersion: 1.0.0`, and Tier-1 starts from a clean checkout with
      `npm install` + `npm run ci`.
- [x] Install and upgrade documentation.
- [x] Error-code audit: every emitted diagnostic has a normative row, the
      overloaded `NS8001`/`NS9008` uses are split, `NS7007` FFI validation is
      wired into `astra check`, and `scripts/check-error-codes.mjs` guards the
      table in CI.
- [x] (D28) Pre-1.0 gap audit: every stub, TODO, approximation, and deferred
      item in the shipped surface is closed or recorded as a principal decision.
      The audit table is in `Docs/state.md`; the LSP and Wasm/LLVM scaffolds were
      removed, the JavaScript backend gaps are closed, and JS/TS FFI is recorded
      as a stable unsupported target path.
- [x] Standalone distribution: `npm run package` builds one host-native
      `astra` executable (minified bytecode, no source maps/comments), a tiny
      `nopm` launcher for `astra nopm`, the stripped Rust compiler/Nova
      binaries, and the pinned native `tsc` for `@script:ts`. The package runs
      without Node.js, npm, Cargo, or a checkout; NoPM downloads other package
      managers only when a project requests them.
- [x] Cut 1.0.0 across all packages, with release notes from the changelog,
      only when the 1.0 queue is empty and the D28 audit is clean. The tag and
      GitHub release are published from the green Tier-1 release commit; the
      release workflow attaches the Linux, macOS, and Windows packages.

## 1.0.1 - native CLI and NoPM

Target: Cargo-built native Rust `astra` and `nopm`; baseline `check`, `fmt`,
`ast`, `explain`, `doctor`, C/native builds, and NoPM path flows run without
Node or npm. JS/TS codegen stays behind an isolated on-demand Node bridge.
Language stays v0.1; do not inject v0.2 syntax into this patch.

### Landed

- [x] Slice 1 - project manifest discovery, defaulted build/entry handling,
      project check JSON/diagnostics, FFI mapping validation, manifest
      formatting, and project `ast`/`explain` (`7ca69be`).
- [x] Slice 2a - toolchain resolution and `doctor`.
- [x] Slice 2b - native/C executable build.
- [x] Slice 2c - pinned Zig downloads and staticlib/cdylib artifacts
      (`501e91f`; slices 2a/2b in `778bbc5`).
- [x] Slice 3a - native NoPM baseline: project read for JSON/TOML manifests,
      dependency/target mapping, manifest hash, path containment, lockfile
      generation/parsing, store index, `add`/`remove`/`lock`/`update`/`tree`/
      `install`/`why`, dispatch identity, no-Node lifecycle, and lifecycle unit
      tests.
- [x] Slice 3b - git/npm/cargo/pypi/nuget/oci/nova adapters, `search`, `audit`,
      `sys:` tools, and remote store download/extract/verify. All HTTP/archive
      work in Rust; no Node/Python/curl helper.
- [x] Slice 4 - JS/TS build bridge, native packaging, Tier-1 CI, native parity
      12/12, no-Node core/NoPM checks, and Apache-2.0 metadata. The npm
      postinstall copies `lib` and TypeScript; the isolated package smoke covers
      JS/TS, C/native, and `astra nopm` paths.

### Open

- [x] Release validation - `npm run verify`, `npm run ci`, `npm run package`,
      clean-install smoke, release dry run, error-code check, and workflow
      audit are green. Cross-platform package validation run `44964210902` is
      green on Ubuntu, macOS, and Windows.
- [x] Bump to `1.0.1`, move the `[Unreleased]` changelog entries, and make the
      native version metadata follow the workspace version.
- [x] Tag `v1.0.1` and publish the GitHub release with archives, sidecars, and attestations.
- [x] Recreate the four trusted publishers with `--allow-publish` using npm
      12.2.3+, then publish all four `1.0.1` packages. Release run
      `45125506996` is green; `npm view` reports `1.0.1` and `latest` for all
      four; `npm audit signatures` verifies signatures and attestations; a clean
      Windows install reports `astra 1.0.1`/`nopm 1.0.1`.
- [x] Delete the superseded `luminousvalentine-cell/Neo-Astra-CI` repo and the
      `NPM_TOKEN` secret.
- [x] Revoke the npm token exposed during the 1.0.0 release (`Docs/state.md`
      records the revocation and the refreshed web/passkey login).
- [x] Update install/package docs when the native package actually ships
      (`public/INSTALL.md` and `public/README.md` document the host-native
      1.1.2 package).

## 1.1.0 - Language v0.2 syntax cleanup (edition 0.2)

**Status:** Phases 0-3 are complete on private master; Phase 4 formatter and
canonical-lint core work is landed. `spec-v0.1.md` remains normative, and
`conformance/v0.2` is not loaded by the v0.1 runner.

Plan, decisions, and reviewer RFCs: [`Report/Syntax-v0.2.md`](Report/Syntax-v0.2.md),
[`RFC-A-error-model.md`](Report/RFC-A-error-model.md), and
[`RFC-B-generics.md`](Report/RFC-B-generics.md). The concrete phased plan,
estimates, and acceptance gates are in
[`Syntax-v0.2.md` §5](Report/Syntax-v0.2.md#5-implementation-plan).
Do not implement these in the native CLI slices; they target v0.1 until the
language is frozen.

### Phase 0 evidence

- [x] Record the accepted cleanup plan and defaults (`aba181a`, `5d65ab8`,
      `d1797f0`).
- [x] Close RFC A error-model decisions and RFC B generic-call decisions
      (`dbb057f`, `fb5a207`, `44a416d`).
- [x] Add the non-normative `spec-v0.2.md` skeleton and reserve
      `NS2008`-`NS2019` (`44a416d`).
- [x] Add `tools/grammar-v0.2` canonical LR(1)/Pager conflict check (4/4 tests)
      (`44a416d`).
- [x] Add the non-loaded `conformance/v0.2` corpus, including migration
      input/golden pairs (`ec1c3f4`).
- [x] Tighten formatter/match-arm and error-pattern head rules
      (`21234aa`, `54ef1d0`).

### Grammar and disambiguation

- [x] Freeze the error-model RFC: `-> T ! E`, `?`, `fail`, `Ok`/`Err`, and the
      demotion of `Result<T, E>` to a library/FFI type. Decisions accepted;
      implementation is gated after native `1.0.1`.
- [x] Freeze the generic-call RFC: `::<...>` in expression position, method and
      associated calls, constructors, precedence, and negative comparison cases.
      Decisions accepted; implementation is gated after native `1.0.1`.
- [x] Replace `{@mode:name; ...}` / `{@memory:name; ...}` with
      `@mode(name) { ... }` / `@memory(name) { ... }` under edition `0.2`.
- [x] Use commas everywhere (trailing allowed); block-bodied match arms may
      omit the comma.
- [x] State line continuation by delimiter kind: whitespace in `(...)`/`[...]`,
      statement boundaries in blocks, list rules in struct/map literals.
- [x] Add edition-`0.2` checker rules for `Err` member heads, member
      exhaustiveness, and D7 declared-set subset checking; add an AST
      serialization contract test.
- [x] Fix tuple-index lexing: after `.` in postfix position read an integer-only
      token, never a float; keep `..` ranges and leading-dot chains distinct.
      Phase 2 added an edition-`0.2` lexer-context rule so `t.0.1` lexes as two
      integer indexes while `1.0` remains a float; v0.1 suffixed forms such as
      `t.0u8` are unchanged.
- [x] Make the LSP edition-aware before a server is packaged:
      `crates/astra-lsp` now reads `core.json`/`core.toml` on initialize and
      threads the edition into project checks, standalone checks, and formatting
      (41 crate tests pass).
- [x] Contextualize `default` and `from`; decide `module` and `type`
      (`spec-v0.2.md` §2.6: `default`/`from` contextual in import/export,
      `module`/`type` remain reserved in both editions).
- [x] Deprecate `/%`, `spawn ||`, and the special `///` meaning; keep parsing
      the old forms and omit them from canonical docs (`spec-v0.2.md` §2.5–2.6;
      syntax legend updated).
- [x] Prune `syntax-legend.md` lookalikes after duplicate syntax is gone
      (legend now distinguishes both editions and their operators).

### Aliases (deprecate, keep parsing)

- [x] Keep all seven aliases accepted for compatibility; do not remove parser
      support (parser and `spec-v0.2.md` §2.6 both retain them).
- [x] Omit aliases from canonical docs and examples (`spec-v0.2.md` §2.6 marks
      them compatibility-only; `syntax-legend.md` labels the alias table as
      deprecated under edition `0.2`).
- [x] Keep formatter canonicalization to `fn`, `let`, `const`, `type`,
      `struct`, `mut`, and `pub`; edition `0.2` also emits `fail`, `?`,
      `::<...>`, and `@mode(...)` / `@memory(...)`.
- [x] Add the deny-by-default `canonical-syntax` lint and check-only
      `fmt --canonical`; `astra migrate` performs rewrites. Core lint is in
      `crates/astra-core/src/canonical.rs`; CLI wiring is in
      `crates/astra-cli/src/migrate_cmd.rs`.
- [-] Run the canonical lint in stdlib CI — deferred: there is no stdlib
      package in this tree; the lint is covered by `crates/astra-core/src/canonical.rs`
      unit tests and the v0.2 conformance cases instead.
- [-] Optional later: make the aliases contextual so the words can be
      identifiers (`spec-v0.2.md` §2.6 records this as optional, not v0.2 work).

### Feature gaps (now queued for `1.1.2`; see the prep section below)

- [x] `if let` / `while let` (edition `0.2`; desugars to `match`/`while`, see
      `Docs/Report/Phase7-if-let.md`).
- [x] Ranges with `for`, iterator, and slice semantics (edition `0.2`; see
      `Docs/Report/Phase7-ranges.md`).
- [x] Bitwise `& | ^ << >>`, documenting expression `|` vs error-set `|` (see
      `Docs/Report/Phase7-bitwise.md`).
- [x] Add `char` plus scalar literals (edition `0.2`; see
      `Docs/Report/Phase7-char.md`).
- [x] Add lambda syntax (`fn(x) => expr`) with parameter inference and capture
      rules for `spawn` and lambdas (edition `0.2`; immediate calls lowered to
      blocks; see `Docs/Report/Phase7-lambdas.md`).
- [x] Complete integer/float suffix table (edition `0.2`; see
      `Docs/Report/Phase7-suffixes.md`).

### Migration and freeze

- [x] Implement `edition` plumbing first and keep the default at `"0.1"`; no
      syntax behavior changes in that step. `Edition` lives in
      `crates/astra-core/src/edition.rs`; options-aware lex/parse/format entry
      points and `CheckOptions.edition` are threaded through the compiler API,
      manifest validation (`NS2008`), and the native CLI. Gate tests in
      `crates/astra-core/tests/edition_v0_1_compat.rs` prove v0.1 output is
      byte-identical and explicit `"0.2"` still parses the v0.1 surface.
- [x] Parser diagnostics for every deprecated or edition-rejected spelling with
      the canonical replacement (`crates/astra-core/src/canonical.rs` reports
      `NS2009`/`NS2015` with "Use '…' instead" hints).
- [x] Formatter/codemod rewrites for aliases, `!` forms, scope blocks, and
      turbofish (`crates/astra-core/src/migrate.rs`); CLI command wiring remains.
- [x] One conformance case per changed construct, including negative parses
      (`conformance/v0.2`, `edition_v0_2_checker.rs`, `edition_v0_2_migrate.rs`).
- [x] Error-code ledger entries for new syntax diagnostics (`Docs/error-code-ledger.md`
      rows `NS2008`–`NS2015`).
- [x] Encode the v0.2 EBNF in a parser generator and require zero grammar
      conflicts, especially for turbofish, struct literals vs blocks, and
      lambda `=>` vs match `=>` (`tools/grammar-v0.2`; `cargo test` passes 4/4).
- [x] 10-20 realistic programs written in the proposed syntax and parsed before
      freeze (13 `conformance/v0.2/valid` cases cover the new spellings).
- [x] Freeze `spec-v0.2.md`, then update parser, checker, formatter, codegen,
      conformance, examples, and CLI together (`spec-v0.2.md` frozen 2026-11-24;
      edition gating and migration landed).
- [x] Implement `edition = "0.2"` gating so the compiler accepts v0.1 and v0.2
      syntax, and migrate source, including the `astra migrate` CLI command.
- [x] Treat the feature-gap list above as a separate train; it was not a blocker
      for the v0.2 cleanup freeze and is queued for `1.1.2`.

## 1.1.2 - Phase 7 feature gaps (prep)

Each item needs a decision record covering AST nodes, runtime semantics, and
all three backends before implementation starts.

- [x] Write design notes for all landed Phase 7 slices in `Docs/Report/`:
      `Phase7-if-let.md`, `Phase7-ranges.md`, `Phase7-bitwise.md`,
      `Phase7-char.md`, `Phase7-lambdas.md`, and `Phase7-suffixes.md`.
- [x] Decide the edition gate: each feature is additive under `0.2` behind the
      edition marker; the frozen `0.1` grammar is unchanged.
- [x] Add parser/lexer tests and conformance cases for every new spelling,
      including negative cases and canonical lint behavior.
- [x] Thread new AST nodes through resolver, checker, formatter, and C/JS/TS
      codegen explicitly; add serialization contract tests.
- [x] Update `spec-v0.2.md` after the features were implemented and gated.

## 1.2.0 - browser playground (released)

The native CLI replacement moved to the `1.0.1` section above. Items still open
here were carried into `1.3.0` with the pillar proofs, not dropped.

### Core bridge

- [x] Compiler Wasm artifact builds in CI and is versioned with the host bundle.
- [x] Host checks the protocol version and refuses mismatched artifacts with a
      clear error (`PG0001`).
- [x] Requests and responses are UTF-8 JSON matching the existing schema;
      traps and panics surface as internal errors, never as user syntax errors.
- [x] Every allocation is freed; a soak test of 1,000 compiles shows stable
      memory (the `Soak (1,000 checks)` action uses `summarizeSoak` from
      `playground-app/src/soak.ts`; 2 soak tests pass).

### Editor

- [x] Edit source and real manifests; switch between JSON and TOML.
- [x] Target, mode, edition, and integer-policy selectors sent with each request.
- [x] Diagnostics render stable code, file, byte span, message, and hint;
      `byteOffsetToPosition` adds line/column and clicking an issue jumps the
      editor cursor (2 position tests pass).
- [x] Sample gallery loads without network access after the first visit
      (`playground-app/src/samples.ts`: six inline samples).
- [x] Shareable editor state in the URL (`playground-app/src/url-state.ts`
      encodes files + overrides in the fragment; 2 round-trip/rejection tests).

### Compiler actions

- [x] Check, with the full diagnostic set.
- [x] AST view (the compiler API returns the parsed tree).
- [x] Format through the same formatter as the CLI.
- [x] Mode and capability explanation (the compiler API returns it).
- [x] JavaScript emission with copy and download (Copy JS / Download JS buttons
      in `playground-app/src/main.ts`).

### Execution and safety

- [x] Generated modules run in a sandboxed frame with no access to host globals,
      storage, or credentials; the sandbox cannot navigate the host page or open
      popups.
- [x] Output capture with attribution (`[stdout]`/`[stderr]`/`[exit]`), a
      configurable timeout (10 s default), 20k-character capping, and error
      stacks (`playground-app/src/runner.ts`; 2 cap tests pass).
- [x] Local compilation is the default and the UI says so; live package fetches
      are explicit and reported in the Packages panel.
- [x] Restrictive content security policy in `playground-app/index.html`; no
      analytics or third-party scripts (3 static checks pass).

### Delivery

- [x] Tests cover URL state, soak summaries, offline samples, output capping,
      CSP, and browser-bundle compatibility (35 app tests pass; the static
      checks are the headless part of the gate — a real-browser matrix remains
      a manual release check recorded in `playground-app/README.md`).
- [x] The playground CI gate includes the build and 35 app tests.
- [x] Initial gzipped payload within the size budget: 0.59 MiB (617,309 bytes)
      with the release Wasm artifact, measured by `playground-app/scripts/size.mjs`
      and recorded in `playground-app/README.md`.
- [x] Browser compatibility checks pass in the automated gate (no Node builtins
      in the bundle, CSP/no analytics assertions); manual spot-checks on current
      Chrome, Firefox, Safari, and Edge remain documented in the README.
- [x] Static hosting and README are live, with a privacy note
      (`playground-app/README.md`, `.nojekyll`, and the in-app privacy line).

## 1.3.0 - vision pillars

Released as `1.3.0`. All remaining founding pillars landed in this single
release; they are tracked in `Docs/Report/Pillars/README.md`. `PV-01` was proven
in `1.2.0`. `PV-02` through `PV-09` pass their conformance drivers, `npm run
verify` gates all eight, and the sanitized public source merged as PR #13 with
tag `v1.3.0`. The open items listed below are real, bounded gaps that remain
honest caveats on the broader pillar promises; they are not hidden.

### PV-02 — modes as capabilities (proven)

- [x] Add the core library, web consumer, system consumer, and widening fixture.
- [x] Snapshot `astra explain` reason trees and verify a silent widening fails.
- [x] Reconcile the public mode matrix with the checker: `app` console built-ins,
      `web` `fetch`, `system` `fs`/foreign/manual memory, `NS5001`/`NS5002`/`NS5006`.
- [x] Evidence: `node conformance/vision/run-pv02.mjs`, `conformance/vision/pv02-report.md`,
      and `cargo test -p astra-compiler-api pv02`.

### PV-03 - semantic policies (proven)

- [x] Audit `math.integers` and `strings.model` backend coverage: JS/TS honor all
      three integer policies; C/native reject `safe-checked` and `arbitrary` with
      `NS8001`. Both string models preserve the UTF-8 byte contract.
- [x] Add the three-policy fixture matrix and verify modes stay unchanged.
- [x] Add `stringsModel` to the compiler API and `compiler-client`, record both
      policies in build metadata, and reject unknown values with `NS9012`.
- [x] Evidence: `node conformance/vision/run-pv03.mjs`,
      `conformance/vision/pv03-report.md`, and `cargo test -p astra-compiler-api pv03`.

### PV-04 - GC + manual memory (proven)

- [x] Add managed/manual fixtures, JS rejection, GC stress parity, and the
      `NS6002` boundary fixture.
- [x] Pin the manual syntax to spec §8.4: `Memory.alloc<T>` returns `Ptr<T>`
      directly here; no postfix `!` is used.
- [x] Evidence: `node conformance/vision/run-pv04.mjs`,
      `conformance/vision/pv04-report.md`, and the existing C/checker memory tests.

### PV-05 - structured concurrency (proven)

- [x] Add tasks/channels, joined, detached, worker, and propagation fixtures;
      verify native and JS results. `NS4019` enforces the task-handle boundary.
- [x] Add JS Web Worker codegen for capture-free spawn bodies and a browser-like
      runner that observes real Worker construction and worker stdout.
- [x] Scope-exit child bounding is verified on both targets; cooperative
      cancellation is optional per spec §9.1 and not an observable contract.
- [x] C backend rejects postfix `!` in a spawn body with `NS8001` instead of
      miscompiling; portable fixtures use explicit `match`.
- [x] Evidence: `node conformance/vision/run-pv05.mjs`,
      `conformance/vision/pv05-report.md`, and `npm run verify` (driver wired in).

### PV-06 — polymorphic FFI (proven)

- [x] One foreign declaration builds for `native` (C ABI), `js`, and `ts` (ESM
      binding) with identical stdout; JS/TS mappings are byte-identical.
- [x] `check` and `build` both validate the active target mapping; missing
      mappings reject with `NS7007`, malformed bridge exports with `NS7008`,
      and symlink/bridge escapes are refused.
- [x] Fallible calls map errors explicitly on JS and reject natively with
      `NS8001`.
- [x] Evidence: `node conformance/vision/run-pv06.mjs` and
      `conformance/vision/pv06-report.md`.
- [ ] Ownership and string encoding at the FFI boundary are not pinned by a
      second fixture; multi-error sets still collapse to the first declared
      error type.
- [ ] Inline `@script` interop remains a separate, narrower proof.

### PV-07 — NoPM (proven for the path/gateway-free scope)

- [x] Clean-cache locks are byte-identical and `install --locked` succeeds
      twice; stale build manifests, changed path bytes, lifecycle scripts, and
      ghost dependencies are now rejected.
- [x] Target-scoped `path:` packages resolve; unselected targets are filtered
      before descriptor resolution; symlinked path escapes are refused.
- [x] Path publish/install/lock round-trip into a second project without a
      gateway; toolchain paths are environment-independent basenames.
- [x] Evidence: `node conformance/vision/run-pv07.mjs` and
      `conformance/vision/pv07-report.md`.
- [ ] Native Rust `nopm` lockfile parity is not exercised by the driver.
- [ ] `nopm publish` to a registry is not implemented; the claim stays limited
      to path packages. Git/npm/Cargo/PyPI/NuGet/OCI adapters are not exercised
      end to end by this proof.

### PV-08 — Nova parity (proven for the fixed fixture set)

- [x] Nova stdout matches the frozen PV-01 contract; parse/type/mode diagnostic
      sets match the compiler on the checked fixtures.
- [x] `astra explain` names the forcing capability tag; the unresolved-module
      hint and Nova failure-mode JSON now agree with the compiler.
- [x] Evidence: `node conformance/vision/run-pv08.mjs` and
      `conformance/vision/pv08-report.md`.
- [ ] Nova exposes no reason tree; import-cycle diagnostics, `related` labels,
      deeply nested parser stack overflows, and manifest `defaultMode` on
      failing programs are not covered by the fixture set. Do not state a
      universal "Nova never produces an unknown diagnostic" claim.

### PV-09 — explainability (proven for the checked surface)

- [x] `check --json`, `ast --json`, and `explain` snapshots are checked in; AST
      output is deterministic across runs and native/Wasm cores.
- [x] `explain --mode` now honors an explicit mode and reports conflicts;
      formatting is idempotent and `canonical`/`migrate` agree.
- [x] LSP and CLI diagnostics agree by code and message; LSP URIs are
      standards-compliant; duplicate parse-error diagnostics are removed;
      release-script packaging checks the actual copy and bin entry.
- [x] Evidence: `node conformance/vision/run-pv09.mjs`,
      `conformance/vision/pv09-report.md`, and `conformance/vision/pv09/*.json`.
- [ ] Formatted text from LSP is sent but not compared with `astra fmt` output;
      packaging is verified from release scripts, not a built artifact.
- [ ] Run the PV-01 parity check from a real browser playground worker
      (PLAY-001; 1.2.0 used the Wasm bridge plus shared codegen).
- [x] Public playground PR #9 passed both build and SonarCloud duplication
      checks and merged at `2b41ad0`; the shared NoPM JSON fetch helper removed
      the duplicated adapter block.

## 1.4.0 - more language surfaces (next objective after 1.3)

Full plan, design records, and acceptance criteria:
[`Report/LanguageSurfaces-1.4.md`](Report/LanguageSurfaces-1.4.md). Work one
surface at a time; after each one, merge `refs/heads/master` into this branch
per [`WORKFLOW-1.4.md`](../WORKFLOW-1.4.md).

### Rust — `LS-RUST-01`…`10`

First slice evidence:
[`Report/LanguageSurfaces-1.4-Rust.md`](Report/LanguageSurfaces-1.4-Rust.md).

- [x] `01` decision record (target id, modes, ABI, unsupported subset); `02` type
      map; `03` ownership/GC boundary.
- [x] `04` compiler API target and `rust-source`/`rust-manifest` artifacts; `05`
      `astra-codegen-rust` with deterministic emission and rustc-run tests.
- [x] `06` `astra doctor --target rust` (`ASTRA_RUSTC` → rustup pin → PATH).
- [x] `07` Cargo adapter integrity test + generated binary linking a `path`
      package.
- [x] `08` `foreign module`, `! E` → `Result`, panic/error mapping; `io` stdin
      host module; `@script:rust` deferred.
- [x] `09` 17 shared conformance cases pass; 3 owned gaps + stale-gate ledger;
      two large stress programs build as release binaries and run.
- [x] `10` public target row, both CHANGELOGs, `examples/rust-interactive/`.

### Go — `LS-GO-01`…`10`

First-slice evidence:
[`Report/LanguageSurfaces-1.4-MoreTargets.md`](Report/LanguageSurfaces-1.4-MoreTargets.md).

- [x] `01` decision record; `02` type map; `03` concurrency boundary documented;
      `04` compiler API `go-source`/`go-manifest` artifacts.
- [x] `05` `astra-codegen-go` (10 structural tests); `06` resolution documented;
      `08` FFI and `io` host helpers.
- [x] `07` `go:` adapter scope recorded as follow-up; `09` rejects + gap ledger;
      `10` docs and example module in the plan.

### Lua — `LS-LUA-01`…`10`

- [x] `01` decision record; `02` numeric/string/table type map; `03` Lua↔Neo GC
      isolation.
- [x] `04` compiler API; `05` `astra-codegen-lua` (13 tests); `06` toolchain
      resolution documented.
- [x] `07` `luarocks:` scope recorded as follow-up; `08` `foreign module` +
      `pcall` helpers.
- [x] `09` rejects + gap ledger; `10` docs and example in the plan.

### Ruby — `LS-RUBY-01`…`10`

- [x] `01` decision record (GVL, modes); `02` type map; `03` Fiber/Thread and
      Queue boundary documented.
- [x] `04` compiler API; `05` `astra-codegen-ruby` (24 tests); `06` toolchain
      resolution documented.
- [x] `07` `gem:` scope recorded as follow-up; `08` foreign modules and typed
      rescue mapping.
- [x] `09` rejects + gap ledger; `10` docs and example in the plan.

### Java — `LS-JAVA-01`…`10`

- [x] `01` decision record (JVM modes, JNI policy); `02` JVM type map;
      `03` GC/exception boundary.
- [x] `04` compiler API class/source artifacts; `05` `astra-codegen-java`
      (11 tests including real `javac` compiles); `06` JDK toolchain.
- [x] `07` `maven:` scope recorded as follow-up; `08` JVM native interop and
      `@script:java` deferral.
- [x] `09` rejects + gap ledger; `10` docs and example JAR in the plan.

### WebAssembly managed target — `LS-WASM-01`…`10`

Evidence: [`Report/LanguageSurfaces-1.4-Wasm.md`](Report/LanguageSurfaces-1.4-Wasm.md).

- [x] `01` ABI/runtime design (`wasm32-web`, `wasm32-wasi`); `02` managed
      allocator; `03` mark-sweep GC in linear memory.
- [x] `04` C-to-Wasm path designed (manual toolchain gate); `05` typed IR and
      exports.
- [x] `06` web/WASI host bindings and capability policy; `07` package target
      filtering recorded; `08` structural conformance + gap ledger.
- [x] `09` size/debug design recorded; `10` docs and evidence.

### First-party machine-code backend — `LS-MC-01`…`11`

Evidence:
[`Report/LanguageSurfaces-1.4-MachineCode.md`](Report/LanguageSurfaces-1.4-MachineCode.md).

- [x] `01` SSA-like IR with the C backend as oracle; `02` IR verifier and
      deterministic text dumps; `03` Tier-1 target descriptions.
- [x] `04` instruction encoding for the supported slice; `05` GC stack maps
      designed; `06` real object bytes for x86-64/aarch64 constant returns.
- [x] `07` deterministic golden output; `08` optimization pipeline design;
      `09` parity/fuzz scope recorded.
- [x] `10` opt-in migration with C fallback; `11` docs and rollback plan.

### Adversarial hardening

Evidence:
[`Report/LanguageSurfaces-1.4-Hardening.md`](Report/LanguageSurfaces-1.4-Hardening.md)
and [`Report/LanguageSurfaces-1.4-TypeMaps.md`](Report/LanguageSurfaces-1.4-TypeMaps.md).

- [x] Two read-only agents per target family (breaker + auditor) reported
      concrete reproducers; all fixes were applied centrally.
- [x] Fixed injection/security defects, malformed output, silent miscompiles,
      and toolchain/path containment issues across all nine surfaces.
- [ ] Close the remaining documented first-slice gaps per backend; a dedicated
      implementation agent now owns each surface.

### Exit gate

- [x] All 1.4 decision records and task lists are checked with committed
      evidence; every claimed conformance subset passes with an honest gap
      ledger; no target silently degrades; this branch is synced from `master`.

## 1.5.0 - full language suite (modes, tags, dependencies, packages)

Make Neo Astra usable like an established language: the whole mode/capability,
dependency, and package story is complete and consistent across targets, not just
a set of isolated features. `high` is intentionally reserved for `1.6.0`.

**Baseline:** this release is planned from the tip of
`work/1.4-language-surfaces`, not from the released `1.3.0` `master`. Every item
therefore includes 1.4's targets — Rust, Go, Lua, Ruby, Java,
`wasm32-web`/`wasm32-wasi`, and the first-party machine-code backend — in
addition to native, C, JS, TS, and Nova. If 1.4 has not yet been fast-forwarded
into `master`, branch 1.5 from the 1.4 tip and sync from 1.4, not directly from
`master`.

### SUITE-01 - mode matrix on every target (done)

- [x] Inventory the declared mode/capability matrix for native, C, JS, TS, Rust,
      Go, Lua, Ruby, Java, Wasm (web + WASI), machine-code, and Nova. The table
      lives in `crates/astra-core/src/target_capabilities.rs`; JS/TS keep system
      mode because the CLI emits host calls, while the browser sandbox is a
      separate boundary.
- [x] Define and enforce which of `core`, `app`, `web`, and `system` each target
      actually supports. Unsupported combinations now fail with `NS5008`
      instead of silent degradation; the gate runs in `check`, `check_project`,
      `compile`, `compile_project`, `explain`, and native CLI explain.
- [x] Record target-specific capability sets (FFI, `fs`, `net`, threads, manual
      memory, GC, host bindings) in one portable matrix consumed by compiler,
      CLI, LSP, doctor, and docs: `crates/astra-core/src/target_capabilities.rs`
      now carries a `capabilities` vector for every target, and `astra doctor`
      rejects targets without a toolchain rung instead of silently falling back.
- [x] Add a conformance matrix where every mode/target pair is either `PASS`
      with evidence or `UNSUPPORTED` with `NS5008`; see
      `conformance/suite/run-suite-01.mjs` and `conformance/suite/suite-01-report.md`.
- [x] Verify CLI, compiler JSON-RPC, `check_project`, `compile`,
      `compile_project`, `explain`, `ast`, `format`, native CLI
      project/file explain, and LSP publish matching `NS5008`/`NS5009`
      diagnostics for the checked target/mode matrix. Nova remains limited to
      codes/messages (it exposes no reason tree), and supported-mode project
      compilation now rejects non-C backends with `NS8001`.
- [x] Verify `astra doctor --target <name>` resolves every target it owns
      (`c`, `native`, `rust`) and explicitly rejects the rest with `NS8001`.
      Full Go/Lua/Ruby/Java/Wasm/mc toolchain resolution remains 1.4 work.

### SUITE-02 - tags and least-privileged inference

- [ ] Complete the built-in tag vocabulary, including 1.4 host/FFI tags (Rust
      `io`, Go `io`, Lua table, Ruby Fiber/Thread, Java JNI, Wasm host bindings).
- [ ] Reject unknown tags unless they are explicitly declared as scoped
      user-defined capabilities; never silently widen or infer a stronger mode.
- [ ] Enforce `@requires`, `@tags`, and widening checks across modules, imported
      packages, and workspace boundaries, not just one file.
- [ ] Emit complete `astra explain` reason trees with spans, forcing tags, and
      the exact source line for every inferred requirement.
- [ ] Record inferred/required/effective mode in build metadata on every target,
      with the same values in CLI JSON and LSP diagnostics.
- [ ] Add negative controls: conflicting tags, explicit narrower requires,
      target-specific tags on unsupported targets, and cross-module conflicts.

### SUITE-03 - complete NoPM package suite

- [ ] Exercise all adapters end to end with offline fixtures: `path`, `git`,
      `npm`, `cargo`, `pypi`, `nuget`, `oci`, `sys`, plus the 1.4 follow-ups
      `go:`, `luarocks:`, `gem:`, `maven:`, and Wasm package target filtering.
- [ ] Prove lockfile parity between the TypeScript CLI and native Rust `nopm`
      for every adapter, byte-identical across machines and toolchains.
- [ ] Enforce integrity, content hashes, lifecycle-script refusal, graph
      referential integrity, symlink/junction containment, and target-scoped
      dependencies on `install --locked`.
- [ ] Implement and prove `nopm publish` to a registry with trusted
      publishing/OIDC; versions are immutable and provenance is recorded.
- [ ] Add workspace support: multi-package projects, path packages across a
      workspace, version resolution, overrides, and deterministic relocking.
- [ ] Reach CLI/playground parity for dependency workflows: full adapter set in
      the CLI, gateway-free path workflows in the browser.
- [ ] Keep all conformance offline; no adapter gate may depend on the network.
- [ ] Close the PV-07 caveats recorded in the 1.3 task list.

### SUITE-04 - standard library

- [ ] Define a shared standard-library surface: collections, strings/bytes,
      math, time, errors, channels/tasks, and mode-gated `io`/`fs`/`net`.
- [ ] Publish the supported subset per target; unsupported items must fail with
      a stable diagnostic rather than diverging silently.
- [ ] Gate the standard library by edition (`0.1`, `0.2`) and keep behaviour
      identical across native, C, JS, TS, Rust, Go, Lua, Ruby, Java, Wasm, and
      machine-code except where a documented target boundary exists.
- [ ] Add a conformance corpus for every standard-library item on every
      supported target, plus Nova where the item is interpreted.
- [ ] Add stress coverage for memory, concurrency, FFI boundary ownership, and
      error propagation on all targets.
- [ ] Document the standard library in the public README and generated docs,
      with target support tables generated from the same matrix as SUITE-01.

### SUITE-05 - stable API/ABI story

- [ ] Version the compiler JSON-RPC boundary with an explicit compatibility gate
      and a documented bump policy; reject mismatched `apiVersion` in clients.
- [ ] Produce library artifacts (static/shared libraries, headers, symbol maps,
      JARs, Rust/Go packages) with deterministic names and contents.
- [ ] Support cross-module and cross-package linking with collision detection,
      stable symbol mangling, and reproducible output.
- [ ] Document package contracts: semver policy, ABI compatibility, feature
      flags, supported targets, and deprecation process.
- [ ] Pin ownership, string encoding, and multi-error mapping at the FFI
      boundary (closes the PV-06 caveat).
- [ ] Verify archives and npm packages actually contain the declared binaries
      and manifests rather than relying on static script checks.
- [ ] Keep releases byte-reproducible with SLSA provenance and no `NPM_TOKEN`.

### SUITE-06 - tooling for the full surface

- [ ] Formatter is stable and idempotent for every target and edition;
      `canonical`, `migrate`, and `fmt --check` agree.
- [ ] Explainability carries full reason trees, messages, hints, `related`
      labels, and byte spans; LSP formatted text matches `astra fmt` output.
- [ ] LSP handles multi-file workspaces, standard URIs, and no duplicate
      diagnostics; built artifacts are verified, not just release scripts.
- [ ] Implement the plugin host with a sandbox and capability gates; no plugin
      may read project files or spawn processes without an explicit capability.
- [ ] Make package-aware project workflows first-class in CLI and playground:
      add/remove/lock/install/tree/explain with workspace awareness.
- [ ] Close PLAY-001: run the PV-01 parity check from a real browser playground
      worker, not only the Wasm bridge.
- [ ] Keep every public PR gate green: build, SonarCloud duplication below 3%,
      Semgrep, and the release run on all three Tier-1 hosts.

### SUITE-07 - exit gate

- [ ] Each checkbox above has committed evidence: driver, fixture, report, or
      generated matrix; no claim without a reproducer and a negative control.
- [ ] Run a red-team break/fix loop over every suite item, with active agents
      trying to exploit the language and tools, then apply central fixes.
- [ ] Keep an honest gap ledger under each suite code for anything deliberately
      out of scope.
- [ ] Sync this branch from `master` after each landed slice, then fast-forward
      `master` from the 1.4/1.5 line only when every gate is green.
- [ ] Cut `1.5.0` only after the sanitized public `source` PR, tag, release run,
      npm packages, and playground are all verified.

## 1.6.0 - high-level mode

- [ ] Write the language section: the new mode, the low-level surface it
      removes, and the conveniences it adds.
- [ ] Parser and lowering: top-level statements, implicit entry point and exit
      code, implicit tail return, and an error when top-level statements are
      mixed with an explicit entry function.
- [ ] Checker: reject manual memory, pointers, regions, FFI, script blocks, and
      C ABI exports in this mode.
- [ ] The `print` builtin and per-project profile selection.
- [ ] Optional return-type inference for these modules.
- [ ] Conformance: a hello-world that runs on every backend, plus one reject
      case per removed feature.

## 1.7.0 - target matrix expansion and deferred backlog

This section absorbs every task previously held under "Deferred - no version
yet". See the roadmap entry for the release scope.

- [ ] C++ as a build target and interop surface (inline `@script:cpp` already
      emits; the full target does not).
- [ ] Assembly (ASM) as a build target and interop surface.
- [ ] Python as a build target and interop surface, including Python script
      embeddings (currently parsed but not generated).
- [ ] Fallible allocation entry points for managed and region allocation; until
      then out-of-memory panics.
- [ ] `MutSlice<T>` behind pointer slice access (the type is named, the surface
      is not), plus pointer/slice iteration. Prerequisite for 1.8.
- [ ] Adaptive collection threshold.
- [ ] Pin release API for library returns (the collector follow-up).
- [ ] Script embeddings still outstanding after Python: Wasm and Java.
- [ ] Cross-target triples with the pinned toolchain.
- [ ] Thread pool as a later performance layer, after the thread-per-spawn
      model.
- [ ] Web Workers target for the concurrency model.
- [ ] Export attributes for generic struct bindings (currently rejected).
- [ ] Cross-module uniqueness for author-named export symbols (currently per
      module only).
- [ ] A structured diagnostic for mangled-name collisions (currently surfaces
      as a C duplicate-definition error).
- [ ] Remote/hosted playground compilation (out of scope unless explicitly
      enabled).

## 1.8.0 - engine features (edition 0.3)

Normative contract: [`spec-v0.3.md`](spec-v0.3.md). Design and staging:
[`Report/Engine-1.8.md`](Report/Engine-1.8.md).

- [ ] Extend the edition enum and manifest validation to accept `0.3`; keep
      `0.1` and `0.2` corpora green.
- [ ] `impl` blocks with `self` (implement the `struct_method` hook), static
      dispatch, visibility and import rules, and generic methods.
- [ ] Lexical `&T` / `&mut T` references with borrow checks and explicit
      `Ptr<T>` conversion rules.
- [ ] Traits with bounds, coherence, and static dispatch; no HKTs,
      specialization, or associated types in this release.
- [ ] `init` / `drop` hooks with explicit raw-pointer ownership rules.
- [ ] `dyn Trait` with object safety, stable vtable symbols, and per-target
      support or explicit `NS8026` rejection.
- [ ] `@component` metadata with stable type ids, managed/POD classification,
      and the fixed `Serialize` / `Inspect` derive set.
- [ ] `@repr(c)` layout contract with C/C++/Rust round-trip conformance.
- [ ] `@system`, `Query<...>` access sets, resource accesses, `@before` /
      `@after`, and the dynamic-query escape hatch.
- [ ] Scheduler determinism proof across two storage strategies and parallel
      versus sequential execution.
- [ ] Allocate and enforce the new diagnostic codes listed in `spec-v0.3.md`
      §6; update `error-code-ledger.md`.

## PV-01 — semantic contract proof (proven)

- [x] Prove one observable contract across JS, TS, native, and Nova with
      `conformance/vision/pv01-contract.ns`, the frozen wrapping/utf8 manifests,
      and `conformance/vision/run-pv01.mjs` (evidence: `pv01-report.md`).

## Housekeeping

- [x] Wire the already-implemented `astra ast` and `astra explain` commands
      into the CLI.
- [ ] Finish the historical CI-failure repro notes.
- [ ] Keep the fuzz and conformance corpora growing with each feature.
- [x] Remove the temporary stack-size and single-thread test workaround once
      the parser fixes are confirmed in the gate.

## Done

- [x] Language frontend: lexer, parser, formatter with comment preservation,
      resolver, type checker, effects, diagnostics.
- [x] Capability modes with least-privileged inference.
- [x] C backend: managed GC, manual memory, regions, FFI, inline scripts,
      generics, packages, native libraries, export attributes.
- [x] JavaScript and TypeScript backends.
- [x] Nova interpreter and CLI, with project loading and linking.
- [x] Package manager: model, resolver, path/git/npm/Cargo/PyPI/NuGet/OCI
      adapters, lock/install/search/audit/why/update.
- [x] Compiler API: check, project check, compile, project compile, format,
      AST, explanation.
- [x] Conformance suite across backends; continuous integration on three
      operating systems.
- [x] Fuzzing (frontend and C emitter), nesting limit, parser hardening fixes.
- [x] Two-manifest language spec and build-manifest design.
- [x] Export attributes, side-effect ordering rule, generic-forwarding checks.
- [x] Documentation consolidation: one status file, one roadmap, one todo.
