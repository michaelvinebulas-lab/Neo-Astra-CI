import assert from "node:assert/strict";
import test from "node:test";

import {
  PINNED_TYPESCRIPT_VERSION,
  resolveNativeTypeScript,
  typeScriptCompilerVersion,
} from "../dist/index.js";

test("compiler version is read from the executable itself", () => {
  const version = typeScriptCompilerVersion(process.execPath);
  assert.equal(typeof version, "string");
  assert.ok(version.length > 0);
});

test("ASTRA_TSC_BIN cannot bypass the pinned version check", () => {
  const previous = process.env["ASTRA_TSC_BIN"];
  try {
    // Node answers --version with a different version string. Even if a
    // pinned typescript package is installed, the explicit binary must be
    // rejected because it is the executable that would actually run.
    process.env["ASTRA_TSC_BIN"] = process.execPath;
    const resolved = resolveNativeTypeScript();
    assert.ok(resolved.error !== undefined, JSON.stringify(resolved));
    assert.match(resolved.error, new RegExp(`typescript@${PINNED_TYPESCRIPT_VERSION} is required`));
  } finally {
    if (previous === undefined) delete process.env["ASTRA_TSC_BIN"];
    else process.env["ASTRA_TSC_BIN"] = previous;
  }
});
