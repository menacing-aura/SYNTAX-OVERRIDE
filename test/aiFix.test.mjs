import assert from "node:assert/strict";
import { test } from "node:test";
import {
  AI_FIX_ENDPOINT,
  AI_FIX_MAX_CODE,
  parseAiFixResponse,
  requestAiFix,
  stripCodeFences,
  validateAiFixRequest
} from "../src/aiFix.ts";
import { buildHunks, composeSelection } from "../src/hunks.ts";

const buggy = "function sum(nums) {\n  let total = 0;\n  for (let i = 0; i < nums.length - 1; i++) {\n    total -= nums[i];\n  }\n  return total;\n}\n";
const fixed = buggy.replace("nums.length - 1", "nums.length").replace("total -= ", "total += ");
const base = { instruction: "Fix the sum", filename: "sum.js", language: "javascript", code: buggy };

function jsonResponse(status, body, headers = {}) {
  return new Response(JSON.stringify(body), { status, headers: { "Content-Type": "application/json", ...headers } });
}

test("sends one POST with the file to the configured endpoint and returns the fixed code", async () => {
  const calls = [];
  const fetchImpl = async (url, init) => {
    calls.push({ url, init });
    return jsonResponse(200, { ok: true, code: fixed, model: "gemma-4 (Cloudflare backup)" });
  };
  const result = await requestAiFix({ ...base, instruction: "  Fix the sum  " }, { fetchImpl });
  assert.deepEqual(result, { ok: true, code: fixed, model: "gemma-4 (Cloudflare backup)" });
  assert.equal(calls.length, 1);
  assert.equal(calls[0].url, AI_FIX_ENDPOINT);
  assert.equal(calls[0].init.method, "POST");
  assert.equal(calls[0].init.headers["Content-Type"], "application/json");
  assert.deepEqual(JSON.parse(calls[0].init.body), { ...base, instruction: "Fix the sum" });
  assert.ok(!("Authorization" in calls[0].init.headers), "no API key is sent");
});

test("the endpoint is a single https constant", () => {
  assert.match(AI_FIX_ENDPOINT, /^https:\/\/[^/]+\/api\/code-fix$/);
});

test("the returned code feeds the Hunk Picker: keep all gives the fix, keep none gives the original", async () => {
  const result = await requestAiFix(base, { fetchImpl: async () => jsonResponse(200, { ok: true, code: fixed, model: "m" }) });
  assert.equal(result.ok, true);
  const hunks = buildHunks(buggy, result.code);
  assert.ok(hunks.length >= 1);
  assert.equal(composeSelection(buggy, hunks, new Set(hunks.map((h) => h.id))), fixed);
  assert.equal(composeSelection(buggy, hunks, new Set()), buggy);
});

test("strips a Markdown fence and keeps the original's final newline", () => {
  assert.equal(stripCodeFences("```js\nconst a = 1;\n```", "const a = 0;\n"), "const a = 1;\n");
  assert.equal(stripCodeFences("const a = 1;\n", "const a = 0;"), "const a = 1;");
  assert.equal(stripCodeFences("plain", "x\n"), "plain\n");
  const viaResponse = parseAiFixResponse(200, { ok: true, code: "```ts\nlet x = 2;\n```\n", model: "m" }, "let x = 1;\n");
  assert.deepEqual(viaResponse, { ok: true, code: "let x = 2;\n", model: "m" });
});

test("rate limit shows the server message and Retry-After", async () => {
  const fetchImpl = async () =>
    jsonResponse(429, { ok: false, error: "rate_limited", message: "AI Fix limit reached (20 requests per hour). Try again in 12 min." }, { "Retry-After": "700" });
  const result = await requestAiFix(base, { fetchImpl });
  assert.equal(result.ok, false);
  assert.equal(result.kind, "rate_limited");
  assert.equal(result.retryAfter, 700);
  assert.match(result.message, /20 requests per hour/);
  const noBody = parseAiFixResponse(429, null, "", "120");
  assert.equal(noBody.message, "AI Fix limit reached. Try again in 2 min.");
});

test("maps server errors to clear kinds", () => {
  assert.equal(parseAiFixResponse(413, { message: "too big" }, "").kind, "too_large");
  assert.equal(parseAiFixResponse(400, { message: "bad" }, "").message, "bad");
  assert.equal(parseAiFixResponse(503, {}, "").kind, "busy");
  assert.equal(parseAiFixResponse(504, {}, "").kind, "timeout");
  assert.deepEqual(parseAiFixResponse(500, null, ""), { ok: false, kind: "server", message: "AI Fix failed (HTTP 500). Try again." });
  assert.equal(parseAiFixResponse(200, { ok: true }, "").kind, "invalid_response");
  assert.equal(parseAiFixResponse(200, { ok: true, code: "   ", model: "m" }, "").kind, "invalid_response");
  assert.equal(parseAiFixResponse(200, "<html>", "").kind, "invalid_response");
});

test("non-JSON body and network failures never throw", async () => {
  const html = await requestAiFix(base, { fetchImpl: async () => new Response("<html>oops</html>", { status: 502 }) });
  assert.deepEqual(html, { ok: false, kind: "server", message: "AI Fix failed (HTTP 502). Try again." });
  const offline = await requestAiFix(base, { fetchImpl: async () => { throw new TypeError("Failed to fetch"); } });
  assert.equal(offline.kind, "network");
});

test("times out and can be cancelled", async () => {
  const hang = (url, init) =>
    new Promise((_, reject) => init.signal.addEventListener("abort", () => reject(new DOMException("aborted", "AbortError"))));
  const timedOut = await requestAiFix(base, { fetchImpl: hang, timeoutMs: 20 });
  assert.equal(timedOut.kind, "timeout");
  const controller = new AbortController();
  const pending = requestAiFix(base, { fetchImpl: hang, signal: controller.signal, timeoutMs: 5000 });
  controller.abort();
  assert.equal((await pending).kind, "aborted");
});

test("validates input before sending anything", async () => {
  let called = false;
  const fetchImpl = async () => { called = true; return jsonResponse(200, {}); };
  assert.equal((await requestAiFix({ ...base, instruction: "  " }, { fetchImpl })).kind, "invalid_input");
  assert.equal((await requestAiFix({ ...base, code: "x".repeat(AI_FIX_MAX_CODE + 1) }, { fetchImpl })).kind, "invalid_input");
  assert.equal((await requestAiFix({ ...base, instruction: "y".repeat(2001) }, { fetchImpl })).kind, "invalid_input");
  assert.equal(called, false);
  assert.equal(validateAiFixRequest(base), null);
});
