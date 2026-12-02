// PV-07 proof driver: deterministic NoPM lockfile across target-scoped path
// packages, locked installs from a clean cache, target filtering, integrity and
// lifecycle policy, and a path publish/install/lock round-trip. The optional
// registry gateway is never contacted; `nopm publish` is explicitly out of scope.
//
// Run from anywhere: node conformance/vision/run-pv07.mjs
// Overrides: NOPM_CLI
import { spawnSync } from "node:child_process";
import {
  cpSync,
  existsSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const HERE = dirname(fileURLToPath(import.meta.url));
const ROOT = resolve(HERE, "..", "..");
const NOPM = process.env.NOPM_CLI ?? join(ROOT, "orchestrator/packages/nopm/dist/cli.js");
const REPORT = join(HERE, "pv07-report.md");

const checks = [];
const record = (name, ok, detail) => checks.push({ name, ok, detail });

function run(args, cwd) {
  const result = spawnSync(process.execPath, [NOPM, ...args], {
    cwd,
    encoding: "utf8",
    maxBuffer: 16 * 1024 * 1024,
    windowsHide: true,
  });
  if (result.error) throw result.error;
  return { status: result.status ?? 1, stdout: result.stdout ?? "", stderr: result.stderr ?? "" };
}

function parseJson(result, label) {
  try {
    return JSON.parse(result.stdout);
  } catch {
    throw new Error(`${label} did not print JSON (status ${result.status}):\n${result.stdout}\n${result.stderr}`);
  }
}

function lock(dir) {
  rmSync(join(dir, ".astra"), { recursive: true, force: true });
  rmSync(join(dir, "core.lock.json"), { force: true });
  const result = run(["lock", dir, "--json"], ROOT);
  return { result, json: parseJson(result, "lock") };
}

function installLocked(dir) {
  return run(["install", dir, "--locked", "--json"], ROOT);
}

const project = mkdtempSync(join(tmpdir(), "pv07-"));
let report;
try {
  const app = join(project, "pv07-project");
  const consumer = join(project, "pv07-consumer");
  cpSync(join(HERE, "pv07-project"), app, { recursive: true });
  cpSync(join(HERE, "pv07-consumer"), consumer, { recursive: true });

  const first = lock(app);
  const firstLock = readFileSync(join(app, "core.lock.json"), "utf8");
  const second = lock(app);
  const secondLock = readFileSync(join(app, "core.lock.json"), "utf8");
  record(
    "clean-cache lock is byte-identical",
    first.result.status === 0 &&
      second.result.status === 0 &&
      first.json.packages === 3 &&
      firstLock === secondLock,
    `packages=${first.json.packages}, bytes=${firstLock.length}`,
  );

  const installed = installLocked(app);
  const installedAgain = installLocked(app);
  record(
    "install --locked succeeds twice",
    installed.status === 0 && installedAgain.status === 0,
    parseJson(installed, "install").command ?? "(no command)",
  );

  const locked = JSON.parse(firstLock);
  const packages = Object.fromEntries(locked.packages.map((entry) => [entry.id, entry]));
  record(
    "target-scoped path packages resolve",
    JSON.stringify(packages["path:packages/webdep"]?.targets) === '["web"]' &&
      JSON.stringify(packages["path:packages/nativedep"]?.targets) === '["native"]' &&
      JSON.stringify(packages["path:packages/local"]?.targets) === '["native","web"]',
    `web=${JSON.stringify(packages["path:packages/webdep"]?.targets)}, native=${JSON.stringify(packages["path:packages/nativedep"]?.targets)}`,
  );
  record(
    "lifecycle scripts disabled by default",
    locked.packages.every((entry) => entry.lifecycleScripts === false),
    `${locked.packages.length} packages`,
  );

  const manifestPath = join(app, "core.json");
  const manifest = JSON.parse(readFileSync(manifestPath, "utf8"));
  delete manifest.dependencies["web-dep"];
  writeFileSync(manifestPath, `${JSON.stringify(manifest, null, 2)}\n`);
  const changed = lock(app);
  const changedLock = readFileSync(join(app, "core.lock.json"), "utf8");
  const changedParsed = JSON.parse(changedLock);
  record(
    "removing a dependency changes the lockfile",
    changed.result.status === 0 &&
      changedLock !== firstLock &&
      changedParsed.packages.length === 2 &&
      !changedLock.includes("path:packages/webdep"),
    `${changedParsed.packages.length} packages after removal`,
  );
  record(
    "no registry gateway configured",
    manifest.registry === undefined && !firstLock.includes('"registry": "http'),
    "path sources only",
  );

  // Publish/install/lock round-trip, narrowed to a local path package.
  const consumerLock = lock(consumer);
  const consumerInstall = installLocked(consumer);
  const consumerLockText = readFileSync(join(consumer, "core.lock.json"), "utf8");
  record(
    "path publish/install/lock round-trip",
    consumerLock.result.status === 0 &&
      consumerInstall.status === 0 &&
      consumerLockText.includes("path:packages/local"),
    "path package locked by second project",
  );

  // Adversarial checks: the lockfile must enforce policy, not merely record it.
  const tamperedBuild = join(project, "tampered-build");
  cpSync(app, tamperedBuild, { recursive: true });
  lock(tamperedBuild);
  const tamperedBuildManifest = JSON.parse(readFileSync(join(tamperedBuild, "build.json"), "utf8"));
  tamperedBuildManifest.targets.web.mode = "core";
  writeFileSync(join(tamperedBuild, "build.json"), `${JSON.stringify(tamperedBuildManifest, null, 2)}\n`);
  const staleBuild = installLocked(tamperedBuild);
  record(
    "locked install rejects a stale build manifest",
    staleBuild.status !== 0 && /NP0009/u.test(staleBuild.stdout + staleBuild.stderr),
    (staleBuild.stderr || staleBuild.stdout).trim().slice(0, 120),
  );

  const tamperedSource = join(project, "tampered-source");
  cpSync(app, tamperedSource, { recursive: true });
  lock(tamperedSource);
  writeFileSync(join(tamperedSource, "packages/local/src/lib.ns"), "module local\n\npub fn value() -> i32 { return 99 }\n");
  const staleSource = installLocked(tamperedSource);
  record(
    "locked install rejects changed path-package bytes",
    staleSource.status !== 0 && /NP0011/u.test(staleSource.stdout + staleSource.stderr),
    (staleSource.stderr || staleSource.stdout).trim().slice(0, 120),
  );

  const tamperedPolicy = join(project, "tampered-policy");
  cpSync(app, tamperedPolicy, { recursive: true });
  lock(tamperedPolicy);
  const policyLockPath = join(tamperedPolicy, "core.lock.json");
  const policyLock = JSON.parse(readFileSync(policyLockPath, "utf8"));
  policyLock.packages[0].lifecycleScripts = true;
  policyLock.packages[0].dependencies = ["path:packages/ghost"];
  writeFileSync(policyLockPath, `${JSON.stringify(policyLock, null, 2)}\n`);
  const badPolicy = installLocked(tamperedPolicy);
  record(
    "locked install rejects lifecycle scripts and ghost dependencies",
    badPolicy.status !== 0 && /NP0008/u.test(badPolicy.stdout + badPolicy.stderr),
    (badPolicy.stderr || badPolicy.stdout).trim().slice(0, 120),
  );

  const scoped = join(project, "unselected-target");
  cpSync(app, scoped, { recursive: true });
  const scopedManifest = JSON.parse(readFileSync(join(scoped, "core.json"), "utf8"));
  scopedManifest.dependencies["unused"] = {
    source: "path",
    path: "packages/does-not-exist",
    targets: ["bogus-target"],
  };
  writeFileSync(join(scoped, "core.json"), `${JSON.stringify(scopedManifest, null, 2)}\n`);
  const scopedLock = lock(scoped);
  record(
    "unselected target dependencies are ignored before resolution",
    scopedLock.result.status === 0,
    `status ${scopedLock.result.status}`,
  );

  record(
    "toolchain path is environment-independent",
    firstLock.includes('"path": "gcc"') && !/"path": "[A-Za-z]:[\\/]/u.test(firstLock),
    "toolchain path normalized to basename",
  );

  const allPass = checks.every((check) => check.ok);
  report = [
    "# PV-07 evidence report",
    "",
    `Generated: ${new Date().toISOString()}`,
    "Fixtures: `conformance/vision/pv07-project/` and `conformance/vision/pv07-consumer/`.",
    "Runner: `node conformance/vision/run-pv07.mjs` (`npm run conformance:pv07`).",
    "",
    "## Gate",
    "",
    "| Check | Result | Evidence |",
    "|---|---|---|",
    ...checks.map(
      (check) => `| ${check.name} | ${check.ok ? "PASS" : "FAIL"} | ${check.detail.replaceAll("|", "\\|").replaceAll("\n", "<br>")} |`,
    ),
    "",
    "## Notes",
    "",
    "- Dependency-level `targets` are now honored during target-scoped resolution.",
    "- `nopm publish` is not implemented. The public claim is narrowed to path-package round-trips; the registry gateway remains optional and is never contacted by this proof.",
    "- Integrity verification and lifecycle-script refusal are enforced by the store, and all locked packages here record `lifecycleScripts: false`.",
    "",
    "## Verdict",
    "",
    allPass
      ? "PROVEN — NoPM produces a byte-identical lockfile from clean caches, honors target scopes, keeps lifecycle scripts disabled, shows lockfile diffs when dependencies change, and round-trips a path package into a second project without a gateway."
      : "PARTIAL — see the failing checks above.",
    "",
  ].join("\n");
  writeFileSync(REPORT, report);
  process.stdout.write(`${allPass ? "PV-07 PROVEN" : "PV-07 PARTIAL"} — report: ${REPORT}\n`);
  if (!allPass) process.exitCode = 1;
} finally {
  rmSync(project, { recursive: true, force: true });
}
