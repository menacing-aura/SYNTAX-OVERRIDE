export type RunStatus = "idle" | "running" | "exited" | "failed" | "stopped";
export type Device = "desktop" | "tablet" | "mobile";
export type Shortcut = "run" | "restart" | "preview" | "stop";

export interface LogLine {
  seq: number;
  stream: "stdout" | "stderr" | "system" | "error";
  text: string;
}

export interface RunSnapshot {
  runId: number;
  workspaceId: number | null;
  status: RunStatus;
  kind: string | null;
  command: string | null;
  pid: number | null;
  port: number | null;
  previewUrl: string | null;
  failure: string | null;
  suggestedFile: string | null;
  logRevision: number;
  logs: LogLine[];
}

export const idleRun: RunSnapshot = {
  runId: 0, workspaceId: null, status: "idle", kind: null, command: null, pid: null,
  port: null, previewUrl: null, failure: null, suggestedFile: null, logRevision: 0, logs: []
};

export const devices: Record<Device, { label: string; width: number | null }> = {
  desktop: { label: "Desktop", width: null },
  tablet: { label: "Tablet", width: 768 },
  mobile: { label: "Mobile", width: 390 }
};

export function previewSource(run: RunSnapshot): string | null {
  if (run.status !== "running" || !run.previewUrl) return null;
  try {
    const address = new URL(run.previewUrl);
    if (!["http:", "https:"].includes(address.protocol) ||
        !["127.0.0.1", "[::1]"].includes(address.hostname) ||
        !address.port || address.username || address.password) return null;
    return address.href;
  } catch {
    return null;
  }
}

export function sameRun(before: RunSnapshot, after: RunSnapshot): boolean {
  return before.runId === after.runId && before.status === after.status &&
    before.port === after.port && before.previewUrl === after.previewUrl &&
    before.failure === after.failure && before.logRevision === after.logRevision &&
    before.logs.at(-1)?.seq === after.logs.at(-1)?.seq;
}

export function shortcut(event: Pick<KeyboardEvent, "ctrlKey" | "shiftKey" | "altKey" | "metaKey" | "key" | "repeat">): Shortcut | null {
  if (!event.ctrlKey || event.altKey || event.metaKey || event.repeat) return null;
  if (event.key === "Enter") return event.shiftKey ? "restart" : "run";
  if (!event.shiftKey) return null;
  return ({ p: "preview", x: "stop" } as const)[event.key.toLowerCase() as "p" | "x"] ?? null;
}

export function message(error: unknown) {
  return error instanceof Error ? error.message : String(error);
}
