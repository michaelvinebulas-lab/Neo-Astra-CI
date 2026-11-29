import assert from "node:assert/strict";
import test from "node:test";

import { byteOffsetToPosition, positionToByteOffset } from "../dist/editor.js";

test("byte offsets map to one-based line and column", () => {
  const text = "let a = 1\nlet 😀 = 2\n";
  const secondLine = Buffer.byteLength("let a = 1\n", "utf8");
  assert.deepEqual(byteOffsetToPosition(text, 0), { line: 1, column: 1, index: 0 });
  const atEmoji = byteOffsetToPosition(text, secondLine + Buffer.byteLength("let ", "utf8"));
  assert.equal(atEmoji.line, 2);
  assert.equal(atEmoji.column, 5);
  assert.equal(text.codePointAt(atEmoji.index), 0x1f600);
});

test("position to byte offset is the inverse for ASCII and unicode", () => {
  const text = "abc\nhéllo\n";
  for (const [line, column] of [
    [1, 1],
    [2, 1],
    [2, 3],
  ]) {
    const offset = positionToByteOffset(text, line, column);
    const position = byteOffsetToPosition(text, offset);
    assert.equal(position.line, line);
    assert.equal(position.column, column);
  }
});
