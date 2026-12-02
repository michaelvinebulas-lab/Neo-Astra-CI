import assert from "node:assert/strict";
import test from "node:test";

import {
  encodeJsName,
  FreshNames,
  generateModule,
  isSafeJsIdentifier,
  jsName,
} from "../dist/index.js";

const SPAN = { start: 0, end: 0 };

function makeIr(hirItems = [], { annotations = [], sourceText } = {}) {
  return {
    key: "app.main",
    path: "app/main.ns",
    ast: {
      name: ["app", "main"],
      attributes: [],
      items: [],
      header_span: SPAN,
      span: SPAN,
    },
    hir: {
      name: "app.main",
      items: hirItems,
      imports: [],
      symbols: { values: {}, types: {}, namespaces: {} },
      exports: { named: {}, default: null, stars: [] },
    },
    annotations,
    manualMemoryScopes: [],
    integerPolicy: "wrapping",
  };
}

function functionItem(name, statements = []) {
  return {
    name,
    kind: "Function",
    ty: null,
    span: SPAN,
    visibility: "Public",
    exported: true,
    declaration: {
      Function: {
        name,
        type_parameters: [],
        parameters: [],
        return_type: null,
        error_set: [],
        body: { statements, span: SPAN },
        span: SPAN,
      },
    },
  };
}

function returnLiteral(literal) {
  return {
    kind: {
      Return: {
        value: { kind: { Literal: literal }, span: SPAN },
      },
    },
    span: SPAN,
  };
}

function generate(hirItems, options = {}) {
  return generateModule({
    moduleName: "app.main",
    ir: makeIr(hirItems, options),
    ...(options.sourceText === undefined ? {} : { sourceText: options.sourceText }),
  });
}

test("jsName reduces every untrusted name to a plain identifier", () => {
  const payload = "evil\"; globalThis.__pwn = 1; //";
  const safe = jsName(payload);
  assert.match(safe, /^[A-Za-z_$][A-Za-z0-9_$]*$/u);
  // Encoded names are safe to emit, but intentionally not verbatim-safe:
  // they use the reserved `$astra_` prefix so they cannot shadow helpers.
  assert.equal(isSafeJsIdentifier(safe), false);
  assert.equal(safe.includes("__pwn"), false);
});

test("jsName encoding is injective, including encoded-looking names", () => {
  const encoded = encodeJsName("foo");
  assert.notEqual(jsName("foo"), jsName("Foo"));
  assert.notEqual(jsName(encoded), encoded);
  assert.notEqual(jsName(encoded), jsName("foo"));
});

test("reserved words are encoded rather than suffixed into collisions", () => {
  const safe = jsName("class");
  assert.notEqual(safe, "class");
  assert.match(safe, /^[A-Za-z_$][A-Za-z0-9_$]*$/u);
});

test("fresh names add collision-free suffixes", () => {
  const fresh = new FreshNames(["$script_math"]);
  assert.equal(fresh.fresh("$script_math"), "$script_math$1");
  assert.equal(fresh.fresh("$script_math"), "$script_math$2");
  assert.equal(fresh.fresh("$script_other"), "$script_other");
});

test("untrusted declaration names cannot inject generated source", () => {
  const malicious = 'evil"; globalThis.__pwn = 1; //';
  const generated = generate([functionItem(malicious)]);
  assert.deepEqual(generated.diagnostics, []);
  assert.equal(generated.code.includes("__pwn"), false);
  assert.equal(generated.code.includes(malicious), false);
  assert.match(generated.code, /^function \$astra_/mu);
});

test("malformed numeric and byte payloads are rejected with NS8002", () => {
  const cases = [
    { Integer: "1; globalThis.__pwn = 1; //" },
    { Float: "1.5; globalThis.__pwn = 1; //" },
    { Bytes: ["1; globalThis.__pwn = 1; //"] },
  ];
  for (const literal of cases) {
    const generated = generate([functionItem("main", [returnLiteral(literal)])]);
    assert.ok(
      generated.diagnostics.some((diagnostic) => diagnostic.code === "NS8002"),
      JSON.stringify(generated.diagnostics),
    );
    assert.equal(generated.code.includes("__pwn"), false);
  }
});

test("valid numeric literals keep their canonical spelling", () => {
  const generated = generate([
    functionItem("main", [
      returnLiteral({ Integer: "0xFFu8" }),
      returnLiteral({ Float: "1.5e-3f32" }),
      returnLiteral({ Bytes: [1, 2, 255] }),
    ]),
  ]);
  assert.deepEqual(generated.diagnostics, []);
  assert.equal(generated.code.includes("255"), true);
  assert.match(generated.code, /\$float\(1\.5e-3\)/u);
  assert.match(generated.code, /new Uint8Array\(\[1, 2, 255\]\)/u);
});

const BASE64_VLQ =
  "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

function firstMapping(mappings) {
  const lines = mappings.split(";");
  const index = lines.findIndex((line) => line.length > 0);
  const values = [];
  let shift = 0;
  let value = 0;
  for (const char of lines[index].split(",")[0]) {
    const digit = BASE64_VLQ.indexOf(char);
    value += (digit & 31) << shift;
    if ((digit & 32) !== 0) {
      shift += 5;
      continue;
    }
    const negative = (value & 1) === 1;
    value >>= 1;
    values.push(negative ? -value : value);
    shift = 0;
    value = 0;
  }
  return { generatedLine: index, sourceLine: values[2] };
}

test("@script source maps start at generated line zero (no stale header)", () => {
  const sourceText = [
    "module app.main",
    "",
    "@script:js evil",
    "export function f() {}",
    "",
  ].join("\n");
  const bodyStart = sourceText.indexOf("export function f() {}");
  const block = {
    language: "js",
    name: "evil\"; globalThis.__pwn = 1; //",
    mode: "",
    exports: [],
    raw_source: "export function f() {}\n",
    span: SPAN,
    header_span: SPAN,
    body_span: { start: bodyStart, end: bodyStart + 23 },
  };
  const generated = generate(
    [
      {
        name: block.name,
        kind: "Function",
        ty: null,
        span: SPAN,
        visibility: "Public",
        exported: false,
        declaration: { ScriptBlock: block },
      },
    ],
    { sourceText },
  );
  assert.deepEqual(generated.diagnostics, []);
  assert.equal(generated.code.includes("__pwn"), false);
  const artifact = generated.artifacts[0];
  assert.ok(artifact);
  assert.equal(artifact.path.includes(".."), false);
  assert.match(artifact.path, /^app\/main\.\$astra_/u);
  const map = JSON.parse(artifact.sourceMap);
  const { generatedLine, sourceLine } = firstMapping(map.mappings);
  assert.equal(generatedLine, 0);
  assert.equal(sourceLine, 3);
});
