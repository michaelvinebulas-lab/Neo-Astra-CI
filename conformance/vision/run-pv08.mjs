// PV-08 proof driver: Nova runs the frozen PV-01 contract with identical stdout,
// emits the same diagnostics as `astra check` for parse/type/mode failures, and
// agrees with `astra explain` on inferred mode. Nova is built from the same
// shared frontend; this driver diffs its observable output, not its internals.
//
// Run from anywhere: node conformance/vision/run-pv08.mjs
// Overrides: ASTRA_CLI, NOVA_BIN
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const HERE = dirname(fileURLToPath(import.meta.url));
const ROOT = resolve(HERE, "..", "..");
const CLI = process.env.ASTRA_CLI ?? join(ROOT, "orchestrator/packages/cli/dist/index.js");
const NOVA = process.env.NOVA_BIN ?? join(ROOT, "target/debug", process.platform === "win32" ? "nova.exe" : "nova");
const REPORT = join(HERE, "pv08-report.md");

const checks = [];
const record = (name, ok, detail) => checks.push({ name, ok, detail });
const normalize = (text) => text.replace(/\r\n/g, "\n").replaceAll(ROOT, "<repo>");

function run(command, args, cwd) {
  const result = spawnSync(command, args, {
    cwd,
    encoding: "utf8",
    maxBuffer: 16 * 1024 * 1024,
    windowsHide: true,
  });
  if (result.error) throw result.error;
  return { status: result.status ?? 1, stdout: result.stdout ?? "", stderr: result.stderr ?? "" };
}

function cli(args, cwd) {
  return run(process.execPath, [CLI, ...args], cwd);
}

function parseJson(result, label) {
  try {
    return JSON.parse(result.stdout);
  } catch {
    throw new Error(`${label} did not print JSON (status ${result.status}):\n${result.stdout}\n${result.stderr}`);
  }
}

function project(dir, sourcePath) {
  mkdirSync(dir, { recursive: true });
  writeFileSync(join(dir, "main.ns"), readFileSync(sourcePath));
  writeFileSync(join(dir, "core.json"), '{ "package": { "name": "pv08_probe" } }\n');
  writeFileSync(
    join(dir, "build.json"),
    '{ "targets": { "js": { "backend": "js" } }, "nova": { "entry": "main.ns" } }\n',
  );
  return dir;
}

function diagnosticKey(diagnostic) {
  return JSON.stringify({
    code: diagnostic.code,
    severity: diagnostic.severity,
    message: diagnostic.message,
    hint: diagnostic.hint ?? null,
    line: diagnostic.line ?? null,
    column: diagnostic.column ?? null,
  });
}

function diagnosticSet(diagnostics) {
  return new Set(diagnostics.map(diagnosticKey));
}

const projectRoot = mkdtempSync(join(tmpdir(), "pv08-"));
let report;
try {
  const contract = project(join(projectRoot, "contract"), join(HERE, "pv01-contract.ns"));
  const expected = normalize(readFileSync(join(HERE, "pv01-contract.expected"), "utf8")).replace("RETURN=0\n", "");
  const novaContract = run(NOVA, ["run", join(contract, "main.ns")], contract);
  record(
    "nova stdout matches frozen PV-01 contract",
    novaContract.status === 0 && normalize(novaContract.stdout) === normalize(expected),
    normalize(novaContract.stdout).trim(),
  );

  const cases = [
    ["parse", "pv08-parse.ns"],
    ["type", "pv08-type.ns"],
    ["mode", "pv08-mode.ns"],
  ];
  const comparisons = [];
  for (const [name, source] of cases) {
    const dir = project(join(projectRoot, name), join(HERE, source));
    const nova = parseJson(run(NOVA, ["run", join(dir, "main.ns"), "--json"], dir), `nova ${name}`);
    const compiler = parseJson(cli(["check", dir, "--json"], ROOT), `astra ${name}`);
    const novaSet = diagnosticSet(nova.diagnostics ?? []);
    const compilerSet = diagnosticSet(compiler.diagnostics ?? []);
    const same = novaSet.size === compilerSet.size && [...novaSet].every((key) => compilerSet.has(key));
    record(`diagnostic parity: ${name}`, same && nova.ok === false && compiler.ok === false, `${novaSet.size} diagnostics`);
    comparisons.push({ name, nova: [...novaSet], compiler: [...compilerSet], same });
  }

  const web = project(join(projectRoot, "web"), join(HERE, "pv08-web.ns"));
  const novaWeb = parseJson(run(NOVA, ["run", join(web, "main.ns"), "--json"], web), "nova web");
  const explained = parseJson(cli(["explain", web, "--json"], ROOT), "astra explain");
  record(
    "mode parity on inferred web capability",
    novaWeb.mode === "web" && explained.inference?.requiredMode === "web",
    `nova=${novaWeb.mode}, explain=${explained.inference?.requiredMode}`,
  );
  record(
    "explain names the forcing tag",
    (explained.explanation ?? "").includes("capability tag 'fetch'"),
    normalize(explained.explanation ?? "").trim(),
  );

  const allPass = checks.every((check) => check.ok);
  report = [
    "# PV-08 evidence report",
    "",
    `Generated: ${new Date().toISOString()}`,
    "Sources: `conformance/vision/pv01-contract.ns`, `pv08-{parse,type,mode,web}.ns`.",
    "",
    "## Gate",
    "",
    "| Check | Result | Evidence |",
    "|---|---|---|",
    ...checks.map(
      (check) => `| ${check.name} | ${check.ok ? "PASS" : "FAIL"} | ${check.detail.replaceAll("|", "\\|").replaceAll("\n", "<br>")} |`,
    ),
    "",
    "## Diagnostic comparison",
    "",
    ...comparisons.flatMap((entry) => [
      `### ${entry.name} (${entry.same ? "match" : "DIVERGENCE"})`,
      "",
      "- Nova:",
      ...entry.nova.map((line) => `  - ${line}`),
      "- Compiler:",
      ...entry.compiler.map((line) => `  - ${line}`),
      "",
    ]),
    "## Notes",
    "",
    "- Nova's CLI exposes the inferred mode but not a reason tree; both consumers share the same capability inference library, and `astra explain` names the exact tag.",
    "- Diagnostics are compared as sets of code/severity/message/hint/line/column; order and OS path formatting are not part of the parity contract.",
    "",
    "## Verdict",
    "",
    allPass
      ? "PROVEN — Nova reproduces the frozen contract stdout, matches compiler diagnostics for parse/type/mode failures, and agrees on inferred mode."
      : "PARTIAL — see the failing checks and divergences above.",
    "",
  ].join("\n");
  writeFileSync(REPORT, report);
  process.stdout.write(`${allPass ? "PV-08 PROVEN" : "PV-08 PARTIAL"} — report: ${REPORT}\n`);
  if (!allPass) process.exitCode = 1;
} finally {
  rmSync(projectRoot, { recursive: true, force: true });
}
