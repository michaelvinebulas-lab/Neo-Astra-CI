// Browser-like harness for PV-05: supplies browser globals (Blob, URL, Worker)
// backed by node:worker_threads, then runs the generated module. It records a
// WORKERS=n marker so the proof can observe real Worker construction.
import { Worker as NodeWorker } from "node:worker_threads";

let workerCount = 0;
let workerOutputCount = 0;
globalThis.Blob = class extends Blob {
  constructor(parts, options) {
    super(parts, options);
    globalThis.__astraWorkerSource = parts.join("");
  }
};
URL.createObjectURL = () => "blob:astra-worker";
globalThis.Worker = class {
  constructor() {
    workerCount += 1;
    const prefix =
      'const { parentPort } = require("node:worker_threads");\n' +
      "const postMessage = (message) => parentPort.postMessage(message);\n";
    this._worker = new NodeWorker(prefix + globalThis.__astraWorkerSource, { eval: true });
    this.onmessage = null;
    this._worker.on("message", (message) => {
      if (message?.__astra === "stdout") workerOutputCount += 1;
      if (this.onmessage) this.onmessage({ data: message });
    });
  }
  terminate() {
    this._worker.terminate();
  }
};

const { main } = await import("./src/main.js");
main();
const workers = globalThis.__astraWorkers || [];
await Promise.all(workers.map((entry) => entry.done));
process.stdout.write(`WORKERS=${workerCount}\nWORKER_OUTPUT=${workerOutputCount}\n`);
