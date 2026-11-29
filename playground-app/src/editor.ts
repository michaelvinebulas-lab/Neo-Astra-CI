/** Lightweight code-editor surface: highlighted layer, gutter, and tab handling. */

const KEYWORDS = new Set([
  "as", "break", "const", "continue", "default", "defer", "else", "enum",
  "export", "false", "fn", "for", "foreign", "from", "if", "import", "in",
  "let", "match", "module", "mut", "not", "panic", "abort", "private", "pub",
  "return", "spawn", "struct", "true", "type", "while", "fail",
]);

function escapeHtml(value: string): string {
  return value
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;");
}

function span(kind: string, text: string): string {
  return `<span class="tok-${kind}">${escapeHtml(text)}</span>`;
}

export function highlightSource(text: string): string {
  let result = "";
  let i = 0;
  while (i < text.length) {
    const c = text[i] as string;
    if (c === "/" && text[i + 1] === "/") {
      let end = i;
      while (end < text.length && text[end] !== "\n") end++;
      result += span("comment", text.slice(i, end));
      i = end;
      continue;
    }
    if (c === '"') {
      let end = i + 1;
      while (end < text.length) {
        if (text[end] === "\\") {
          end += 2;
          continue;
        }
        if (text[end] === '"') {
          end++;
          break;
        }
        end++;
      }
      result += span("string", text.slice(i, end));
      i = end;
      continue;
    }
    if (/[0-9]/.test(c)) {
      let end = i;
      while (end < text.length && /[0-9a-fA-FxX._+-]/.test(text[end] as string)) end++;
      result += span("number", text.slice(i, end));
      i = end;
      continue;
    }
    if (/[A-Za-z_]/.test(c)) {
      let end = i;
      while (end < text.length && /[A-Za-z0-9_]/.test(text[end] as string)) end++;
      const word = text.slice(i, end);
      if (KEYWORDS.has(word)) result += span("keyword", word);
      else if (/^[A-Z]/.test(word)) result += span("type", word);
      else result += escapeHtml(word);
      i = end;
      continue;
    }
    result += escapeHtml(c);
    i++;
  }
  return result;
}

export function lineNumbers(text: string): string {
  const count = text === "" ? 1 : text.split("\n").length;
  return Array.from({ length: count }, (_, index) => String(index + 1)).join("\n");
}

export interface SourcePosition {
  /** One-based line and column, plus the UTF-16 index a textarea expects. */
  readonly line: number;
  readonly column: number;
  readonly index: number;
}

function utf8Length(codePoint: string): number {
  const value = codePoint.codePointAt(0) ?? 0;
  if (value <= 0x7f) return 1;
  if (value <= 0x7ff) return 2;
  if (value <= 0xffff) return 3;
  return 4;
}

/** Converts a UTF-8 byte offset from a diagnostic into an editor position. */
export function byteOffsetToPosition(text: string, byteOffset: number): SourcePosition {
  let bytes = 0;
  let index = 0;
  let line = 1;
  let column = 1;
  for (const codePoint of text) {
    const length = utf8Length(codePoint);
    if (bytes + length > byteOffset) return { line, column, index };
    bytes += length;
    index += codePoint.length;
    if (codePoint === "\n") {
      line++;
      column = 1;
    } else {
      column++;
    }
  }
  return { line, column, index };
}

/** Converts an editor position back to a UTF-8 byte offset. */
export function positionToByteOffset(text: string, line: number, column: number): number {
  let bytes = 0;
  let currentLine = 1;
  let currentColumn = 1;
  for (const codePoint of text) {
    if (currentLine === line && currentColumn === column) return bytes;
    bytes += utf8Length(codePoint);
    if (codePoint === "\n") {
      currentLine++;
      currentColumn = 1;
    } else {
      currentColumn++;
    }
  }
  return bytes;
}
