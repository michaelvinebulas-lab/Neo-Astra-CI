// PV-05 proof driver: scoped tasks/channels across native and JS, a browser-like
// run that observes a real Web Worker, NS4019 rejection of detached task handles,
// and explicit NS8001 rejection of native postfix propagation in spawn bodies.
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
  const worker = copyProject(project, "worker", "pv05-worker.ns");
  const propagate = copyProject(project, "propagate", "pv05-propagate.ns");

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
  record(
    "scope exit keeps children joined on js",
    generated.includes("$exitTaskScope") &&
      generated.includes("if (task.joined) continue;") &&
      generated.includes("task failed without a value"),
    "$exitTaskScope checks unjoined children",
  );

  // Browser-like run: generated JS sees browser globals backed by real workers.
  const workerBuild = build(worker, "js");
  const workerSource = readFileSync(join(worker, "dist/js/src/main.js"), "utf8");
  record(
    "browser js emits a real Worker",
    workerBuild.result.status === 0 &&
      workerSource.includes("new Worker") &&
      !/worker_threads/.test(workerSource),
    "new Worker with no Node-only imports",
  );
  copyFileSync(
    join(HERE, "pv05", "browser-runner.mjs"),
    join(worker, "dist/js/browser-runner.mjs"),
  );
  const browserRun = run(
    process.execPath,
    [join(worker, "dist/js/browser-runner.mjs")],
    join(worker, "dist/js"),
  );
  record(
    "browser run executes the task on a Worker",
    browserRun.status === 0 &&
      normalizeOut(browserRun.stdout).includes("hello\n") &&
      /WORKERS=[1-9]\d*/.test(browserRun.stdout) &&
        /WORKER_OUTPUT=[1-9]\d*/.test(browserRun.stdout),
    scrub(browserRun.stdout.trim()),
  );

  // Unsupported native form must reject explicitly, never emit broken C.
  const propagated = build(propagate, "native");
  const propagateCodes = (propagated.report.diagnostics ?? []).map((d) => d.code);
  record(
    "native rejects postfix propagation in spawn",
    propagated.result.status !== 0 && propagateCodes.includes("NS8001"),
    propagateCodes.join(", ") || "(no diagnostics)",
  );

  const allPass = checks.every((check) => check.ok);
  report = [
    "# PV-05 evidence report",
    "",
    `Generated: ${new Date().toISOString()}`,
    "Sources: `conformance/vision/pv05-tasks.ns`, `pv05-join.ns`, `pv05-detached.ns`, `pv05-worker.ns`, and `pv05-propagate.ns`.",
    "Manifests: `conformance/vision/pv05/{tasks,join,detached,worker,propagate}/`.",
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
    "## Notes",
    "",
    "- Scope exit joins children on both targets; cooperative cancellation is optional (spec §9.1 uses `MAY`) and is therefore not an observable portable requirement.",
    "- Postfix `!` inside a spawn body is explicitly rejected by the C backend with `NS8001`; portable fixtures handle channel results with `match`.",
    "- The browser harness supplies browser globals backed by `node:worker_threads` and observes a real Worker executing the serialized spawn body.",
    "",
    "## Verdict",
    "",
    allPass
      ? "PROVEN — scoped tasks and channels produce identical observable results on native and JS, browser JS executes capture-free spawn bodies on a Web Worker, detached task handles are rejected with NS4019, and unsupported native propagation is rejected explicitly."
      : "PARTIAL — see the failing checks above.",
    "",
  ].join("\n");
  writeFileSync(REPORT, report);
  process.stdout.write(
    `${allPass ? "PV-05 PROVEN" : "PV-05 PARTIAL"} — report: ${REPORT}\n`,
  );
  if (!allPass) process.exitCode = 1;
} finally {
  rmSync(project, { recursive: true, force: true });
}
