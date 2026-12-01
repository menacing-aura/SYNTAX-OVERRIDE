import { invoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export interface SpawnedTerminal {
  id: number;
  shell: string;
  cwd: string | null;
}

export interface OutputEvent {
  id: number;
  data: string;
}

export interface ExitEvent {
  id: number;
  code: number | null;
}

type Unlisten = () => void;

/** What the panel needs from whatever runs the shell. */
export interface TerminalBackend {
  kind: "desktop" | "mock";
  spawn(options: { cols: number; rows: number; cwd?: string | null }): Promise<SpawnedTerminal>;
  write(id: number, data: string): Promise<void>;
  resize(id: number, cols: number, rows: number): Promise<void>;
  kill(id: number): Promise<void>;
  onOutput(handler: (event: OutputEvent) => void): Promise<Unlisten>;
  onExit(handler: (event: ExitEvent) => void): Promise<Unlisten>;
}

/** Talks to the Rust PTY commands in src-tauri/src/terminal.rs. */
export const desktopBackend: TerminalBackend = {
  kind: "desktop",
  spawn: ({ cols, rows, cwd }) =>
    invoke<SpawnedTerminal>("terminal_spawn", { cols, rows, cwd: cwd ?? null }),
  write: (id, data) => invoke("terminal_write", { id, data }),
  resize: (id, cols, rows) => invoke("terminal_resize", { id, cols, rows }),
  kill: (id) => invoke("terminal_kill", { id }),
  onOutput: (handler) =>
    listen<OutputEvent>("terminal://output", (event) => handler(event.payload)),
  onExit: (handler) => listen<ExitEvent>("terminal://exit", (event) => handler(event.payload))
};

/**
 * The desktop backend inside Tauri; in a browser, the mock only when it is
 * explicitly requested in a dev build (`?mockTerminal`), otherwise null.
 */
export async function pickBackend(): Promise<TerminalBackend | null> {
  if (isTauri()) return desktopBackend;
  if (import.meta.env.DEV && new URLSearchParams(window.location.search).has("mockTerminal")) {
    const { mockBackend } = await import("./mock-backend");
    return mockBackend;
  }
  return null;
}
