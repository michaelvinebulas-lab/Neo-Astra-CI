// PV-09 proof driver: JSON snapshots for check/ast/explain, AST determinism
// across native and Wasm cores, formatter idempotence, canonical/migrate
// agreement, and LSP/CLI diagnostic parity.
//
// Run from anywhere: node conformance/vision/run-pv09.mjs
// Overrides: ASTRA_CLI, ASTRA_COMPILER_BIN, ASTRA_WASM, ASTRA_LSP
import { spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { CompilerBridge } from "../../orchestrator/packages/playground/src/bridge.ts";

const HERE = dirname(fileURLToPath(import.meta.url));
const ROOT = resolve(HERE, "..", "..");
const CLI = process.env.ASTRA_CLI ?? join(ROOT, "orchestrator/packages/cli/dist/index.js");
const COMPILER = process.env.ASTRA_COMPILER_BIN ?? join(ROOT, "target/debug", process.platform === "win32" ? "astra-compiler.exe" : "astra-compiler");
const DEBUG_WASM = join(ROOT, "target/wasm32-unknown-unknown/debug/astra_wasm.wasm");
const RELEASE_WASM = join(ROOT, "target/wasm32-unknown-unknown/release/astra_wasm.wasm");
const WASM = process.env.ASTRA_WASM ?? (existsSync(DEBUG_WASM) ? DEBUG_WASM : RELEASE_WASM);
const LSP = process.env.ASTRA_LSP ?? join(ROOT, "target/debug", process.platform === "win32" ? "astra-lsp.exe" : "astra-lsp");
const SNAPSHOTS = join(HERE, "pv09");
const REPORT = join(HERE, "pv09-report.md");

const checks = [];
const record = (name, ok, detail) => checks.push({ name, ok, detail });
const normalize = (text) => text.replace(/\r\n/g, "\n").trim();

function run(command, args, cwd, input) {
  const result = spawnSync(command, args, {
    cwd,
    input,
    encoding: "utf8",
    maxBuffer: 32 * 1024 * 1024,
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

function scrub(text, project) {
  return text
    .replaceAll(project.replaceAll("\\", "/"), "<project>")
    .replaceAll(project, "<project>")
    .replaceAll(ROOT, "<repo>")
    .replaceAll(ROOT.replaceAll("\\", "/"), "<repo>");
}

function project(dir, sourcePath) {
  mkdirSync(dir, { recursive: true });
  mkdirSync(join(dir, "src"), { recursive: true });
  copyFileSync(sourcePath, join(dir, "src/main.ns"));
  writeFileSync(join(dir, "core.json"), '{ "package": { "name": "pv09_probe" } }\n');
  writeFileSync(join(dir, "build.json"), '{ "targets": { "js": { "backend": "js" } }, "nova": { "entry": "src/main.ns" } }\n');
  return dir;
}

function scrubValue(value, project) {
  if (typeof value === "string") {
    return value
      .replaceAll(project, "<project>")
      .replaceAll(project.replaceAll("\\", "/"), "<project>")
      .replaceAll(project.replaceAll("\\", "\\\\"), "<project>")
      .replaceAll(ROOT, "<repo>")
      .replaceAll(ROOT.replaceAll("\\", "/"), "<repo>");
  }
  if (Array.isArray(value)) return value.map((item) => scrubValue(item, project));
  if (value !== null && typeof value === "object") {
    return Object.fromEntries(
      Object.entries(value).map(([key, item]) => [key, scrubValue(item, project)]),
    );
  }
  return value;
}

function snapshot(name, value, project) {
  const path = join(SNAPSHOTS, name);
  const text = typeof value === "string"
    ? scrub(value, project)
    : JSON.stringify(scrubValue(value, project), null, 2);
  if (process.env.UPDATE_SNAPSHOTS === "1") {
    writeFileSync(path, `${text.replace(/\s+$/, "")}\n`);
    return true;
  }
  if (!existsSync(path)) {
    return false;
  }
  return readFileSync(path, "utf8").replace(/\s+$/, "") === text.replace(/\s+$/, "");
}

function rpcPayload(method, params) {
  return `${JSON.stringify({ jsonrpc: "2.0", id: "pv09", method, params })}\n`;
}

function lspMessages(output) {
  const messages = [];
  let buffer = Buffer.isBuffer(output) ? output : Buffer.from(output, "utf8");
  while (true) {
    const headerEnd = buffer.indexOf("\r\n\r\n");
    if (headerEnd < 0) break;
    const header = buffer.subarray(0, headerEnd).toString("utf8");
    const match = /Content-Length:\s*(\d+)/i.exec(header);
    if (!match) break;
    const length = Number(match[1]);
    const start = headerEnd + 4;
    if (buffer.length < start + length) break;
    messages.push(JSON.parse(buffer.subarray(start, start + length).toString("utf8")));
    buffer = buffer.subarray(start + length);
  }
  return messages;
}

function lspFrame(message) {
  const body = JSON.stringify(message);
  return `Content-Length: ${Buffer.byteLength(body)}\r\n\r\n${body}`;
}

if (!existsSync(CLI)) {
  writeFileSync(
    REPORT,
    `# PV-09 evidence report\n\nGenerated: ${new Date().toISOString()}\n\n## Verdict\n\nPARTIAL — CLI not found at ${CLI}.\n`,
  );
  process.stdout.write(`PV-09 PARTIAL — CLI missing: ${CLI}\n`);
  process.exit(1);
}

const root = mkdtempSync(join(tmpdir(), "pv09-"));
let report;
try {
  const valid = project(join(root, "valid"), join(HERE, "pv09-tooling.ns"));
  const broken = project(join(root, "broken"), join(HERE, "pv09-broken.ns"));

  const check = parseJson(cli(["check", valid, "--json"], ROOT), "check");
  const ast1 = parseJson(cli(["ast", valid, "--json"], ROOT), "ast1");
  const ast2 = parseJson(cli(["ast", valid, "--json"], ROOT), "ast2");
  const explained = parseJson(cli(["explain", valid, "--json"], ROOT), "explain");
  record("check snapshot", snapshot("check.json", check, root), "conformance/vision/pv09/check.json");
  record("ast snapshot", snapshot("ast.json", ast1, root), "conformance/vision/pv09/ast.json");
  record("explain snapshot", snapshot("explain.json", explained, root), "conformance/vision/pv09/explain.json");
  record("ast deterministic across runs", JSON.stringify(ast1) === JSON.stringify(ast2), `${JSON.stringify(ast1.ast).length} bytes`);
  record("explain names the forcing tag", (explained.explanation ?? "").includes("capability tag 'fetch'"), normalize(explained.explanation ?? "").trim());

  // Wasm core parity through the shared JSON-RPC bridge.
  let wasmAst = null;
  if (existsSync(WASM)) {
    try {
      const bridge = await CompilerBridge.instantiate(readFileSync(WASM));
      const response = await bridge.request({
        jsonrpc: "2.0", id: "pv09-ast", method: "ast",
        params: { apiVersion: "1.0", source: { path: "src/main.ns", text: readFileSync(join(valid, "src/main.ns"), "utf8") }, target: "js" },
      });
      wasmAst = response.ast ?? response.result?.ast ?? null;
    } catch {
      wasmAst = null;
    }
  }
  record(
    "ast deterministic across native and wasm cores",
    wasmAst !== null && JSON.stringify(wasmAst) === JSON.stringify(ast1.ast),
    wasmAst === null ? "wasm core unavailable" : `${JSON.stringify(wasmAst).length} bytes`,
  );

  // Formatter: --check is stable and running the formatter is idempotent.
  cli(["fmt", valid], ROOT);
  const afterFirst = readFileSync(join(valid, "src/main.ns"), "utf8");
  cli(["fmt", valid], ROOT);
  const afterSecond = readFileSync(join(valid, "src/main.ns"), "utf8");
  const fmtCheck1 = cli(["fmt", valid, "--check", "--json"], ROOT);
  record(
    "fmt --check stable and idempotent",
    afterFirst === afterSecond && fmtCheck1.status === 0,
    `${Buffer.byteLength(afterFirst)} bytes`,
  );

  // canonical and migrate agree on the deprecated `var` spelling.
  const deprecated = readFileSync(join(HERE, "pv09-deprecated.ns"), "utf8");
  const canonicalRequest = rpcPayload("canonical", { apiVersion: "1.0", source: { path: "src/main.ns", text: deprecated }, target: "js", edition: "0.2" });
  const migrateRequest = rpcPayload("migrate", { apiVersion: "1.0", source: { path: "src/main.ns", text: deprecated }, edition: "0.1", changeEdition: false });
  const canonicalResponse = parseJson(run(COMPILER, [], ROOT, canonicalRequest), "canonical");
  const migrateResponse = parseJson(run(COMPILER, [], ROOT, migrateRequest), "migrate");
  const canonicalCodes = (canonicalResponse.result?.diagnostics ?? []).map((d) => d.code);
  const migrateChanged = migrateResponse.result?.changed === true || (migrateResponse.result?.source ?? "").includes("let x");
  record(
    "canonical and migrate agree on deprecated spelling",
    canonicalCodes.length > 0 && migrateChanged,
    `canonical=${canonicalCodes.join(",")}, migrateChanged=${migrateChanged}`,
  );

  // LSP parity: publishDiagnostics codes match `astra check` for the broken file.
  let lspKeys = [];
  if (existsSync(LSP)) {
    const uri = `file:///${join(broken, "src/main.ns").replaceAll("\\", "/")}`;
    const messages = [
      lspFrame({ jsonrpc: "2.0", id: 1, method: "initialize", params: { processId: null, rootUri: `file:///${broken.replaceAll("\\", "/")}`, capabilities: {} } }),
      lspFrame({ jsonrpc: "2.0", method: "initialized", params: {} }),
      lspFrame({ jsonrpc: "2.0", method: "textDocument/didOpen", params: { textDocument: { uri, languageId: "neastra", version: 1, text: readFileSync(join(broken, "src/main.ns"), "utf8") } } }),
      lspFrame({ jsonrpc: "2.0", id: 2, method: "textDocument/formatting", params: { textDocument: { uri }, options: { tabSize: 4, insertSpaces: true } } }),
      lspFrame({ jsonrpc: "2.0", id: 3, method: "shutdown", params: null }),
      lspFrame({ jsonrpc: "2.0", method: "exit", params: null }),
    ].join("");
    const response = run(LSP, [], ROOT, messages);
    const decoded = lspMessages(response.stdout);
    lspKeys = [
      ...new Set(
        decoded
          .filter((message) => message.method === "textDocument/publishDiagnostics")
          .flatMap((message) => message.params?.diagnostics ?? [])
          .map(
            (diagnostic) =>
              `${diagnostic.code}|${String(diagnostic.message ?? "").trim()}`,
          ),
      ),
    ];
  }
  const compilerKeys = (
    parseJson(cli(["check", broken, "--json"], ROOT), "broken check").diagnostics ?? []
  ).map(
    (diagnostic) =>
      `${diagnostic.code}|${normalize(
        `${diagnostic.message ?? ""}${diagnostic.hint ? ` ${diagnostic.hint}` : ""}`,
      )}`,
  );
  record(
    "LSP and CLI diagnostics agree",
    lspKeys.length === compilerKeys.length && lspKeys.every((key) => compilerKeys.includes(key)),
    `lsp=[${lspKeys.join(" ; ")}], cli=[${compilerKeys.join(" ; ")}]`,
  );
  const packageSource = readFileSync(join(ROOT, "scripts/package.mjs"), "utf8");
  const packageNpmSource = readFileSync(join(ROOT, "scripts/package-npm.mjs"), "utf8");
  record(
    "LSP is packaged by release scripts",
    packageSource.includes("copyFileSync(") &&
      packageSource.includes("`astra-lsp${executable}`") &&
      packageNpmSource.includes('"astra-lsp": "./bin/astra-lsp.exe"'),
    "package.mjs copy + package-npm.mjs bin entry",
  );

  const allPass = checks.every((check) => check.ok);
  report = [
    "# PV-09 evidence report",
    "",
    `Generated: ${new Date().toISOString()}`,
    "Snapshots: `conformance/vision/pv09/{check,ast,explain}.json`.",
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
      ? "PROVEN — structured JSON snapshots are stable, the canonical AST matches across native and Wasm cores, explain names the exact tag, formatting is idempotent, canonical/migrate agree, and LSP diagnostics match the CLI."
      : "PARTIAL — see the failing checks above.",
    "",
  ].join("\n");
  writeFileSync(REPORT, report);
  process.stdout.write(`${allPass ? "PV-09 PROVEN" : "PV-09 PARTIAL"} — report: ${REPORT}\n`);
  if (!allPass) process.exitCode = 1;
} finally {
  rmSync(root, { recursive: true, force: true });
}
