// PV-03 proof driver: one source, three manifest policies. It proves that the
// policy is recorded in build metadata, that the mode and grammar are unchanged,
// that safe-checked trapping is observable on JS, and that targets which cannot
// honor a policy reject explicitly.
//
// Run from anywhere: node conformance/vision/run-pv03.mjs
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
const CLI =
  process.env.ASTRA_CLI ?? join(ROOT, "orchestrator/packages/cli/dist/index.js");
const COMPILER_BIN =
  process.env.ASTRA_COMPILER_BIN ??
  join(ROOT, "target/debug", `astra-compiler${process.platform === "win32" ? ".exe" : ""}`);
const REPORT = join(HERE, "pv03-report.md");
const SOURCE = join(HERE, "pv03-policy.ns");

const checks = [];

function record(name, ok, detail) {
  checks.push({ name, ok, detail });
}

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

function normalizeExplanation(text) {
  return text.replace(/\r\n/g, "\n").replace(/\(\d+\.\.\d+\)/g, "(span)").trimEnd();
}

function copyProject(project, name) {
  const destination = join(project, name);
  cpSync(join(HERE, "pv03", name), destination, { recursive: true });
  mkdirSync(join(destination, "src"), { recursive: true });
  copyFileSync(SOURCE, join(destination, "src", "main.ns"));
  return destination;
}

function patchedBuild(projectDir, name, patch) {
  const destination = join(project, name);
  cpSync(projectDir, destination, { recursive: true });
  const buildPath = join(destination, "build.json");
  const build = JSON.parse(readFileSync(buildPath, "utf8"));
  patch(build);
  writeFileSync(buildPath, `${JSON.stringify(build, null, 2)}\n`);
  return destination;
}

function build(dir, target) {
  const result = cli(["build", dir, "--target", target, "--json"], ROOT);
  return { result, report: parseJson(result, `build ${target}`) };
}

function runner(dir, target) {
  const outDir = join(dir, "dist", target);
  writeFileSync(
    join(outDir, "package.json"),
    '{ "type": "module" }\n',
  );
  writeFileSync(
    join(outDir, "runner.mjs"),
    'import { main } from "./src/main.js";\nmain();\n',
  );
  return run(process.execPath, [join(outDir, "runner.mjs")], outDir);
}

const project = mkdtempSync(join(tmpdir(), "pv03-"));
const scrub = (text) =>
  text.replaceAll(project.replaceAll("\\", "/"), "<project>").replaceAll(project, "<project>");
const displayCompiler = COMPILER_BIN.replaceAll(ROOT, "<repo>")
  .replaceAll(ROOT.replaceAll("\\", "/"), "<repo>")
  .replaceAll("\\", "/");
let report;
try {
  const a = copyProject(project, "a");
  const b = copyProject(project, "b");
  const c = copyProject(project, "c");

  const expectedExplanation = normalizeExplanation(
    readFileSync(join(HERE, "pv03.explain.txt"), "utf8"),
  );
  const trees = {};
  for (const [name, dir] of [
    ["a", a],
    ["b", b],
    ["c", c],
  ]) {
    const explained = parseJson(cli(["explain", dir, "--json"], ROOT), `${name} explain`);
    trees[name] = normalizeExplanation(explained.explanation ?? "");
    record(
      `${name} explain snapshot`,
      trees[name] === expectedExplanation,
      trees[name],
    );
  }
  record(
    "mode unchanged by policies",
    trees.a === trees.b && trees.a === trees.c,
    Object.values(trees)[0] ?? "(none)",
  );

  const builds = {};
  const runs = {};
  for (const [name, dir] of [
    ["a", a],
    ["b", b],
    ["c", c],
  ]) {
    const built = build(dir, "js");
    builds[name] = built;
    runs[name] = runner(dir, "js");
  }

  const expectedStdout = "-2147483648\n10\n";
  for (const name of ["a", "c"]) {
    record(
      `${name} build metadata`,
      builds[name].result.status === 0 &&
        builds[name].report.metadata?.integerPolicy === "wrapping",
      JSON.stringify(builds[name].report.metadata ?? {}),
    );
    record(
      `${name} observable output`,
      runs[name].status === 0 && runs[name].stdout === expectedStdout,
      scrub(runs[name].stdout.trim()),
    );
  }
  record(
    "c records native string model",
    builds.c.report.metadata?.stringsModel === "native",
    JSON.stringify(builds.c.report.metadata ?? {}),
  );
  record(
    "a records utf8 string model",
    builds.a.report.metadata?.stringsModel === "utf8",
    JSON.stringify(builds.a.report.metadata ?? {}),
  );

  record(
    "b build metadata",
    builds.b.result.status === 0 &&
      builds.b.report.metadata?.integerPolicy === "safe-checked",
    JSON.stringify(builds.b.report.metadata ?? {}),
  );
  const checkedSource = readFileSync(join(b, "dist/js/src/main.js"), "utf8");
  record(
    "b emits an explicit checked trap",
    checkedSource.includes("$checked_i32") &&
      checkedSource.includes("integer overflow"),
    "$checked_i32 + integer overflow",
  );
  const trapped = runs.b.status !== 0 && /integer overflow/i.test(`${runs.b.stdout}${runs.b.stderr}`);
  record("b traps at runtime", trapped, `${runs.b.status}: ${scrub((runs.b.stderr || runs.b.stdout).trim().split("\n")[0] ?? "")}`);

  // Negative control: the trap is caused by the manifest policy, not by the
  // source. Switching the copy back to wrapping must restore normal output.
  const negativeB = patchedBuild(b, "negative-b", (manifest) => {
    manifest.math.integers = "wrapping";
  });
  const negativeBuild = build(negativeB, "js");
  const negativeRun = runner(negativeB, "js");
  record(
    "negative control: removing safe-checked removes trap",
    negativeBuild.result.status === 0 &&
      negativeBuild.report.metadata?.integerPolicy === "wrapping" &&
      negativeRun.status === 0 &&
      negativeRun.stdout === expectedStdout,
    scrub(negativeRun.stdout.trim()),
  );

  const aSource = readFileSync(join(a, "dist/js/src/main.js"), "utf8");
  const cSource = readFileSync(join(c, "dist/js/src/main.js"), "utf8");
  record(
    "string model does not change generated source",
    aSource === cSource,
    `sha256 ${createHash("sha256").update(aSource).digest("hex")}`,
  );

  // Targets that cannot honor a policy must reject instead of degrading.
  const nativeB = build(b, "native");
  const nativeCodes = (nativeB.report.diagnostics ?? []).map((d) => d.code);
  record(
    "native rejects safe-checked",
    nativeB.result.status !== 0 && nativeCodes.includes("NS8001"),
    nativeCodes.join(", ") || "(no diagnostics)",
  );

  const arbitrary = patchedBuild(a, "arbitrary", (manifest) => {
    manifest.math.integers = "arbitrary";
  });
  const nativeArbitrary = build(arbitrary, "native");
  const arbitraryCodes = (nativeArbitrary.report.diagnostics ?? []).map((d) => d.code);
  record(
    "native rejects arbitrary",
    nativeArbitrary.result.status !== 0 && arbitraryCodes.includes("NS8001"),
    arbitraryCodes.join(", ") || "(no diagnostics)",
  );

  const jsArbitrary = build(arbitrary, "js");
  const arbitraryRun = runner(arbitrary, "js");
  record(
    "js honors arbitrary integers",
    jsArbitrary.result.status === 0 &&
      jsArbitrary.report.metadata?.integerPolicy === "arbitrary" &&
      arbitraryRun.status === 0 &&
      arbitraryRun.stdout === "2147483648\n10\n",
    scrub(arbitraryRun.stdout.trim()),
  );

  // Invalid manifest values must be rejected, not silently defaulted.
  for (const [name, patch] of [
    ["bad-integer", (manifest) => { manifest.math.integers = "banana"; }],
    ["bad-string", (manifest) => { manifest.strings.model = "utf16"; }],
  ]) {
    const invalid = patchedBuild(a, name, patch);
    const checked = cli(["check", invalid, "--json"], ROOT);
    const diagnostics = parseJson(checked, `${name} check`).diagnostics ?? [];
    const codes = diagnostics.map((d) => d.code);
    record(
      `${name} rejected`,
      checked.status !== 0 && codes.includes("NS9012"),
      codes.join(", ") || "(no diagnostics)",
    );
  }

  // Adversarial: misspelled or nested policy keys must not silently default.
  const misspelled = join(project, "misspelled");
  cpSync(a, misspelled, { recursive: true });
  const manifest = JSON.parse(readFileSync(join(misspelled, "build.json"), "utf8"));
  manifest.math = { Integers: "arbitrary" };
  manifest.strings = { Model: "native" };
  writeFileSync(join(misspelled, "build.json"), `${JSON.stringify(manifest, null, 2)}\n`);
  const bad = cli(["check", misspelled, "--json"], ROOT);
  const badCodes = (parseJson(bad, "misspelled check").diagnostics ?? []).map((d) => d.code);
  record(
    "misspelled policy keys are rejected",
    bad.status !== 0 && badCodes.includes("NS9012"),
    badCodes.join(", ") || "(no diagnostics)",
  );

  const allPass = checks.every((check) => check.ok);
  report = [
    "# PV-03 evidence report",
    "",
    `Generated: ${new Date().toISOString()}`,
    "Source: `conformance/vision/pv03-policy.ns` (identical bytes in all three projects).",
    "Manifests: `conformance/vision/pv03/{a,b,c}/`.",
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
    "## Snapshot",
    "",
    "```text",
    expectedExplanation,
    "```",
    "",
    "## Captured build metadata",
    "",
    "```json",
    JSON.stringify(
      Object.fromEntries(
        Object.entries(builds).map(([name, entry]) => [name, entry.report.metadata ?? {}]),
      ),
      null,
      2,
    ),
    "```",
    "",
    "## Captured outputs",
    "",
    "- A stdout: `" + scrub(runs.a.stdout.trim()) + "`",
    "- C stdout: `" + scrub(runs.c.stdout.trim()) + "`",
    "- B exit: `" + String(runs.b.status) + "`",
    "- Native B diagnostics: `" + nativeCodes.join(", ") + "`",
    "- Native arbitrary diagnostics: `" + arbitraryCodes.join(", ") + "`",
    "",
    "## Verdict",
    "",
    allPass
      ? "PROVEN — policies are explicit in the manifest, recorded in build metadata, do not leak into mode inference, change observable behavior only when the target honors them, and are rejected explicitly when they cannot be honored."
      : "PARTIAL — see the failing checks above.",
    "",
  ].join("\n");
  writeFileSync(REPORT, report);
  process.stdout.write(
    `${allPass ? "PV-03 PROVEN" : "PV-03 PARTIAL"} — report: ${REPORT}\n`,
  );
  if (!allPass) process.exitCode = 1;
} finally {
  rmSync(project, { recursive: true, force: true });
}
