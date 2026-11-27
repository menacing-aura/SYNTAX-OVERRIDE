import { test } from "node:test";
import assert from "node:assert/strict";
import { devices, idleRun, previewSource, sameRun, shortcut } from "../src/run-model.ts";

test("preview only uses the active run and its loopback address", () => {
  const running = { ...idleRun, runId: 1, status: "running", previewUrl: "http://127.0.0.1:3000/" };
  assert.equal(previewSource(running), "http://127.0.0.1:3000/");
  assert.equal(previewSource({ ...running, previewUrl: "http://[::1]:8000/" }), "http://[::1]:8000/");
  for (const status of ["idle", "failed", "stopped", "exited"]) assert.equal(previewSource({ ...running, status }), null);
  for (const url of ["https://example.test:3000", "http://user@127.0.0.1:3000", "file:///tmp/index.html", "http://127.0.0.1"]) {
    assert.equal(previewSource({ ...running, previewUrl: url }), null);
  }
  assert.equal(devices.desktop.width, null);
  assert.equal(devices.tablet.width, 768);
  assert.equal(devices.mobile.width, 390);
});

test("run updates track restart, log clearing, and ready preview state", () => {
  assert(sameRun(idleRun, { ...idleRun }));
  assert(!sameRun(idleRun, { ...idleRun, runId: 1 }));
  assert(!sameRun(idleRun, { ...idleRun, logRevision: 1 }));
  assert(!sameRun(idleRun, { ...idleRun, port: 5173, previewUrl: "http://127.0.0.1:5173/" }));
});

test("Ctrl shortcuts dispatch the requested project actions", () => {
  const ctrl = { ctrlKey: true, shiftKey: false, altKey: false, metaKey: false, repeat: false };
  assert.equal(shortcut({ ...ctrl, key: "Enter" }), "run");
  assert.equal(shortcut({ ...ctrl, key: "Enter", shiftKey: true }), "restart");
  assert.equal(shortcut({ ...ctrl, key: "P", shiftKey: true }), "preview");
  assert.equal(shortcut({ ...ctrl, key: "X", shiftKey: true }), "stop");
  assert.equal(shortcut({ ...ctrl, key: "X", shiftKey: true, repeat: true }), null);
});
