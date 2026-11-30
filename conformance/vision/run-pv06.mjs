// PV-06 proof driver: one foreign-module source builds to native C ABI and
// JS/TS ESM bindings with identical observable output, fallible calls map
// errors explicitly on JS, and missing mappings reject with NS7007.
//
// Run from anywhere: node conformance/vision/run-pv06.mjs
// Overrides: ASTRA_CLI, ASTRA_COMPILER_BIN
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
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
const CLI = process.env.ASTRA_CLI ?? join(ROOT, "orchestrator/packages/cli/dist/index.js");
const COMPILER_BIN =
  process.env.ASTRA_COMPILER_BIN ??
  join(ROOT, "target/debug", `astra-compiler${process.platform === "win32" ? ".exe" : ""}`);
const TSC = join(ROOT, "node_modules/typescript/bin/tsc");
const REPORT = join(HERE, "pv06-report.md");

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
  return { status: result.status ?? 1, stdout: result.stdout ?? "", stderr: result.stderr ?? "" };
}

function cli(args, cwd) {
  const env = existsSync(COMPILER_BIN) ? { ASTRA_COMPILER_BIN: COMPILER_BIN } : {};
  return run(process.execPath, [CLI, ...args], cwd, env);
}

function parseJson(result, label) {
  try {
    return JSON.parse(result.stdout);
  } catch {
    throw new Error(`${label} did not print JSON (status ${result.status}):\n${result.stdout}\n${result.stderr}`);
  }
}

function copyProject(project, name, sourceName) {
  const dir = join(project, name);
  cpSync(join(HERE, "pv06", name), dir, { recursive: true });
  mkdirSync(join(dir, "src"), { recursive: true });
  copyFileSync(join(HERE, sourceName), join(dir, "src", "main.ns"));
  copyFileSync(join(HERE, "pv06", "math-bridge.js"), join(dir, "math-bridge.js"));
  copyFileSync(join(HERE, "pv06", "math_lib.c"), join(dir, "math_lib.c"));
  return dir;
}

function build(dir, target) {
  const result = cli(["build", dir, "--target", target, "--json"], ROOT);
  return { result, report: parseJson(result, `build ${target}`) };
}

function runJs(dir, target) {
  const outDir = join(dir, "dist", target);
  writeFileSync(join(outDir, "runner.mjs"), 'import { main } from "./src/main.js";\nmain();\n');
  return run(process.execPath, [join(outDir, "runner.mjs")], outDir);
}

function runTs(dir) {
  const outDir = join(dir, "dist/ts");
  const transpile = run(
    process.execPath,
    [TSC, "--ignoreConfig", "--target", "es2022", "--module", "esnext", "--moduleResolution", "bundler", join(outDir, "src/main.ts")],
    ROOT,
  );
  if (transpile.status !== 0) return transpile;
  writeFileSync(join(outDir, "runner.mjs"), 'import { main } from "./src/main.js";\nmain();\n');
  return run(process.execPath, [join(outDir, "runner.mjs")], outDir);
}

function runNative(dir) {
  const exe = join(dir, "dist/native", process.platform === "win32" ? "main.exe" : "main");
  return run(exe, [], dir);
}

const project = mkdtempSync(join(tmpdir(), "pv06-"));
const scrub = (text) => text.replaceAll(project, "<project>").replaceAll(project.replaceAll("\\", "/"), "<project>");
let report;
try {
  const ffi = copyProject(project, "ffi", "pv06-ffi.ns");
  const fallible = copyProject(project, "fallible", "pv06-fallible.ns");
  const nomapping = copyProject(project, "nomapping", "pv06-ffi.ns");

  for (const target of ["js", "ts", "native"]) {
    const built = build(ffi, target);
    const output = target === "js" ? runJs(ffi, "js") : target === "ts" ? runTs(ffi) : runNative(ffi);
    record(
      `${target} foreign add prints 5`,
      built.result.status === 0 && output.status === 0 && normalizeOut(output.stdout) === "5\n",
      scrub(output.stdout.trim()),
    );
  }

  const jsSource = readFileSync(join(ffi, "dist/js/src/main.js"), "utf8");
  record(
    "js uses manifest ESM binding",
    jsSource.includes('from "../ffi/math_lib/math-bridge.js"') &&
      jsSource.includes("__astra_ffi_math_lib_add(2, 3)") &&
      !jsSource.includes("math_lib.add("),
    "import + rewritten call",
  );
  const jsBridge = readFileSync(join(ffi, "dist/js/ffi/math_lib/math-bridge.js"), "utf8");
  const tsBridge = readFileSync(join(ffi, "dist/ts/ffi/math_lib/math-bridge.js"), "utf8");
  record(
    "js and ts bindings are byte-identical",
    jsBridge === tsBridge,
    `sha256 ${createHash("sha256").update(jsBridge).digest("hex")}`,
  );

  const fallibleJs = build(fallible, "js");
  const fallibleRun = runJs(fallible, "js");
  record(
    "js fallible boundary maps the error",
    fallibleJs.result.status === 0 &&
      fallibleRun.status === 0 &&
      normalizeOut(fallibleRun.stdout) === "ffi error\n",
    scrub(fallibleRun.stdout.trim()),
  );

  const fallibleNative = build(fallible, "native");
  const fallibleCodes = (fallibleNative.report.diagnostics ?? []).map((d) => d.code);
  record(
    "native rejects fallible foreign function",
    fallibleNative.result.status !== 0 && fallibleCodes.includes("NS8001"),
    fallibleCodes.join(", ") || "(no diagnostics)",
  );

  const missing = cli(["check", nomapping, "--json"], ROOT);
  const missingCodes = (parseJson(missing, "missing check").diagnostics ?? []).map((d) => d.code);
  record(
    "missing mapping rejected with NS7007",
    missing.status !== 0 && missingCodes.includes("NS7007"),
    missingCodes.join(", ") || "(no diagnostics)",
  );

  const allPass = checks.every((check) => check.ok);
  report = [
    "# PV-06 evidence report",
    "",
    `Generated: ${new Date().toISOString()}`,
    "Sources: `conformance/vision/pv06-ffi.ns`, `pv06-fallible.ns`.",
    "Bindings: `conformance/vision/pv06/{math-bridge.js,math_lib.c}`.",
    "",
    "## Gate",
    "",
    "| Check | Result | Evidence |",
    "|---|---|---|",
    ...checks.map(
      (check) => `| ${check.name} | ${check.ok ? "PASS" : "FAIL"} | ${check.detail.replaceAll("|", "\\|").replaceAll("\n", "<br>")} |`,
    ),
    "",
    "## Verdict",
    "",
    allPass
      ? "PROVEN — one foreign declaration resolves to native C ABI and JS/TS ESM bindings with identical output; explicit error mapping works on JS, fallible native functions are rejected, and missing mappings fail with NS7007."
      : "PARTIAL — see the failing checks above.",
    "",
  ].join("\n");
  writeFileSync(REPORT, report);
  process.stdout.write(`${allPass ? "PV-06 PROVEN" : "PV-06 PARTIAL"} — report: ${REPORT}\n`);
  if (!allPass) process.exitCode = 1;
} finally {
  rmSync(project, { recursive: true, force: true });
}
