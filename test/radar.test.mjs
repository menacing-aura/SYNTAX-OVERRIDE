import assert from "node:assert/strict";
import { test } from "node:test";
import { impactChain, isTest, layoutGraph, projectImpact } from "../src/radar-model.ts";

const file = (path, links = [], symbols = [], findings = []) => ({
  path, symbols, findings, imports: links.map((target, index) => ({ target, request: target, line: index + 4, external: false }))
});

const auth = file("src/auth.ts", [], [{ name: "auth", kind: "function", line: 3 }]);
const user = file("src/user.ts", [auth.path]);
const dashboard = file("src/dashboard.tsx", [user.path], [], [{ kind: "error" }]);
const spec = file("tests/dashboard.test.ts", [dashboard.path, auth.path]);
const index = { files: [dashboard, spec, user, auth] };

test("Radar chooses the named project file and follows reverse dependency paths", () => {
  const impact = projectImpact(index, "Replace this auth system");
  assert.equal(impact[0].file.path, auth.path);
  assert.equal(impact[0].line, 3);
  assert.equal(impact.find(item => item.file === user)?.line, 4);
  assert.deepEqual(impactChain(impact), ["auth.ts", "user.ts", "dashboard.tsx"]);
  assert(isTest(spec.path));
  assert(!isTest(user.path));
});

test("Radar handles cycles and shows import, error, and focus nodes", () => {
  const cycle = file("src/auth.ts", [dashboard.path]);
  const layout = layoutGraph(index, projectImpact(index, "", dashboard.path));
  assert(layout.nodes.some(node => node.file === user && node.inbound));
  assert(layout.nodes.some(node => node.file === dashboard && node.tone === "error"));
  const impact = projectImpact({ files: [cycle, user, dashboard, spec] }, "auth");
  assert.equal(new Set(impact.map(item => item.file.path)).size, 4);
  assert.equal(impact.length, 4);
});

test("A four-step impact chain fits the desktop graph pane", () => {
  const last = file(spec.path, [dashboard.path]);
  const chain = { files: [auth, user, dashboard, last] };
  const impact = projectImpact(chain, "auth");
  const layout = layoutGraph(chain, impact);
  assert.deepEqual(impactChain(impact), ["auth.ts", "user.ts", "dashboard.tsx", "dashboard.test.ts"]);
  assert(layout.width <= 600);
});
