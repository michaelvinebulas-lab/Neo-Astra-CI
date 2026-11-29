import assert from "node:assert/strict";
import test from "node:test";

import { summarizeSoak } from "../dist/soak.js";

test("soak summary detects stable memory", () => {
  const samples = Array.from({ length: 1000 }, (_, index) => ({
    iteration: index + 1,
    usedBytes: 10_000_000 + index,
    durationMs: 1,
  }));
  const summary = summarizeSoak(samples);
  assert.equal(summary.iterations, 1000);
  assert.equal(summary.failures, 0);
  assert.equal(summary.growthBytes, 999);
  assert.equal(summary.stable, true);
  assert.equal(summary.measured, true);
});

test("soak summary detects failure and unmeasured hosts", () => {
  const partial = summarizeSoak([{ iteration: 1, usedBytes: 100, durationMs: 1 }]);
  assert.equal(partial.failures, 999);
  assert.equal(partial.stable, false);
  const unmeasured = summarizeSoak(
    Array.from({ length: 1000 }, (_, index) => ({
      iteration: index + 1,
      usedBytes: null,
      durationMs: 1,
    })),
  );
  assert.equal(unmeasured.measured, false);
  assert.equal(unmeasured.stable, true);
});
