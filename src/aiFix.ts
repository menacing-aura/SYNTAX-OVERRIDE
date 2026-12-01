// AI Fix: sends the current file to Spexcon Code Assist and returns the full revised file.
// The result is never applied directly; it opens as a proposal in the diff + Hunk Picker.
// No API keys and no telemetry: the only request is the one the user starts.

/** Where AI Fix sends the file. Change this one constant to point at another backend. */
export const AI_FIX_ENDPOINT = "https://spexcon.conake.com/api/code-fix";

export const AI_FIX_LABEL = "Spexcon Code Assist · Gemma 4 backup";
export const AI_FIX_MAX_CODE = 24_000;
export const AI_FIX_MAX_INSTRUCTION = 2_000;
export const AI_FIX_TIMEOUT_MS = 100_000;

export type AiFixRequest = {
  instruction: string;
  filename: string;
  language: string;
  code: string;
};

export type AiFixErrorKind =
  | "invalid_input"
  | "rate_limited"
  | "too_large"
  | "bad_request"
  | "busy"
  | "timeout"
  | "server"
  | "network"
  | "invalid_response"
  | "aborted";

export type AiFixResult =
  | { ok: true; code: string; model: string }
  | { ok: false; kind: AiFixErrorKind; message: string; retryAfter?: number };

type FetchLike = (input: string, init: RequestInit) => Promise<Response>;

export type AiFixOptions = {
  endpoint?: string;
  fetchImpl?: FetchLike;
  signal?: AbortSignal;
  timeoutMs?: number;
};

/** Returns a user-facing problem with the request, or null when it can be sent. */
export function validateAiFixRequest(request: AiFixRequest): string | null {
  const instruction = request.instruction.trim();
  if (!instruction) return "Describe what AI Fix should change.";
  if (instruction.length > AI_FIX_MAX_INSTRUCTION) {
    return `Keep the instruction under ${AI_FIX_MAX_INSTRUCTION.toLocaleString("en-US")} characters.`;
  }
  if (!request.code.trim()) return "The file is empty, so there is nothing to fix.";
  if (request.code.length > AI_FIX_MAX_CODE) {
    return `This file is too large for AI Fix (max ${AI_FIX_MAX_CODE.toLocaleString("en-US")} characters).`;
  }
  return null;
}

/** Removes a Markdown fence the model may wrap around the file, keeping the original's final newline. */
export function stripCodeFences(text: string, original: string): string {
  let output = text;
  const fenced = output.match(/^\s*```[^\n`]*\n([\s\S]*?)\n?```\s*$/);
  if (fenced) output = fenced[1];
  if (original.endsWith("\n") && !output.endsWith("\n")) output += "\n";
  if (!original.endsWith("\n") && output.endsWith("\n")) output = output.replace(/\r?\n+$/, "");
  return output;
}

function minutes(seconds: number): string {
  const value = Math.max(1, Math.ceil(seconds / 60));
  return `${value} min`;
}

/** Turns an HTTP status and parsed JSON body from the endpoint into a result. */
export function parseAiFixResponse(
  status: number,
  body: unknown,
  original: string,
  retryAfterHeader: string | null = null
): AiFixResult {
  const data = body && typeof body === "object" ? (body as Record<string, unknown>) : null;
  const serverMessage = data && typeof data.message === "string" ? data.message : null;

  if (status >= 200 && status < 300) {
    if (data && data.ok === true && typeof data.code === "string") {
      const code = stripCodeFences(data.code, original);
      if (!code.trim()) {
        return { ok: false, kind: "invalid_response", message: "AI Fix returned an empty file. Try again." };
      }
      const model = typeof data.model === "string" ? data.model : "unknown";
      return { ok: true, code, model };
    }
    return { ok: false, kind: "invalid_response", message: "AI Fix sent back something unexpected. Try again." };
  }

  if (status === 429) {
    const parsed = Number.parseInt(retryAfterHeader ?? "", 10);
    const retryAfter = Number.isFinite(parsed) && parsed > 0 ? parsed : undefined;
    return {
      ok: false,
      kind: "rate_limited",
      retryAfter,
      message:
        serverMessage ??
        (retryAfter
          ? `AI Fix limit reached. Try again in ${minutes(retryAfter)}.`
          : "AI Fix limit reached. Try again later.")
    };
  }
  if (status === 413) {
    return { ok: false, kind: "too_large", message: serverMessage ?? "This file is too large for AI Fix." };
  }
  if (status === 400 || status === 403 || status === 405) {
    return { ok: false, kind: "bad_request", message: serverMessage ?? "AI Fix could not read that request." };
  }
  if (status === 503) {
    return { ok: false, kind: "busy", message: serverMessage ?? "AI Fix is busy right now. Try again shortly." };
  }
  if (status === 504) {
    return { ok: false, kind: "timeout", message: serverMessage ?? "AI Fix took too long. Try a narrower instruction." };
  }
  return { ok: false, kind: "server", message: serverMessage ?? `AI Fix failed (HTTP ${status}). Try again.` };
}

/** Sends the file to the endpoint. Never throws: every failure comes back as { ok: false }. */
export async function requestAiFix(request: AiFixRequest, options: AiFixOptions = {}): Promise<AiFixResult> {
  const problem = validateAiFixRequest(request);
  if (problem) return { ok: false, kind: "invalid_input", message: problem };

  const fetchImpl: FetchLike = options.fetchImpl ?? ((input, init) => fetch(input, init));
  const controller = new AbortController();
  let timedOut = false;
  const onAbort = () => controller.abort();
  if (options.signal?.aborted) controller.abort();
  options.signal?.addEventListener("abort", onAbort, { once: true });
  const timer = setTimeout(() => {
    timedOut = true;
    controller.abort();
  }, options.timeoutMs ?? AI_FIX_TIMEOUT_MS);

  try {
    const response = await fetchImpl(options.endpoint ?? AI_FIX_ENDPOINT, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        instruction: request.instruction.trim(),
        filename: request.filename,
        language: request.language,
        code: request.code
      }),
      signal: controller.signal
    });
    let body: unknown = null;
    try {
      body = await response.json();
    } catch {
      body = null;
    }
    return parseAiFixResponse(response.status, body, request.code, response.headers.get("Retry-After"));
  } catch {
    if (timedOut) {
      return { ok: false, kind: "timeout", message: "AI Fix took too long. Try a narrower instruction." };
    }
    if (controller.signal.aborted) return { ok: false, kind: "aborted", message: "AI Fix was cancelled." };
    return { ok: false, kind: "network", message: "Could not reach Spexcon Code Assist. Check your connection." };
  } finally {
    clearTimeout(timer);
    options.signal?.removeEventListener("abort", onAbort);
  }
}
