import assert from "node:assert/strict";
import test from "node:test";

import { decodeSharedState, encodeSharedState } from "../dist/url-state.js";

const state = {
  files: [
    { path: "core.json", text: '{"package":{"name":"x"}}' },
    { path: "src/main.ns", text: 'pub fn main() {\n    println("héllo 😀")\n}\n' },
  ],
  overrides: { edition: "0.2", target: "js", mode: "core", integerPolicy: "wrapping" },
  active: "src/main.ns",
};

test("URL state round-trips files, overrides, and unicode", () => {
  const fragment = encodeSharedState(state);
  assert.match(fragment, /^#p=[A-Za-z0-9_-]+$/u);
  assert.deepEqual(decodeSharedState(fragment), state);
});

test("URL state rejects invalid fragments", () => {
  assert.equal(decodeSharedState(""), undefined);
  assert.equal(decodeSharedState("#p=not-base64!"), undefined);
  assert.equal(decodeSharedState("#p=eyJmaWxlcyI6W10sIm92ZXJyaWRlcyI6eX0"), undefined);
});
