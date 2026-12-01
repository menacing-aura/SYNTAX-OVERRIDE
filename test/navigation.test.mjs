import assert from "node:assert/strict";
import test from "node:test";
import { matchFiles } from "../src/navigation-model.ts";

test("Quick Open ranks filename matches above directory matches", () => {
  const files = ["editor/theme.css", "src/editor.ts", "src/TextEditor.tsx"];
  assert.deepEqual(matchFiles(files, "EDITOR"), ["src/editor.ts", "src/TextEditor.tsx", "editor/theme.css"]);
  assert.deepEqual(matchFiles(files, "editor src"), ["src/editor.ts", "src/TextEditor.tsx"]);
  assert.deepEqual(matchFiles(files, "missing"), []);
});
