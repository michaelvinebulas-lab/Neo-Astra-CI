// SUITE-01 proof driver: the portable target/mode compatibility matrix.
//
// For every declared target and mode, `check` must either accept the pair or
// reject it with NS5008. Inferred requirements must also be checked against
// the target, and unknown targets must fail explicitly.
//
// Run from anywhere: node conformance/suite/run-suite-01.mjs
// Override: ASTRA_COMPILER_BIN
import { spawnSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const HERE = dirname(fileURLToPath(import.meta.url));
const ROOT = resolve(HERE, "..", "..");
const COMPILER =
  process.env.ASTRA_COMPILER_BIN ??
  join(
    ROOT,
    "target/debug",
    process.platform === "win32" ? "astra-compiler.exe" : "astra-compiler",
  );
const REPORT = join(HERE, "suite-01-report.md");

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
};

const checks = [];
const record = (name, ok, detail) => checks.push({ name, ok, detail });

function rpc(method, params) {
  const input = `${JSON.stringify({
    jsonrpc: "2.0",
    id: 1,
    method,
    params: {
      apiVersion: "1.0",
      source: {
        path: "src/main.ns",
        text: "module app.main\npub fn main() {}\n",
      },
      ...params,
    },
  })}\n`;
  const result = spawnSync(COMPILER, [], {
    cwd: ROOT,
    input,
    encoding: "utf8",
    maxBuffer: 16 * 1024 * 1024,
    windowsHide: true,
  });
  if (result.error) throw result.error;
  try {
    return JSON.parse(result.stdout);
  } catch {
    throw new Error(`compiler did not print JSON: ${result.stdout}\n${result.stderr}`);
  }
}

for (const [target, supported] of Object.entries(TARGET_MODES)) {
  for (const mode of ["core", "app", "web", "system"]) {
    const expected = supported.includes(mode);
    const response = rpc("check", { target, mode });
    const result = response.result ?? {};
    const codes = (result.diagnostics ?? []).map((d) => d.code);
    const ok = expected ? codes.length === 0 : codes.includes("NS5008");
    record(
      `${target}/${mode} ${expected ? "supported" : "unsupported"}`,
      ok,
      `codes=[${codes.join(",")}]`,
    );
  }
}

{
  const response = rpc("check", { target: "totally-made-up", mode: "core" });
  const result = response.result ?? {};
  const codes = (result.diagnostics ?? []).map((d) => d.code);
  record(
    "unknown target rejected",
    codes.includes("NS5008"),
    `codes=[${codes.join(",")}]`,
  );
}

{
  const input = `${JSON.stringify({
    jsonrpc: "2.0",
    id: 2,
    method: "check",
    params: {
      apiVersion: "1.0",
      source: {
        path: "src/main.ns",
        text: "@tags(fs)\nmodule app.system\npub fn main() {}\n",
      },
      target: "wasm-web",
    },
  })}\n`;
  const result = spawnSync(COMPILER, [], {
    cwd: ROOT,
    input,
    encoding: "utf8",
    maxBuffer: 16 * 1024 * 1024,
    windowsHide: true,
  });
  const response = JSON.parse(result.stdout);
  const check = response.result ?? {};
  const codes = (check.diagnostics ?? []).map((d) => d.code);
  record(
    "inferred system mode rejected on wasm-web",
    codes.includes("NS5008"),
    `codes=[${codes.join(",")}] mode=${check.metadata?.mode ?? "(none)"}`,
  );
}

const allPass = checks.every((check) => check.ok);
const report = [
  "# SUITE-01 evidence report",
  "",
  `Generated: ${new Date().toISOString()}`,
  "",
  "| Gate | Result | Detail |",
  "|---|---|---|",
  ...checks.map(
    (check) => `| ${check.name} | ${check.ok ? "PASS" : "FAIL"} | ${check.detail} |`,
  ),
  "",
  `## Verdict`,
  "",
  allPass
    ? "PROVEN — every declared mode/target pair is accepted or rejected with NS5008."
    : "PARTIAL — see failing rows above.",
  "",
];
mkdirSync(HERE, { recursive: true });
writeFileSync(REPORT, report.join("\n"), "utf8");
process.stdout.write(`SUITE-01 ${allPass ? "PROVEN" : "PARTIAL"} — report: ${REPORT}\n`);
process.exitCode = allPass ? 0 : 1;
