import assert from "node:assert/strict";
import test from "node:test";

import { SAMPLES } from "../dist/samples.js";

test("sample gallery is offline and internally consistent", () => {
  assert.ok(SAMPLES.length >= 6);
  for (const sample of SAMPLES) {
    const paths = sample.files.map((file) => file.path);
    assert.ok(paths.includes("core.json"), `${sample.name}: missing core.json`);
    assert.ok(paths.includes("src/main.ns"), `${sample.name}: missing source`);
    const source = sample.files.find((file) => file.path === "src/main.ns");
    assert.match(source.text, /pub fn main/u, `${sample.name}: missing main`);
    for (const file of sample.files) {
      assert.doesNotMatch(file.text, /https?:\/\//u, `${sample.name}: sample must be offline`);
    }
  }
});
