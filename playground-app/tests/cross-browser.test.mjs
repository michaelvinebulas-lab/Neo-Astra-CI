import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));
const html = readFileSync(join(root, "index.html"), "utf8");

test("page declares a restrictive content security policy", () => {
  const csp = /Content-Security-Policy" content="([^"]+)"/u.exec(html);
  assert.ok(csp, "missing CSP meta tag");
  for (const directive of ["default-src 'self'", "object-src 'none'", "base-uri 'none'"]) {
    assert.ok(csp[1].includes(directive), `missing ${directive}`);
  }
  assert.doesNotMatch(csp[1], /connect-src \*/u);
});

test("page has no analytics or third-party script", () => {
  assert.doesNotMatch(html, /google-analytics|gtag|analytics\./iu);
  assert.doesNotMatch(html, /<script[^>]+src=["']https?:/iu);
});

test("browser bundle has no Node-only imports", () => {
  const dist = join(root, "dist");
  const files = readdirSync(dist).filter((name) => name.endsWith(".js"));
  assert.ok(files.length > 0);
  for (const name of files) {
    const text = readFileSync(join(dist, name), "utf8");
    assert.doesNotMatch(text, /require\(["']node:/u, `${name} imports a Node builtin`);
    assert.doesNotMatch(text, /from ["']node:/u, `${name} imports a Node builtin`);
  }
});
