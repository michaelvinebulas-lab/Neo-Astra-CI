import assert from "node:assert/strict";
import test from "node:test";

import { capTranscript } from "../dist/runner.js";

test("transcript under the limit is unchanged", () => {
  assert.deepEqual(capTranscript("[stdout] hi", 100), { text: "[stdout] hi", truncated: false });
});

test("transcript over the limit is capped and marked", () => {
  const result = capTranscript("x".repeat(1000), 100);
  assert.equal(result.truncated, true);
  assert.ok(result.text.length <= 100);
  assert.match(result.text, /output capped/u);
});
