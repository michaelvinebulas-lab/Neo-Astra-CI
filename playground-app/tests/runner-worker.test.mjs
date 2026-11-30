import assert from "node:assert/strict";
import test from "node:test";

import { runProject } from "../dist/runner.js";

class FakeWorker {
  static instances = [];

  constructor(url, options) {
    this.url = url;
    this.options = options;
    this.onmessage = null;
    this.onerror = null;
    this.terminated = false;
    this.bootstrap = undefined;
    FakeWorker.instances.push(this);
  }

  postMessage(data) {
    this.bootstrap = data;
  }

  terminate() {
    this.terminated = true;
  }

  emit(message) {
    this.onmessage?.({ target: this, data: message });
  }
}

const previousWorker = globalThis.Worker;
test.before(() => {
  globalThis.Worker = FakeWorker;
});
test.after(() => {
  if (previousWorker === undefined) delete globalThis.Worker;
  else globalThis.Worker = previousWorker;
});

function files() {
  return [{ key: "src/main.ns", path: "src/main.ns", code: "export function main() {}" }];
}

function lastWorker() {
  return FakeWorker.instances[FakeWorker.instances.length - 1];
}

test("worker path is used with a module worker and a nonced bootstrap", async () => {
  FakeWorker.instances.length = 0;
  const pending = runProject(files(), "hello", 1000, 200);
  const worker = lastWorker();
  assert.ok(worker);
  assert.equal(worker.options.type, "module");
  assert.equal(worker.bootstrap.source, "playground-bootstrap");
  assert.equal(typeof worker.bootstrap.nonce, "string");
  assert.equal(worker.bootstrap.entry, "@playground/src%2Fmain.ns");

  worker.emit({ source: "playground-runner", nonce: "wrong", type: "done", text: "" });
  worker.emit({
    source: "playground-runner",
    nonce: worker.bootstrap.nonce,
    type: "stdout",
    text: "hello",
  });
  worker.emit({
    source: "playground-runner",
    nonce: worker.bootstrap.nonce,
    type: "done",
    text: "",
  });
  const result = await pending;
  assert.equal(result.output, "hello");
  assert.equal(result.passed, true);
  assert.equal(worker.terminated, true);
});

test("timeout terminates the worker even when it never replies", async () => {
  FakeWorker.instances.length = 0;
  const pending = runProject(files(), "", 5, 200);
  await assert.rejects(pending, /PGW0002/);
  assert.equal(lastWorker().terminated, true);
});

test("error messages reject the run and terminate the worker", async () => {
  FakeWorker.instances.length = 0;
  const pending = runProject(files(), "", 1000, 200);
  const worker = lastWorker();
  worker.emit({
    source: "playground-runner",
    nonce: worker.bootstrap.nonce,
    type: "error",
    text: "boom",
  });
  await assert.rejects(pending, /boom/);
  assert.equal(worker.terminated, true);
});

test("empty projects reject without creating a worker", async () => {
  FakeWorker.instances.length = 0;
  await assert.rejects(runProject([], ""), /Nothing to run/);
  assert.equal(FakeWorker.instances.length, 0);
});
