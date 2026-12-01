import assert from "node:assert/strict";
import { test } from "node:test";
import { buildHunks, composedLine, composeSelection, diffLines } from "../src/hunks.ts";
import { starterCode } from "../src/demo.ts";
import { runDemoOverride } from "../src/transform.ts";

const all = (hunks) => new Set(hunks.map((hunk) => hunk.id));

test("keeping every hunk reproduces the proposal and keeping none reproduces the original", () => {
  const proposal = runDemoOverride(starterCode, "Remove console logs, prefer const, add explicit return types");
  const hunks = buildHunks(starterCode, proposal);
  assert.ok(hunks.length >= 2);
  assert.equal(composeSelection(starterCode, hunks, all(hunks)), proposal);
  assert.equal(composeSelection(starterCode, hunks, new Set()), starterCode);
});

test("a skipped hunk keeps its original lines while kept hunks apply", () => {
  const original = ["a", "log(1)", "b", "c", "log(2)", "d"].join("\n");
  const proposal = ["a", "b", "c", "d"].join("\n");
  const hunks = buildHunks(original, proposal);
  assert.equal(hunks.length, 2);
  assert.deepEqual(hunks.map((hunk) => hunk.originalStart), [2, 5]);
  assert.equal(composeSelection(original, hunks, new Set([0])), ["a", "b", "c", "log(2)", "d"].join("\n"));
  assert.equal(composeSelection(original, hunks, new Set([1])), ["a", "log(1)", "b", "c", "d"].join("\n"));
});

test("pure insertions, replacements, and edits at the edges compose correctly", () => {
  const original = "first\nmiddle\nlast";
  const proposal = "header\nfirst\nMIDDLE\nlast\nfooter";
  const hunks = buildHunks(original, proposal);
  assert.equal(hunks.length, 3);
  assert.deepEqual(hunks[0].added, ["header"]);
  assert.deepEqual(hunks[1].removed, ["middle"]);
  assert.deepEqual(hunks[1].added, ["MIDDLE"]);
  assert.deepEqual(hunks[2].added, ["footer"]);
  for (let mask = 0; mask < 8; mask++) {
    const keep = new Set([0, 1, 2].filter((id) => mask & (1 << id)));
    const result = composeSelection(original, hunks, keep).split("\n");
    assert.equal(result.includes("header"), keep.has(0));
    assert.equal(result.includes("MIDDLE"), keep.has(1));
    assert.equal(result.includes("middle"), !keep.has(1));
    assert.equal(result.includes("footer"), keep.has(2));
  }
});

test("identical text has no hunks and every diff line is accounted for", () => {
  assert.deepEqual(buildHunks(starterCode, starterCode), []);
  const ops = diffLines(["x", "y", "z"], ["y", "z", "w"]);
  assert.deepEqual(ops.filter((op) => op.kind !== "add").map((op) => op.line), ["x", "y", "z"]);
  assert.deepEqual(ops.filter((op) => op.kind !== "remove").map((op) => op.line), ["y", "z", "w"]);
});

test("composedLine follows earlier kept hunks that change the line count", () => {
  const original = ["a", "drop1", "drop2", "b", "c", "old", "d"].join("\n");
  const proposal = ["a", "b", "c", "new", "d"].join("\n");
  const hunks = buildHunks(original, proposal);
  assert.equal(composedLine(hunks, new Set([0, 1]), 1), 4);
  assert.equal(composedLine(hunks, new Set([1]), 1), 6);
});

test("adjacent edits split into separately reviewable hunks", () => {
  const proposal = runDemoOverride(starterCode, "Remove console logs, prefer const, add explicit return types");
  const hunks = buildHunks(starterCode, proposal);
  assert.equal(hunks.length, 4);
  assert.deepEqual(hunks.map((hunk) => hunk.originalStart), [6, 7, 8, 13]);
  // Keep only the const rewrite: the return type and the console line stay as they were.
  const onlyConst = composeSelection(starterCode, hunks, new Set([2])).split("\n");
  assert.ok(onlyConst.includes("function formatUser(user: User) {"));
  assert.ok(onlyConst.includes('  console.log("Formatting", user.name);'));
  assert.ok(onlyConst.includes('  const label = user.name + " · " + user.role;'));
});

test("random edits round-trip for keep-all and keep-none", () => {
  let seed = 7;
  const rand = (n) => (seed = (seed * 1103515245 + 12345) % 2147483648) % n;
  const words = ["alpha", "beta", "gamma", "delta", "let x = 1;", "const x = 1;", "", "}", "return x;"];
  for (let round = 0; round < 300; round++) {
    const original = Array.from({ length: rand(12) }, () => words[rand(words.length)]);
    const proposal = original.flatMap((line) => {
      const roll = rand(6);
      if (roll === 0) return [];
      if (roll === 1) return [line + " // edited"];
      if (roll === 2) return [line, words[rand(words.length)]];
      return [line];
    });
    const a = original.join("\n");
    const b = proposal.join("\n");
    const hunks = buildHunks(a, b);
    assert.equal(composeSelection(a, hunks, all(hunks)), b);
    assert.equal(composeSelection(a, hunks, new Set()), a);
    for (let k = 1; k < hunks.length; k++) assert.ok(hunks[k].originalStart >= hunks[k - 1].originalStart + hunks[k - 1].removed.length);
  }
});
