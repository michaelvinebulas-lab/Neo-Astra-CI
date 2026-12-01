/** Sandboxed execution of generated JavaScript modules. */

import type { CompiledFile } from "./codegen.js";

export interface RunResult {
  readonly output: string;
  /** Attributed transcript shown in the UI (stdout, stderr, and exit codes). */
  readonly transcript: string;
  readonly truncated: boolean;
  readonly passed: boolean | undefined;
}

/** Caps captured output so a runaway program cannot flood the UI. */
export function capTranscript(text: string, maxChars = 20000): {
  readonly text: string;
  readonly truncated: boolean;
} {
  if (text.length <= maxChars) return { text, truncated: false };
  const marker = `\n[output capped at ${String(maxChars)} characters]`;
  if (marker.length >= maxChars) {
    return { text: marker.slice(0, maxChars), truncated: true };
  }
  const shown = Math.max(0, maxChars - marker.length);
  return {
    text: `${text.slice(0, shown)}${marker}`,
    truncated: true,
  };
}

interface RunnerMessage {
  readonly source?: unknown;
  readonly nonce?: unknown;
  readonly type?: unknown;
  readonly text?: unknown;
}

type RunnerEventType = "stdout" | "stderr" | "exit" | "done" | "error";

function specifier(key: string): string {
  return `@playground/${encodeURIComponent(key)}`;
}

function dataUrl(code: string): string {
  return `data:text/javascript,${encodeURIComponent(code)}`;
}

/** Incremental, capped accumulation of stdout, stderr, and exit messages. */
function outputBuffer(maxChars: number): {
  readonly append: (type: RunnerEventType, text: string) => void;
  readonly result: (expected: string) => RunResult;
} {
  let output = "";
  let transcript = "";
  let truncated = false;
  const appendCapped = (current: string, text: string): string => {
    if (current.length >= maxChars) {
      truncated = true;
      return current;
    }
    const room = maxChars - current.length;
    if (text.length > room) {
      truncated = true;
      return current + text.slice(0, room);
    }
    return current + text;
  };
  return {
    append(type, text) {
      if (type === "stdout" || type === "stderr") {
        if (type === "stdout") output = appendCapped(output, text);
        transcript = appendCapped(transcript, `[${type}] ${text}`);
        return;
      }
      if (type === "exit") {
        transcript = appendCapped(transcript, `[exit] ${text}\n`);
      }
    },
    result(expected) {
      const trimmed = expected.trim();
      const capped = capTranscript(transcript, maxChars);
      return {
        output,
        transcript: capped.text,
        truncated: truncated || capped.truncated,
        passed: trimmed === "" ? undefined : output.trim() === trimmed,
      };
    },
  };
}

function runNonce(): string {
  if (typeof crypto !== "undefined" && typeof crypto.randomUUID === "function") {
    return crypto.randomUUID();
  }
  return `${String(Date.now())}-${String(Math.random())}`;
}

function entryKey(files: readonly CompiledFile[]): string {
  return (
    files.find((file) => file.key.includes("main"))?.key ??
    (files[0] as CompiledFile).key
  );
}

/**
 * Source executed inside the runner Worker.
 *
 * The worker scope is a real OS thread, so the parent can `.terminate()` it
 * even when user code is stuck in a synchronous loop. Untrusted modules are
 * imported only after network/worker-creation capabilities are removed, every
 * message carries a per-run nonce, and all output is capped by the parent.
 */
function workerSource(nonce: string): string {
  return `
const NONCE = ${JSON.stringify(nonce)};
const nativePostMessage = globalThis.postMessage.bind(globalThis);
const nativeClose = globalThis.close.bind(globalThis);
const send = function (type, text) {
  nativePostMessage({ source: "playground-runner", nonce: NONCE, type: type, text: String(text ?? "") });
};
// Generated code is untrusted: strip network and worker-spawning capabilities
// before its modules are imported. The module loader itself only needs Blob,
// URL, and dynamic import, which are left intact.
for (const key of ["fetch", "XMLHttpRequest", "WebSocket", "EventSource", "indexedDB", "caches", "importScripts", "Worker", "SharedWorker", "Notification"]) {
  try { Object.defineProperty(globalThis, key, { value: undefined, configurable: false, writable: false }); } catch (_) {}
}
globalThis.process = {
  stdout: { write: function (text) { send("stdout", text); } },
  stderr: { write: function (text) { send("stderr", text); } },
  exit: function (code) { send("exit", code); send("done", ""); setTimeout(nativeClose, 0); }
};
globalThis.close = function () { send("done", ""); setTimeout(nativeClose, 0); };
globalThis.onmessage = async function (event) {
  const data = event.data;
  if (data === null || typeof data !== "object" || data.source !== "playground-bootstrap" || data.nonce !== NONCE) return;
  try {
    const modules = data.modules;
    const urls = new Map();
    for (const module of modules) {
      urls.set(module[0], URL.createObjectURL(new Blob([module[1]], { type: "text/javascript" })));
    }
    // Rewrite bare playground specifiers to blob URLs. A pass per module is
    // enough to resolve transitive (and cyclic) imports.
    for (let pass = 0; pass < modules.length; pass += 1) {
      for (const module of modules) {
        let code = module[1];
        for (const dependency of modules) {
          const quotedSpecifier = JSON.stringify(dependency[0]);
          const escapedSpecifier = quotedSpecifier.replace(/[.*+?^\${}()|[\]\\]/g, "\\$&");
          // Only rewrite module specifiers in import/export positions, never
          // substrings that happen to occur in ordinary string literals.
          const pattern = new RegExp(\`(from\\s*|import\\s*\\(\\s*)\${escapedSpecifier}\`, "g");
          code = code.replace(pattern, \`$1\${JSON.stringify(urls.get(dependency[0]))}\`);
        }
        urls.set(module[0], URL.createObjectURL(new Blob([code], { type: "text/javascript" })));
      }
    }
    const imported = await import(urls.get(data.entry));
    if (typeof imported.main === "function") imported.main();
    send("done", "");
  } catch (error) {
    send("error", error && error.stack ? error.stack : String(error));
  }
};
`;
}

/**
 * Hard-timeout runner backed by a Worker.
 *
 * Returns to the iframe fallback if module workers cannot be constructed.
 * The fallback shares all output/comparison logic but cannot interrupt a
 * synchronous infinite loop; browsers with Worker support always take this
 * path and get a real external termination.
 */
function runProjectInWorker(
  files: readonly CompiledFile[],
  expected: string,
  timeoutMs: number,
  maxChars: number,
): Promise<RunResult> {
  const nonce = runNonce();
  const url = URL.createObjectURL(
    new Blob([workerSource(nonce)], { type: "text/javascript" }),
  );
  let worker: Worker;
  try {
    worker = new Worker(url, { type: "module" });
  } catch {
    URL.revokeObjectURL(url);
    return runProjectInIframe(files, expected, timeoutMs, maxChars);
  }

  return new Promise<RunResult>((resolve, reject) => {
    const buffer = outputBuffer(maxChars);
    let settled = false;
    const finish = (result: RunResult | undefined, error?: Error): void => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      worker.onmessage = null;
      worker.onerror = null;
      // The essential difference from the iframe runner: terminate the
      // isolated thread even when its event loop is blocked by user code.
      worker.terminate();
      URL.revokeObjectURL(url);
      if (error !== undefined) reject(error);
      else resolve(result as RunResult);
    };
    const timer = setTimeout(() => {
      finish(undefined, new Error("PGW0002: program exceeded the run time limit."));
    }, timeoutMs);
    worker.onmessage = (event: MessageEvent): void => {
      if (event.target !== worker) return;
      const message = event.data as RunnerMessage | null;
      if (message === null || typeof message !== "object") return;
      if (message["source"] !== "playground-runner" || message["nonce"] !== nonce) {
        return;
      }
      const type = message["type"];
      const text = String(message["text"] ?? "");
      if (type === "stdout" || type === "stderr" || type === "exit") {
        buffer.append(type, text);
        return;
      }
      if (type === "error") {
        finish(undefined, new Error(text));
        return;
      }
      if (type !== "done") return;
      finish(buffer.result(expected));
    };
    worker.onerror = (event: ErrorEvent): void => {
      event.preventDefault();
      finish(undefined, new Error(event.message || "PGW0003: runner worker failed."));
    };
    worker.postMessage({
      source: "playground-bootstrap",
      nonce,
      entry: specifier(entryKey(files)),
      modules: files.map((file) => [specifier(file.key), file.code]),
    });
  });
}

/**
 * Legacy iframe runner. Kept for environments without module Worker support.
 *
 * LIMIT: a synchronous infinite loop in the iframe blocks its own event loop,
 * so the parent's timeout can report a failure but cannot stop that loop from
 * consuming CPU until the iframe is removed. Use a Worker-capable browser for
 * a hard timeout.
 */
function runProjectInIframe(
  files: readonly CompiledFile[],
  expected: string,
  timeoutMs: number,
  maxChars: number,
): Promise<RunResult> {
  return new Promise<RunResult>((resolve, reject) => {
    const imports = Object.fromEntries(
      files.map((file) => [specifier(file.key), dataUrl(file.code)]),
    );
    const html = `<!doctype html>
<html><body>
<script>
globalThis.__pgSend = function (type, text) {
  parent.postMessage({ source: "playground-runner", type: type, text: String(text ?? "") }, "*");
};
globalThis.process = {
  stdout: { write: function (text) { globalThis.__pgSend("stdout", text); } },
  stderr: { write: function (text) { globalThis.__pgSend("stderr", text); } },
  exit: function (code) { globalThis.__pgSend("exit", code); }
};
</script>
<script type="importmap">${JSON.stringify({ imports })}</script>
<script type="module">
import(${JSON.stringify(specifier(entryKey(files)))})
  .then(function (module) {
    if (typeof module.main === "function") module.main();
    globalThis.__pgSend("done", "");
  })
  .catch(function (error) { globalThis.__pgSend("error", error && error.stack ? error.stack : String(error)); });
</script>
</body></html>`;

    const iframe = document.createElement("iframe");
    iframe.setAttribute("sandbox", "allow-scripts");
    iframe.style.display = "none";

    const buffer = outputBuffer(maxChars);
    let settled = false;
    const finish = (result: RunResult | undefined, error?: Error): void => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      window.removeEventListener("message", handler);
      iframe.remove();
      if (error !== undefined) reject(error);
      else resolve(result as RunResult);
    };
    const timer = setTimeout(() => {
      finish(undefined, new Error("PGW0002: program exceeded the run time limit."));
    }, timeoutMs);
    const handler = (event: MessageEvent<RunnerMessage>): void => {
      if (event.source !== iframe.contentWindow) return;
      if (event.origin !== "null" && event.origin !== window.location.origin) return;
      const message = event.data;
      if (message === null || typeof message !== "object" || message["source"] !== "playground-runner") {
        return;
      }
      const type = message["type"];
      const text = String(message["text"] ?? "");
      if (type === "stdout" || type === "stderr" || type === "exit") {
        buffer.append(type, text);
        return;
      }
      if (type === "error") {
        finish(undefined, new Error(text));
        return;
      }
      if (type !== "done") return;
      finish(buffer.result(expected));
    };

    window.addEventListener("message", handler);
    iframe.srcdoc = html;
    document.body.append(iframe);
  });
}

/**
 * Runs a compiled project with a hard timeout.
 *
 * The Worker path is the default in browsers: the parent owns the Worker
 * handle and terminates it on timeout, error, or completion. Message origin
 * is checked with a per-run nonce and the worker's own event target; output is
 * capped incrementally and compared against `expected` as before.
 */
export function runProject(
  files: readonly CompiledFile[],
  expected: string,
  timeoutMs = 10000,
  maxChars = 20000,
): Promise<RunResult> {
  if (files.length === 0) {
    return Promise.reject(new Error("Nothing to run. Compile the project first."));
  }
  const workersAvailable =
    typeof Worker !== "undefined" &&
    typeof Blob !== "undefined" &&
    typeof URL !== "undefined" &&
    typeof URL.createObjectURL === "function";
  return workersAvailable
    ? runProjectInWorker(files, expected, timeoutMs, maxChars)
    : runProjectInIframe(files, expected, timeoutMs, maxChars);
}
