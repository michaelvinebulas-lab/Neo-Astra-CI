// SUITE-01 proof driver: the portable target/mode compatibility matrix.
//
// Every declared target/mode pair must be accepted or rejected with NS5008.
// The driver validates the canonical matrix against the source of truth, checks
// all compiler entry points, checks inferred modes, refuses malformed JSON-RPC
// responses, and emits a deterministic report with artifact identity.
//
// Run from anywhere: node conformance/suite/run-suite-01.mjs [--check]
// Overrides: ASTRA_COMPILER_BIN, ASTRA_CLI, ASTRA_LSP
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const HERE = dirname(fileURLToPath(import.meta.url));
const ROOT = resolve(HERE, "..", "..");
const SELF = fileURLToPath(import.meta.url);
const COMPILER =
  process.env.ASTRA_COMPILER_BIN ??
  join(
    ROOT,
    "target/debug",
    process.platform === "win32" ? "astra-compiler.exe" : "astra-compiler",
  );
const CLI =
  process.env.ASTRA_CLI ??
  join(
    ROOT,
    "target/debug",
    process.platform === "win32" ? "astra-native.exe" : "astra-native",
  );
const LSP =
  process.env.ASTRA_LSP ??
  join(
    ROOT,
    "target/debug",
    process.platform === "win32" ? "astra-lsp.exe" : "astra-lsp",
  );
const REPORT = join(HERE, "suite-01-report.md");
const MATRIX_SOURCE = join(ROOT, "crates/astra-core/src/target_capabilities.rs");

const TARGET_MODES = {
  native: ["core", "app", "web", "system"],
  c: ["core", "app", "web", "system"],
  js: ["core", "app", "web", "system"],
  ts: ["core", "app", "web", "system"],
  rust: ["core", "app", "system"],
  go: ["core", "app", "system"],
  lua: ["core", "app"],
  ruby: ["core", "app"],
  java: ["core", "app", "system"],
  wasm: ["core", "app"],
  "wasm-web": ["core", "app", "web"],
  "wasm-wasi": ["core", "app"],
  mc: ["core", "app"],
  "mc-x86_64": ["core", "app"],
  "mc-aarch64": ["core", "app"],
  nova: ["core", "app", "web", "system"],
};

const ALL_MODES = ["core", "app", "web", "system"];
const checks = [];
const record = (name, ok, detail) => checks.push({ name, ok, detail });
const sha256 = (file) =>
  createHash("sha256").update(readFileSync(file)).digest("hex");

function canonicalMatrix() {
  const source = readFileSync(MATRIX_SOURCE, "utf8");
  const constants = new Map();
  for (const match of source.matchAll(
    /const\s+(\w+):\s*&\[Mode\]\s*=\s*&\[([\s\S]*?)\];/g,
  )) {
    constants.set(
      match[1],
      [...match[2].matchAll(/Mode::(Core|App|Web|System)/g)].map((m) =>
        m[1].toLowerCase(),
      ),
    );
  }
  const matrix = {};
  for (const match of source.matchAll(
    /target:\s*"([^"]+)",\s*modes:\s*(\w+)/g,
  )) {
    matrix[match[1]] = constants.get(match[2]) ?? [];
  }
  return matrix;
}

function run(command, args, input) {
  const result = spawnSync(command, args, {
    cwd: ROOT,
    input,
    encoding: "utf8",
    maxBuffer: 32 * 1024 * 1024,
    windowsHide: true,
  });
  if (result.error) throw result.error;
  return { status: result.status ?? 1, stdout: result.stdout ?? "", stderr: result.stderr ?? "" };
}

function rpc(method, params, id = 1) {
  const result = run(COMPILER, [], `${JSON.stringify({ jsonrpc: "2.0", id, method, params })}\n`);
  if (result.status !== 0) {
    throw new Error(`${method} exited ${result.status}: ${result.stderr || result.stdout}`);
  }
  let response;
  try {
    response = JSON.parse(result.stdout);
  } catch {
    throw new Error(`${method} did not print JSON: ${result.stdout}`);
  }
  if (response?.error !== undefined || response?.jsonrpc !== "2.0" || response?.id !== id) {
    throw new Error(`${method} returned an invalid JSON-RPC envelope: ${result.stdout}`);
  }
  if (
    response.result === null ||
    typeof response.result !== "object" ||
    (!Array.isArray(response.result.diagnostics) && !Array.isArray(response.result.modules))
  ) {
    throw new Error(`${method} returned a result without diagnostics: ${result.stdout}`);
  }
  if (diagnosticsOf(response.result).some((d) => typeof d?.code !== "string" || d.code.length === 0)) {
    throw new Error(`${method} returned a diagnostic without a code: ${result.stdout}`);
  }
  return response.result;
}

function request(target, mode, text = "module app.main\npub fn main() {}\n") {
  return {
    apiVersion: "1.0",
    source: { path: "src/main.ns", text },
    target,
    ...(mode === null ? {} : { mode }),
  };
}

function diagnosticsOf(result) {
  if (Array.isArray(result.diagnostics)) return result.diagnostics;
  if (Array.isArray(result.modules)) {
    return result.modules.flatMap((module) => module.diagnostics ?? []);
  }
  return [];
}

function rejectResult(name, result, expectedMode, modeSource) {
  const codes = diagnosticsOf(result).map((d) => d.code);
  const diagnostics = diagnosticsOf(result);
  const ok =
    diagnostics.length === 1 &&
    diagnostics[0].code === "NS5008" &&
    diagnostics[0].severity === "error" &&
    result.metadata?.mode === expectedMode &&
    result.metadata?.modeSource === modeSource;
  record(name, ok, `codes=[${codes.join(",")}] mode=${result.metadata?.mode ?? "(none)"} source=${result.metadata?.modeSource ?? "(none)"}`);
}

function acceptResult(name, result, expectedMode, modeSource) {
  const codes = diagnosticsOf(result).map((d) => d.code);
  const ok =
    diagnosticsOf(result).length === 0 &&
    result.metadata?.mode === expectedMode &&
    result.metadata?.modeSource === modeSource;
  record(name, ok, `codes=[${codes.join(",")}] mode=${result.metadata?.mode ?? "(none)"} source=${result.metadata?.modeSource ?? "(none)"}`);
}

function lspFrame(value) {
  const body = JSON.stringify(value);
  return `Content-Length: ${Buffer.byteLength(body, "utf8")}\r\n\r\n${body}`;
}

function lspDiagnostics(rootPath, fileUri, text) {
  const messages = [
    {
      jsonrpc: "2.0",
      id: 1,
      method: "initialize",
      params: {
        processId: null,
        rootUri: `file:///${rootPath.replaceAll("\\", "/")}`,
        capabilities: {},
      },
    },
    { jsonrpc: "2.0", method: "initialized", params: {} },
    {
      jsonrpc: "2.0",
      method: "textDocument/didOpen",
      params: {
        textDocument: {
          uri: fileUri,
          languageId: "neastra",
          version: 1,
          text,
        },
      },
    },
    { jsonrpc: "2.0", id: 2, method: "shutdown", params: null },
    { jsonrpc: "2.0", method: "exit", params: null },
  ];
  const result = run(
    LSP,
    [],
    `${messages.map(lspFrame).join("")}`,
  );
  let rest = Buffer.from(result.stdout, "utf8");
  const diagnostics = [];
  while (rest.length > 0) {
    const headerEnd = rest.indexOf("\r\n\r\n");
    if (headerEnd < 0) break;
    const header = rest.subarray(0, headerEnd).toString("utf8");
    const match = /Content-Length:\s*(\d+)/i.exec(header);
    if (!match) break;
    const length = Number(match[1]);
    const start = headerEnd + 4;
    if (rest.length < start + length) break;
    const message = JSON.parse(rest.subarray(start, start + length).toString("utf8"));
    if (message.method === "textDocument/publishDiagnostics") {
      diagnostics.push(...(message.params?.diagnostics ?? []));
    }
    rest = rest.subarray(start + length);
  }
  return { status: result.status, diagnostics };
}

function makeProject(rootPath, target, mode, source) {
  mkdirSync(join(rootPath, "src"), { recursive: true });
  writeFileSync(
    join(rootPath, "core.json"),
    `${JSON.stringify({ package: { name: "suite01", version: "1.0.0", edition: "0.1", license: "MIT" } }, null, 2)}\n`,
  );
  writeFileSync(
    join(rootPath, "build.json"),
    `${JSON.stringify({ build: { defaultTarget: target, ...(mode ? { defaultMode: mode } : {}) }, nova: { entry: "src/main.ns" } }, null, 2)}\n`,
  );
  writeFileSync(join(rootPath, "src/main.ns"), source);
}

// F2: the driver's matrix must match the canonical source exactly.
record(
  "driver matrix matches canonical source",
  JSON.stringify(canonicalMatrix()) === JSON.stringify(TARGET_MODES),
  `${Object.keys(TARGET_MODES).length} targets`,
);

for (const [target, supported] of Object.entries(TARGET_MODES)) {
  for (const mode of ALL_MODES) {
    const name = `${target}/${mode} ${supported.includes(mode) ? "supported" : "unsupported"}`;
    const result = rpc("check", request(target, mode));
    if (supported.includes(mode)) acceptResult(name, result, mode, "explicit");
    else rejectResult(name, result, mode, "explicit");
  }
}

// F5: inferred modes and the other compiler entry points.
const INFERRED = [
  ["native", "core", "module app.main\npub fn main() {}\n"],
  ["native", "app", "module app.main\npub fn main() { println(\"x\") }\n"],
  ["native", "web", "@tags(fetch)\nmodule app.web\npub fn main() {}\n"],
  ["native", "system", "@tags(fs)\nmodule app.system\npub fn main() {}\n"],
  ["wasm-web", "web", "@tags(fetch)\nmodule app.web\npub fn main() {}\n"],
  ["wasm-web", "system", "@tags(fs)\nmodule app.system\npub fn main() {}\n"],
];
for (const [target, expectedMode, text] of INFERRED) {
  const result = rpc("check", request(target, null, text));
  if (TARGET_MODES[target].includes(expectedMode)) {
    acceptResult(`inferred ${target}/${expectedMode} supported`, result, expectedMode, "inferred");
  } else {
    rejectResult(`inferred ${target}/${expectedMode} unsupported`, result, expectedMode, "inferred");
  }
}

for (const method of ["check_project", "compile", "compile_project", "explain"]) {
  const result = rpc(method, {
    apiVersion: "1.0",
    ...(method.includes("_project")
      ? {
          sources: [
            {
              key: "main",
              path: "src/main.ns",
              text: "@tags(fs)\nmodule app.system\npub fn main() {}\n",
            },
          ],
        }
      : { source: { path: "src/main.ns", text: "@tags(fs)\nmodule app.system\npub fn main() {}\n" } }),
    target: "wasm-web",
    ...(method === "explain" ? {} : { mode: "system" }),
  });
  const diagnostics = diagnosticsOf(result);
  const ok =
    diagnostics.length >= 1 &&
    diagnostics.some((d) => d.code === "NS5008" && d.severity === "error");
  record(`${method} rejects wasm-web/system`, ok, `codes=[${diagnostics.map((d) => d.code).join(",")}]`);
}

// F1: CLI project check must use the manifest target/mode, not a collapsed
// hardcoded backend. LSP must read the same manifest.
const probeRoot = mkdtempSync(join(tmpdir(), "suite01-probe-"));
try {
  makeProject(
    probeRoot,
    "wasm-web",
    "system",
    "@tags(fs)\nmodule app.system\npub fn main() {}\n",
  );
  const cliProject = run(CLI, ["check", probeRoot, "--json"]);
  let cliProjectOk = false;
  let cliDetail = cliProject.stdout.slice(0, 200);
  try {
    const response = JSON.parse(cliProject.stdout);
    const diagnostics = response.diagnostics ?? [];
    cliProjectOk = diagnostics.some((d) => d.code === "NS5008");
    cliDetail = `codes=[${diagnostics.map((d) => d.code).join(",")}]`;
  } catch {
    cliDetail = `status=${cliProject.status} ${cliProject.stderr || cliProject.stdout}`.slice(0, 200);
  }
  record("CLI project check reads manifest target/mode", cliProjectOk, cliDetail);

  const lsp = lspDiagnostics(
    probeRoot,
    `file:///${join(probeRoot, "src/main.ns").replaceAll("\\", "/")}`,
    "@tags(fs)\nmodule app.system\npub fn main() {}\n",
  );
  const lspCodes = lsp.diagnostics.map((d) => d.code);
  record(
    "LSP reads manifest target/mode",
    lspCodes.includes("NS5008"),
    `codes=[${lspCodes.join(",")}]`,
  );

  const cliExplain = run(
    CLI,
    ["explain", join(probeRoot, "src/main.ns"), "--json", "--target", "wasm-web", "--mode", "system"],
  );
  record(
    "native CLI explain rejects wasm-web/system",
    cliExplain.stdout.includes("NS5008"),
    cliExplain.stdout.slice(0, 200),
  );

  for (const method of ["ast", "format"]) {
    const result = rpc(method, request("wasm-web", "system", "@tags(fs)\nmodule app.system\npub fn main() {}\n"));
    const diagnostics = diagnosticsOf(result);
    record(
      `${method} rejects wasm-web/system`,
      diagnostics.length === 1 &&
        diagnostics[0].code === "NS5008" &&
        diagnostics[0].severity === "error",
      `codes=[${diagnostics.map((d) => d.code).join(",")}]`,
    );
  }

  const projectBackend = rpc("compile_project", {
    apiVersion: "1.0",
    sources: [
      {
        key: "main",
        path: "src/main.ns",
        text: "module app.main\npub fn main() {}\n",
      },
    ],
    target: "wasm-web",
    mode: "core",
  });
  const backendCodes = diagnosticsOf(projectBackend).map((d) => d.code);
  record(
    "compile_project rejects unsupported project backend",
    backendCodes.includes("NS8001"),
    `codes=[${backendCodes.join(",")}]`,
  );
} finally {
  rmSync(probeRoot, { recursive: true, force: true });
}

{
  const result = rpc("check", request("totally-made-up", "core"));
  const diagnostics = diagnosticsOf(result);
  record(
    "unknown target rejected",
    diagnostics.length === 1 &&
      diagnostics[0].code === "NS5009" &&
      diagnostics[0].severity === "error",
    `codes=[${diagnostics.map((d) => d.code).join(",")}]`,
  );
}

{
  const result = rpc("check", request("JS", "system"));
  acceptResult("case-variant target canonicalized to js", result, "system", "explicit");
}

const head = (() => {
  try {
    return run("git", ["rev-parse", "HEAD"]).stdout.trim();
  } catch {
    return "(unavailable)";
  }
})();
const allPass = checks.every((check) => check.ok);
const report = [
  "# SUITE-01 evidence report",
  "",
  "Generated by conformance/suite/run-suite-01.mjs (deterministic; no timestamp).",
  `HEAD: ${head}`,
  `Compiler: ${COMPILER} sha256:${sha256(COMPILER)}`,
  `Driver sha256:${sha256(SELF)}`,
  `Matrix source sha256:${sha256(MATRIX_SOURCE)}`,
  "",
  "| Gate | Result | Detail |",
  "|---|---|---|",
  ...checks.map(
    (check) => `| ${check.name} | ${check.ok ? "PASS" : "FAIL"} | ${check.detail} |`,
  ),
  "",
  "## Verdict",
  "",
  allPass
    ? "PROVEN — every declared mode/target pair is accepted or rejected with NS5008, across all checked entry points."
    : "PARTIAL — see failing rows above.",
  "",
].join("\n");

const checkOnly = process.argv.includes("--check");
if (checkOnly) {
  if (!existsSync(REPORT) || readFileSync(REPORT, "utf8") !== report) {
    process.stderr.write("SUITE-01 report drift; run without --check to regenerate.\n");
    process.exit(1);
  }
} else {
  writeFileSync(REPORT, report, "utf8");
}
process.stdout.write(`SUITE-01 ${allPass ? "PROVEN" : "PARTIAL"} — report: ${REPORT}\n`);
process.exitCode = allPass ? 0 : 1;
