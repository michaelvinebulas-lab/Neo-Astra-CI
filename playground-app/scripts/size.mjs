// Measures the gzipped payload of the static playground bundle.
// Run: node playground-app/scripts/size.mjs
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join, resolve } from "node:path";
import { gzipSync } from "node:zlib";
import { fileURLToPath } from "node:url";

const root = resolve(fileURLToPath(new URL("..", import.meta.url)));
const releaseWasm = resolve(root, "../target/wasm32-unknown-unknown/release/astra_wasm.wasm");
const debugWasm = resolve(root, "../target/wasm32-unknown-unknown/debug/astra_wasm.wasm");
const wasm =
  process.env.ASTRA_WASM ??
  (statSync(releaseWasm, { throwIfNoEntry: false }) ? releaseWasm : debugWasm);

const files = [join(root, "index.html")];
for (const name of readdirSync(join(root, "dist"))) {
  if (name.endsWith(".js")) files.push(join(root, "dist", name));
}
if (statSync(wasm, { throwIfNoEntry: false })) files.push(wasm);

let raw = 0;
let gzipped = 0;
for (const file of files) {
  const bytes = readFileSync(file);
  raw += bytes.length;
  gzipped += gzipSync(bytes, { level: 9 }).length;
}

const mb = (bytes) => (bytes / 1024 / 1024).toFixed(2);
process.stdout.write(
  `files=${files.length} raw=${mb(raw)} MiB gzip=${mb(gzipped)} MiB (${gzipped} bytes)\n`,
);
if (gzipped > 5 * 1024 * 1024) {
  process.stderr.write("payload exceeds the 5 MiB budget\n");
  process.exitCode = 1;
}
