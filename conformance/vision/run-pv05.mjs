// PV-05 proof driver for the implemented concurrency subset. The full pillar
// gate is NOT met: Web Workers are explicitly deferred in spec-v0.1 §9.4, and
// the C backend miscompiles postfix `!` propagation inside a spawn body. The
// driver therefore reports PARTIAL and lists the open gaps; it is intentionally
// not part of `npm run verify`.
//
// Run from anywhere: node conformance/vision/run-pv05.mjs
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
const REPORT = join(HERE, "pv05-report.md");

const checks = [];
const gaps = [];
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

function cli(args, cwd) {
  return run(process.execPath, [CLI, ...args], cwd, compilerEnv());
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
  cpSync(join(HERE, "pv05", name), destination, { recursive: true });
  mkdirSync(join(destination, "src"), { recursive: true });
  copyFileSync(join(HERE, sourceName), join(destination, "src", "main.ns"));
  return destination;
}

function build(dir, target) {
  const result = cli(["build", dir, "--target", target, "--json"], ROOT);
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

function runNative(dir) {
  const exe = join(
    dir,
    "dist",
    "native",
    process.platform === "win32" ? "main.exe" : "main",
  );
  return run(exe, [], dir);
}

const project = mkdtempSync(join(tmpdir(), "pv05-"));
const scrub = (text) =>
  text.replaceAll(project.replaceAll("\\", "/"), "<project>").replaceAll(project, "<project>");
const displayCompiler = COMPILER_BIN.replaceAll(ROOT, "<repo>")
  .replaceAll(ROOT.replaceAll("\\", "/"), "<repo>")
  .replaceAll("\\", "/");
let report;
try {
  const tasks = copyProject(project, "tasks", "pv05-tasks.ns");
  const joined = copyProject(project, "join", "pv05-join.ns");
  const detached = copyProject(project, "detached", "pv05-detached.ns");

  for (const [name, dir] of [
    ["tasks", tasks],
    ["join", joined],
  ]) {
    const checked = parseJson(cli(["check", dir, "--json"], ROOT), `${name} check`);
    record(`${name} check`, checked.ok === true, JSON.stringify(checked.diagnostics ?? []));
    for (const target of ["js", "native"]) {
      const built = build(dir, target);
      const output = target === "js" ? runJs(dir, "js") : runNative(dir);
      record(
        `${name} ${target} prints hello`,
        built.result.status === 0 &&
          output.status === 0 &&
          normalizeOut(output.stdout) === "hello\n",
        scrub(output.stdout.trim()),
      );
    }
  }

  const detachedCheck = parseJson(cli(["check", detached, "--json"], ROOT), "detached check");
  const detachedCodes = (detachedCheck.diagnostics ?? []).map((d) => d.code);
  record(
    "detached task handle rejected",
    detachedCheck.ok === false && detachedCodes.includes("NS4019"),
    detachedCodes.join(", ") || "(no diagnostics)",
  );
  for (const target of ["js", "native"]) {
    const rejected = build(detached, target);
    const codes = (rejected.report.diagnostics ?? []).map((d) => d.code);
    record(
      `${target} rejects detached task handle`,
      rejected.result.status !== 0 && codes.includes("NS4019"),
      codes.join(", ") || "(no diagnostics)",
    );
  }

  build(tasks, "js");
  const generated = readFileSync(join(tasks, "dist/js/src/main.js"), "utf8");
  const helpers = ["$enterTaskScope", "$exitTaskScope", "$spawn", "$channel"];
  record(
    "js emits scoped task helpers",
    helpers.every((helper) => generated.includes(helper)),
    helpers.join(", "),
  );
  const hasWorker = /new\s+Worker|worker_threads/.test(generated);
  gaps.push(
    hasWorker
      ? "Web Worker construction was observed in generated JS; browser execution still unverified."
      : "Web Workers are not generated: spec-v0.1 §9.4 defers them; JS spawn is eager inline. Gate 2 cannot pass.",
  );
  gaps.push(
    "C backend miscompiles postfix `!` error propagation inside a spawn body (NS_Result_Unit_* vs NS_Unit); fixtures handle channel results with explicit `match` instead.",
  );
  gaps.push(
    "Scope-exit cancellation has no observable end-to-end diff: all proof tasks are joined, and JS spawn has already run eagerly. Only the runtime/codegen machinery is exercised.",
  );

  const allImplementedPass = checks.every((check) => check.ok);
  report = [
    "# PV-05 evidence report (partial)",
    "",
    `Generated: ${new Date().toISOString()}`,
    "Sources: `conformance/vision/pv05-tasks.ns`, `pv05-join.ns`, and `pv05-detached.ns`.",
    "Manifests: `conformance/vision/pv05/{tasks,join,detached}/`.",
    `Compiler: \`${displayCompiler}\` (set as \`ASTRA_COMPILER_BIN\` when present).`,
    "",
    "## Implemented-subset checks",
    "",
    "| Check | Result | Evidence |",
    "|---|---|---|",
    ...checks.map(
      (check) =>
        `| ${check.name} | ${check.ok ? "PASS" : "FAIL"} | ${check.detail.replaceAll("|", "\\|").replaceAll("\n", "<br>")} |`,
    ),
    "",
    "## Open gaps (pillar not proven)",
    "",
    ...gaps.map((gap) => `- ${gap}`),
    "",
    "## Verdict",
    "",
    allImplementedPass
      ? "PARTIAL — the implemented scoped-task/channel subset is consistent across native and JS, and detached task handles are rejected with NS4019. Web Worker execution, cross-target cancellation of unjoined tasks, and C-backend `!` propagation in spawn bodies remain open, so PV-05 is not Proven."
      : "PARTIAL — some implemented checks failed; see the table above. The pillar remains not Proven.",
    "",
  ].join("\n");
  writeFileSync(REPORT, report);
  process.stdout.write(
    `PV-05 PARTIAL — report: ${REPORT}\n`,
  );
  // The full pillar gate is not met; a failing exit code keeps this out of CI.
  process.exitCode = 1;
} finally {
  rmSync(project, { recursive: true, force: true });
}
