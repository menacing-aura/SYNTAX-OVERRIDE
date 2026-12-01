import assert from "node:assert/strict";
import { test } from "node:test";
import {
  DEFAULT_PANEL_HEIGHT,
  MAX_TABS,
  MIN_PANEL_HEIGHT,
  clampPanelHeight,
  exitLine,
  initialTabs,
  isToggleShortcut,
  shellName,
  tabsReducer
} from "../src/terminal/terminal-model.ts";

const run = (actions, state = initialTabs) => actions.reduce(tabsReducer, state);

test("adding tabs activates the newest one", () => {
  const state = run([{ type: "add" }, { type: "add" }]);
  assert.equal(state.tabs.length, 2);
  assert.equal(state.activeKey, 2);
  assert.equal(state.tabs[0].status, "starting");
});

test("tab count is capped", () => {
  const state = run(Array.from({ length: MAX_TABS + 3 }, () => ({ type: "add" })));
  assert.equal(state.tabs.length, MAX_TABS);
});

test("closing the active tab activates its neighbour, closing the last empties", () => {
  let state = run([{ type: "add" }, { type: "add" }, { type: "add" }, { type: "select", key: 2 }]);
  state = tabsReducer(state, { type: "close", key: 2 });
  assert.deepEqual(state.tabs.map((t) => t.key), [1, 3]);
  assert.equal(state.activeKey, 3);
  state = run([{ type: "close", key: 3 }], state);
  assert.equal(state.activeKey, 1);
  state = run([{ type: "close", key: 1 }], state);
  assert.equal(state.activeKey, null);
  assert.equal(state.tabs.length, 0);
});

test("closing an inactive tab keeps the active one", () => {
  const state = run([{ type: "add" }, { type: "add" }, { type: "close", key: 1 }]);
  assert.equal(state.activeKey, 2);
});

test("started, exited and failed update the right tab", () => {
  let state = run([
    { type: "add" },
    { type: "add" },
    { type: "started", key: 1, sessionId: 41, shell: "/usr/bin/zsh" },
    { type: "started", key: 2, sessionId: 42, shell: "C:\\Windows\\System32\\WindowsPowerShell\\v1.0\\powershell.exe" }
  ]);
  assert.deepEqual(state.tabs.map((t) => [t.title, t.status]), [
    ["zsh", "running"],
    ["powershell", "running"]
  ]);
  state = tabsReducer(state, { type: "exited", sessionId: 42, code: 130 });
  assert.equal(state.tabs[1].status, "exited");
  assert.equal(state.tabs[1].exitCode, 130);
  assert.equal(state.tabs[0].status, "running");
  state = run([{ type: "add" }, { type: "failed", key: 3, message: "no pty" }], state);
  assert.equal(state.tabs[2].status, "error");
  assert.equal(state.tabs[2].message, "no pty");
});

test("unknown keys and sessions leave state untouched", () => {
  const state = run([{ type: "add" }]);
  assert.equal(tabsReducer(state, { type: "select", key: 99 }), state);
  assert.equal(tabsReducer(state, { type: "close", key: 99 }), state);
  assert.equal(tabsReducer(state, { type: "exited", sessionId: 7, code: 0 }), state);
});

test("shellName", () => {
  assert.equal(shellName("/bin/bash"), "bash");
  assert.equal(shellName("C:\\Windows\\system32\\cmd.exe"), "cmd");
  assert.equal(shellName("fish"), "fish");
});

test("Ctrl+` toggles, other chords do not", () => {
  assert.equal(isToggleShortcut({ key: "`", code: "Backquote", ctrlKey: true }), true);
  // Non-US layouts report a different key but the same physical code.
  assert.equal(isToggleShortcut({ key: "^", code: "Backquote", ctrlKey: true }), true);
  assert.equal(isToggleShortcut({ key: "`", code: "Backquote", ctrlKey: false }), false);
  assert.equal(isToggleShortcut({ key: "`", code: "Backquote", ctrlKey: true, shiftKey: true }), false);
  assert.equal(isToggleShortcut({ key: "`", code: "Backquote", ctrlKey: true, metaKey: true }), false);
  assert.equal(isToggleShortcut({ key: "c", code: "KeyC", ctrlKey: true }), false);
});

test("panel height is clamped to the window", () => {
  assert.equal(clampPanelHeight(10, 800), MIN_PANEL_HEIGHT);
  assert.equal(clampPanelHeight(5000, 800), 560);
  assert.equal(clampPanelHeight(300.4, 800), 300);
  assert.equal(clampPanelHeight(Number.NaN, 800), DEFAULT_PANEL_HEIGHT);
  assert.equal(clampPanelHeight(300, 100), MIN_PANEL_HEIGHT);
});

test("exit line mentions the code when there is one", () => {
  assert.match(exitLine(2), /code 2/);
  assert.doesNotMatch(exitLine(null), /code/);
});
