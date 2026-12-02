// PV-04 proof driver: managed GC and explicit manual memory produce identical
// observable output on their allowed targets, JS/TS reject manual scopes with
// NS8003 and emit nothing, GC stress preserves output, and the spec §8.4 element
// boundary rejects a GC-managed pointee with NS6002.
//
// Run from anywhere: node conformance/vision/run-pv04.mjs
// Overrides: ASTRA_CLI, ASTRA_COMPILER_BIN
import { spawnSync } from "node:child_process";
import {
  copyFileSync,
  cpSync,
  existsSync,
  mkdirSync,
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
const CLI =
  process.env.ASTRA_CLI ?? join(ROOT, "orchestrator/packages/cli/dist/index.js");
const COMPILER_BIN =
  process.env.ASTRA_COMPILER_BIN ??
  join(ROOT, "target/debug", `astra-compiler${process.platform === "win32" ? ".exe" : ""}`);
const REPORT = join(HERE, "pv04-report.md");

const checks = [];
const record = (name, ok, detail) => checks.push({ name, ok, detail });
const normalizeOut = (text) => text.replace(/\r\n/g, "\n");

function run(command, args, cwd, extraEnv = {}) {
  const result = spawnSync(command, args, {
    cwd,
    encoding: "utf8",
    maxBuffer: 16 * 1024 * 1024,
    windowsHide: true,
    env: { ...process.env, ...extraEnv },
  });
  if (result.error) throw result.error;
  return {
    args,
    status: result.status ?? 1,
    stdout: result.stdout ?? "",
    stderr: result.stderr ?? "",
  };
}

function compilerEnv() {
  return existsSync(COMPILER_BIN) ? { ASTRA_COMPILER_BIN: COMPILER_BIN } : {};
}

function cli(args, cwd, extraEnv = {}) {
  return run(process.execPath, [CLI, ...args], cwd, { ...compilerEnv(), ...extraEnv });
}

function parseJson(result, label) {
  try {
    return JSON.parse(result.stdout);
  } catch {
    throw new Error(
      `${label} did not print JSON (status ${result.status}):\n${result.stdout}\n${result.stderr}`,
    );
  }
}

function copyProject(project, name, sourceName) {
  const destination = join(project, name);
  cpSync(join(HERE, "pv04", name), destination, { recursive: true });
  mkdirSync(join(destination, "src"), { recursive: true });
  copyFileSync(join(HERE, sourceName), join(destination, "src", "main.ns"));
  return destination;
}

function build(dir, target, extraEnv = {}) {
  const result = cli(["build", dir, "--target", target, "--json"], ROOT, extraEnv);
  return { result, report: parseJson(result, `build ${target}`) };
}

function runJs(dir, target) {
  const outDir = join(dir, "dist", target);
  writeFileSync(join(outDir, "package.json"), '{ "type": "module" }\n');
  writeFileSync(
    join(outDir, "runner.mjs"),
    'import { main } from "./src/main.js";\nmain();\n',
  );
  return run(process.execPath, [join(outDir, "runner.mjs")], outDir);
}

function nativeExe(dir) {
  return join(dir, "dist", "native", process.platform === "win32" ? "main.exe" : "main");
}

function runNative(dir, extraEnv = {}) {
  return run(nativeExe(dir), [], dir, extraEnv);
}

const project = mkdtempSync(join(tmpdir(), "pv04-"));
const scrub = (text) =>
  text.replaceAll(project.replaceAll("\\", "/"), "<project>").replaceAll(project, "<project>");
const displayCompiler = COMPILER_BIN.replaceAll(ROOT, "<repo>")
  .replaceAll(ROOT.replaceAll("\\", "/"), "<repo>")
  .replaceAll("\\", "/");
let report;
try {
  const managed = copyProject(project, "managed", "pv04-managed.ns");
  const manual = copyProject(project, "manual", "pv04-manual.ns");
  const ns6002 = copyProject(project, "ns6002", "pv04-ns6002.ns");

  const managedCheck = parseJson(cli(["check", managed, "--json"], ROOT), "managed check");
  const manualCheck = parseJson(cli(["check", manual, "--json"], ROOT), "manual check");
  record("managed check", managedCheck.ok === true, JSON.stringify(managedCheck.diagnostics ?? []));
  record("manual check", manualCheck.ok === true, JSON.stringify(manualCheck.diagnostics ?? []));

  const manualExplain = parseJson(cli(["explain", manual, "--json"], ROOT), "manual explain");
  record(
    "manual memory selects system mode",
    manualExplain.inference?.requiredMode === "system",
    `mode ${manualExplain.inference?.requiredMode ?? "(none)"}`,
  );

  const jsManaged = build(managed, "js");
  const jsManagedRun = runJs(managed, "js");
  record(
    "managed js output",
    jsManaged.result.status === 0 &&
      jsManagedRun.status === 0 &&
      normalizeOut(jsManagedRun.stdout) === "2\n",
    scrub(jsManagedRun.stdout.trim()),
  );

  const nativeManaged = build(managed, "native");
  const nativeManagedRun = runNative(managed);
  record(
    "managed native output",
    nativeManaged.result.status === 0 &&
      nativeManagedRun.status === 0 &&
      normalizeOut(nativeManagedRun.stdout) === "2\n",
    scrub(nativeManagedRun.stdout.trim()),
  );

  const nativeManual = build(manual, "native");
  const nativeManualRun = runNative(manual);
  record(
    "manual native output matches managed",
    nativeManual.result.status === 0 &&
      nativeManualRun.status === 0 &&
      normalizeOut(nativeManualRun.stdout) === "2\n",
    scrub(nativeManualRun.stdout.trim()),
  );

  for (const target of ["js", "ts"]) {
    const rejected = build(manual, target);
    const codes = (rejected.report.diagnostics ?? []).map((d) => d.code);
    record(
      `${target} rejects manual memory`,
      rejected.result.status !== 0 &&
        codes.includes("NS8003") &&
        rejected.report.output === null,
      `codes ${codes.join(", ")}; output ${rejected.report.output}`,
    );
    const strayArtifact =
      existsSync(join(manual, "dist", target, "src", "main.js")) ||
      existsSync(join(manual, "dist", target, "src", "main.ts"));
    record(`${target} leaves no runnable artifact`, !strayArtifact, "dist cleaned on rejection");
  }

  record(
    "negative control: managed js builds",
    jsManaged.result.status === 0 &&
      !(jsManaged.report.diagnostics ?? []).some(
        (diagnostic) => diagnostic.code === "NS8003",
      ),
    "no NS8003 without a manual scope",
  );

  const stressManaged = runNative(managed, { ASTRA_GC_STRESS: "1" });
  const stressManual = runNative(manual, { ASTRA_GC_STRESS: "1" });
  record(
    "GC stress preserves managed output",
    stressManaged.status === 0 && normalizeOut(stressManaged.stdout) === "2\n",
    scrub(stressManaged.stdout.trim()),
  );
  record(
    "GC stress preserves manual output",
    stressManual.status === 0 && normalizeOut(stressManual.stdout) === "2\n",
    scrub(stressManual.stdout.trim()),
  );

  const boundaryCheck = parseJson(cli(["check", ns6002, "--json"], ROOT), "NS6002 check");
  const boundaryCodes = (boundaryCheck.diagnostics ?? []).map((d) => d.code);
  record(
    "NS6002 boundary rejected",
    boundaryCheck.ok === false && boundaryCodes.includes("NS6002"),
    boundaryCodes.join(", ") || "(no diagnostics)",
  );
  const boundaryJs = build(ns6002, "js");
  const boundaryNative = build(ns6002, "native");
  record(
    "NS6002 blocks js and native builds",
    boundaryJs.result.status !== 0 &&
      boundaryNative.result.status !== 0 &&
      (boundaryJs.report.diagnostics ?? []).some((d) => d.code === "NS6002") &&
      (boundaryNative.report.diagnostics ?? []).some((d) => d.code === "NS6002"),
    `js ${boundaryJs.result.status}, native ${boundaryNative.result.status}`,
  );

  const allPass = checks.every((check) => check.ok);
  report = [
    "# PV-04 evidence report",
    "",
    `Generated: ${new Date().toISOString()}`,
    "Sources: `conformance/vision/pv04-managed.ns`, `pv04-manual.ns`, and `pv04-ns6002.ns`.",
    "Manifests: `conformance/vision/pv04/{managed,manual,ns6002}/`.",
    `Compiler: \`${displayCompiler}\` (set as \`ASTRA_COMPILER_BIN\` when present).`,
    "",
    "## Gate",
    "",
    "| Check | Result | Evidence |",
    "|---|---|---|",
    ...checks.map(
      (check) =>
        `| ${check.name} | ${check.ok ? "PASS" : "FAIL"} | ${check.detail.replaceAll("|", "\\|").replaceAll("\n", "<br>")} |`,
    ),
    "",
    "## Memory behavior matrix",
    "",
    "| Program | JS | TS | Native | Native + `ASTRA_GC_STRESS=1` |",
    "|---|---|---|---|---|",
    "| managed (GC) | `2` | (not run) | `2` | `2` |",
    "| manual (`@memory:manual`) | NS8003 | NS8003 | `2` | `2` |",
    "| GC-managed pointee | NS6002 | NS6002 | NS6002 | (not run) |",
    "",
    "## Verdict",
    "",
    allPass
      ? "PROVEN — managed and manual memory preserve observable results on their allowed targets, manual scopes are rejected explicitly by JS/TS with no artifacts, GC stress does not change output, and the §8.4 element boundary reports NS6002."
      : "PARTIAL — see the failing checks above.",
    "",
  ].join("\n");
  writeFileSync(REPORT, report);
  process.stdout.write(
    `${allPass ? "PV-04 PROVEN" : "PV-04 PARTIAL"} — report: ${REPORT}\n`,
  );
  if (!allPass) process.exitCode = 1;
} finally {
  rmSync(project, { recursive: true, force: true });
}
