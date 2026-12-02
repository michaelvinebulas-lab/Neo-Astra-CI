// PV-02 proof driver: run the same core library through a web consumer and a
// system consumer, snapshot both reason trees, reject a silent widening, and
// prove the web JavaScript output carries no system capability imports.
//
// Run from anywhere: node conformance/vision/run-pv02.mjs
// Overrides: ASTRA_CLI
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import {
  copyFileSync,
  cpSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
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
const REPORT = join(HERE, "pv02-report.md");
const SHARED_LIBRARY = join(HERE, "pv02", "lib", "util.ns");

const checks = [];

function record(name, ok, detail) {
  checks.push({ name, ok, detail });
}

function run(args, cwd) {
  const result = spawnSync(process.execPath, [CLI, ...args], {
    cwd,
    encoding: "utf8",
    maxBuffer: 16 * 1024 * 1024,
    windowsHide: true,
  });
  if (result.error) throw result.error;
  return {
    args,
    status: result.status ?? 1,
    stdout: result.stdout ?? "",
    stderr: result.stderr ?? "",
  };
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

function normalizeExplanation(text) {
  return text.replace(/\r\n/g, "\n").replace(/\(\d+\.\.\d+\)/g, "(span)").trimEnd();
}

function walkFiles(directory) {
  const files = [];
  for (const entry of readdirSync(directory, { withFileTypes: true })) {
    const full = join(directory, entry.name);
    if (entry.isDirectory()) files.push(...walkFiles(full));
    else files.push(full);
  }
  return files;
}

function importSpecifiers(text) {
  const specifiers = [];
  for (const match of text.matchAll(
    /^\s*(?:import|export)\s+[^;]*?\bfrom\s+["']([^"']+)["']/gm,
  )) {
    specifiers.push(match[1]);
  }
  for (const match of text.matchAll(/^\s*import\s+["']([^"']+)["']/gm)) {
    specifiers.push(match[1]);
  }
  for (const match of text.matchAll(/\brequire\(\s*["']([^"']+)["']\s*\)/g)) {
    specifiers.push(match[1]);
  }
  for (const match of text.matchAll(/\bimport\(\s*["'`]([^"'`]+)["'`]\s*\)/g)) {
    specifiers.push(match[1]);
  }
  return [...new Set(specifiers)];
}

const SYSTEM_MODULES = new Set([
  "child_process",
  "cluster",
  "crypto",
  "dgram",
  "dns",
  "fs",
  "http",
  "https",
  "net",
  "os",
  "path",
  "tls",
  "vm",
  "worker_threads",
  "zlib",
]);

function systemImports(specifiers) {
  return specifiers.filter((specifier) => {
    const bare = specifier.startsWith("node:") ? specifier.slice(5) : specifier;
    return SYSTEM_MODULES.has(bare);
  });
}

function sha256(value) {
  return createHash("sha256").update(value).digest("hex");
}

function copyProject(project, name) {
  const destination = join(project, name);
  cpSync(join(HERE, "pv02", name), destination, { recursive: true });
  return destination;
}

function addSharedLibrary(projectDir) {
  const libDir = join(projectDir, "lib");
  mkdirSync(libDir, { recursive: true });
  copyFileSync(SHARED_LIBRARY, join(libDir, "util.ns"));
}

const project = mkdtempSync(join(tmpdir(), "pv02-"));
const scrub = (text) =>
  text.replaceAll(project.replaceAll("\\", "/"), "<project>").replaceAll(project, "<project>");
let report;
try {
  const webDir = copyProject(project, "web");
  const systemDir = copyProject(project, "system");
  const widenDir = copyProject(project, "widen");
  addSharedLibrary(webDir);
  addSharedLibrary(systemDir);

  const sharedSourceHash = sha256(readFileSync(SHARED_LIBRARY));
  const webSourceHash = sha256(readFileSync(join(webDir, "lib", "util.ns")));
  const systemSourceHash = sha256(readFileSync(join(systemDir, "lib", "util.ns")));
  record(
    "same library source",
    sharedSourceHash === webSourceHash && sharedSourceHash === systemSourceHash,
    `sha256 ${sharedSourceHash}`,
  );

  const webCheck = run(["check", webDir, "--json"], ROOT);
  const webCheckJson = parseJson(webCheck, "web check");
  record(
    "web check",
    webCheck.status === 0 && webCheckJson.ok === true,
    JSON.stringify(webCheckJson.diagnostics),
  );

  const systemCheck = run(["check", systemDir, "--json"], ROOT);
  const systemCheckJson = parseJson(systemCheck, "system check");
  record(
    "system check",
    systemCheck.status === 0 && systemCheckJson.ok === true,
    JSON.stringify(systemCheckJson.diagnostics),
  );

  const webExplain = parseJson(
    run(["explain", webDir, "--json"], ROOT),
    "web explain",
  );
  const webTree = normalizeExplanation(webExplain.explanation ?? "");
  const webExpected = normalizeExplanation(
    readFileSync(join(HERE, "pv02-web.explain.txt"), "utf8"),
  );
  record(
    "web explain",
    webExplain.inference?.requiredMode === "web" && webTree === webExpected,
    webTree,
  );

  const systemExplain = parseJson(
    run(["explain", systemDir, "--json"], ROOT),
    "system explain",
  );
  const systemTree = normalizeExplanation(systemExplain.explanation ?? "");
  const systemExpected = normalizeExplanation(
    readFileSync(join(HERE, "pv02-system.explain.txt"), "utf8"),
  );
  record(
    "system explain",
    systemExplain.inference?.requiredMode === "system" &&
      systemTree === systemExpected,
    systemTree,
  );

  const webBuild = run(["build", webDir, "--target", "js"], ROOT);
  const systemBuild = run(["build", systemDir, "--target", "js"], ROOT);
  record(
    "web js build",
    webBuild.status === 0 && existsSync(join(webDir, "dist", "js", "src", "main.js")),
    scrub(webBuild.stdout.trim()),
  );
  record(
    "system js build",
    systemBuild.status === 0 &&
      existsSync(join(systemDir, "dist", "js", "src", "main.js")),
    scrub(systemBuild.stdout.trim()),
  );

  const webJsFiles = walkFiles(join(webDir, "dist", "js")).filter((file) =>
    file.endsWith(".js"),
  );
  const webImports = [
    ...new Set(
      webJsFiles.flatMap((file) =>
        importSpecifiers(readFileSync(file, "utf8")),
      ),
    ),
  ];
  const forbidden = systemImports(webImports);
  record(
    "web output has no system imports",
    forbidden.length === 0 && webImports.every((specifier) => specifier.endsWith(".js")),
    webImports.join(", ") || "(no imports)",
  );

  const webLibOutput = readFileSync(join(webDir, "dist", "js", "lib", "util.js"), "utf8");
  const systemLibOutput = readFileSync(
    join(systemDir, "dist", "js", "lib", "util.js"),
    "utf8",
  );
  record(
    "library output is mode-independent",
    webLibOutput === systemLibOutput,
    `sha256 ${sha256(webLibOutput)}`,
  );

  const widenCheck = run(["check", widenDir, "--json"], ROOT);
  const widenJson = parseJson(widenCheck, "widen check");
  const widenDiagnostics = (widenJson.diagnostics ?? []).map(
    ({ code, severity, message, hint, line, column }) => ({
      code,
      severity,
      message,
      hint,
      line,
      column,
    }),
  );
  const widenCodes = widenDiagnostics.map((diagnostic) => diagnostic.code);
  record(
    "silent widening rejected",
    widenCheck.status !== 0 &&
      widenJson.ok === false &&
      widenCodes.some((code) => code === "NS5001" || code === "NS5006"),
    widenCodes.join(", ") || "(no diagnostics)",
  );

  // Negative control: the web tag is what selects `web`. Removing it from a
  // copy of the consumer must drop the resolved mode below `web`.
  const negativeDir = join(project, "negative-web");
  cpSync(webDir, negativeDir, { recursive: true });
  const negativeEntry = join(negativeDir, "src", "main.ns");
  const negativeSource = readFileSync(negativeEntry, "utf8").replace(
    /@tags\(fetch\)\s*\n/,
    "",
  );
  writeFileSync(negativeEntry, negativeSource);
  const negativeExplain = parseJson(
    run(["explain", negativeDir, "--json"], ROOT),
    "negative explain",
  );
  record(
    "negative control: tag removal loses web",
    negativeExplain.inference?.requiredMode !== "web",
    `mode ${negativeExplain.inference?.requiredMode ?? "(none)"}`,
  );

  const allPass = checks.every((check) => check.ok);
  const lines = [
    "# PV-02 evidence report",
    "",
    `Generated: ${new Date().toISOString()}`,
    "Fixture: `conformance/vision/pv02/` (`lib/util.ns`, `web/`, `system/`, `widen/`).",
    "Command surface: `astra check <dir> --json` (which calls `check_project`), `astra explain <dir> --json`, and `astra build <dir> --target js`.",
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
    "## Captured reason trees",
    "",
    "### web",
    "",
    "```text",
    webTree,
    "```",
    "",
    "### system",
    "",
    "```text",
    systemTree,
    "```",
    "",
    "## Captured widening diagnostics",
    "",
    "```json",
    JSON.stringify(widenDiagnostics, null, 2),
    "```",
    "",
    "## Captured web imports",
    "",
    "```text",
    webImports.join("\n") || "(no imports)",
    "```",
    "",
    "## Verdict",
    "",
    allPass
      ? "PROVEN — one core library resolves under web and system, both reason trees name the forcing tags, the web output carries no system imports, and the silent widening fails with a mode diagnostic."
      : "PARTIAL — see the failing checks above.",
    "",
  ];
  report = lines.join("\n");
  writeFileSync(REPORT, report);
  process.stdout.write(
    `${allPass ? "PV-02 PROVEN" : "PV-02 PARTIAL"} — report: ${REPORT}\n`,
  );
  if (!allPass) process.exitCode = 1;
} finally {
  rmSync(project, { recursive: true, force: true });
}
