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
  readonly type?: unknown;
  readonly text?: unknown;
}

function specifier(key: string): string {
  return `@playground/${encodeURIComponent(key)}`;
}

function dataUrl(code: string): string {
  return `data:text/javascript,${encodeURIComponent(code)}`;
}

export function runProject(
  files: readonly CompiledFile[],
  expected: string,
  timeoutMs = 10000,
  maxChars = 20000,
): Promise<RunResult> {
  return new Promise<RunResult>((resolve, reject) => {
    if (files.length === 0) {
      reject(new Error("Nothing to run. Compile the project first."));
      return;
    }

    const imports = Object.fromEntries(files.map((file) => [specifier(file.key), dataUrl(file.code)]));
    const entry =
      files.find((file) => file.key.includes("main"))?.key ?? (files[0] as CompiledFile).key;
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
import(${JSON.stringify(specifier(entry))})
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
      if (type === "stdout" || type === "stderr") {
        if (type === "stdout") output = appendCapped(output, text);
        transcript = appendCapped(transcript, `[${type}] ${text}`);
        return;
      }
      if (type === "exit") {
        transcript = appendCapped(transcript, `[exit] ${text}\n`);
        return;
      }
      if (type === "error") {
        finish(undefined, new Error(text));
        return;
      }
      if (type !== "done") return;
      const trimmed = expected.trim();
      const capped = capTranscript(transcript, maxChars);
      finish({
        output,
        transcript: capped.text,
        truncated: truncated || capped.truncated,
        passed: trimmed === "" ? undefined : output.trim() === trimmed,
      });
    };

    window.addEventListener("message", handler);
    iframe.srcdoc = html;
    document.body.append(iframe);
  });
}
