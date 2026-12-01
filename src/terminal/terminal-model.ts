// Pure state and helpers for the integrated terminal panel (no DOM, no Tauri),
// so they can be tested with the Node test runner.

export type TabStatus = "starting" | "running" | "exited" | "error";

export interface TerminalTab {
  /** Frontend key; stable for the life of the tab. */
  key: number;
  /** Backend session id once the shell has started. */
  sessionId: number | null;
  title: string;
  status: TabStatus;
  exitCode: number | null;
  message: string | null;
}

export interface TabsState {
  tabs: TerminalTab[];
  activeKey: number | null;
  nextKey: number;
}

export const initialTabs: TabsState = { tabs: [], activeKey: null, nextKey: 1 };

export const MAX_TABS = 8;

export type TabsAction =
  | { type: "add" }
  | { type: "close"; key: number }
  | { type: "select"; key: number }
  | { type: "started"; key: number; sessionId: number; shell: string }
  | { type: "failed"; key: number; message: string }
  | { type: "exited"; sessionId: number; code: number | null };

/** "/usr/bin/zsh" -> "zsh", "C:\\...\\powershell.exe" -> "powershell". */
export function shellName(path: string): string {
  const base = path.split(/[\\/]/).filter(Boolean).at(-1) ?? path;
  return base.replace(/\.exe$/i, "") || "shell";
}

export function tabsReducer(state: TabsState, action: TabsAction): TabsState {
  switch (action.type) {
    case "add": {
      if (state.tabs.length >= MAX_TABS) return state;
      const tab: TerminalTab = {
        key: state.nextKey,
        sessionId: null,
        title: "shell",
        status: "starting",
        exitCode: null,
        message: null
      };
      return { tabs: [...state.tabs, tab], activeKey: tab.key, nextKey: state.nextKey + 1 };
    }
    case "close": {
      const index = state.tabs.findIndex((tab) => tab.key === action.key);
      if (index === -1) return state;
      const tabs = state.tabs.filter((tab) => tab.key !== action.key);
      let activeKey = state.activeKey;
      if (activeKey === action.key) {
        const neighbour = tabs[Math.min(index, tabs.length - 1)];
        activeKey = neighbour ? neighbour.key : null;
      }
      return { ...state, tabs, activeKey };
    }
    case "select":
      return state.tabs.some((tab) => tab.key === action.key)
        ? { ...state, activeKey: action.key }
        : state;
    case "started":
      return mapTab(state, (tab) => tab.key === action.key, (tab) => ({
        ...tab,
        sessionId: action.sessionId,
        title: shellName(action.shell),
        status: "running"
      }));
    case "failed":
      return mapTab(state, (tab) => tab.key === action.key, (tab) => ({
        ...tab,
        status: "error",
        message: action.message
      }));
    case "exited":
      return mapTab(state, (tab) => tab.sessionId === action.sessionId, (tab) => ({
        ...tab,
        status: "exited",
        exitCode: action.code
      }));
  }
}

function mapTab(
  state: TabsState,
  match: (tab: TerminalTab) => boolean,
  update: (tab: TerminalTab) => TerminalTab
): TabsState {
  let changed = false;
  const tabs = state.tabs.map((tab) => {
    if (!match(tab)) return tab;
    changed = true;
    return update(tab);
  });
  return changed ? { ...state, tabs } : state;
}

/** Ctrl+` toggles the panel on every platform, like VS Code. */
export function isToggleShortcut(event: {
  key: string;
  code?: string;
  ctrlKey: boolean;
  altKey?: boolean;
  metaKey?: boolean;
  shiftKey?: boolean;
}): boolean {
  if (!event.ctrlKey || event.altKey || event.metaKey || event.shiftKey) return false;
  return event.code === "Backquote" || event.key === "`";
}

export const MIN_PANEL_HEIGHT = 140;
export const DEFAULT_PANEL_HEIGHT = 280;

/** Keep the panel between a usable minimum and 70% of the window. */
export function clampPanelHeight(height: number, viewportHeight: number): number {
  const max = Math.max(MIN_PANEL_HEIGHT, Math.floor(viewportHeight * 0.7));
  if (!Number.isFinite(height)) return DEFAULT_PANEL_HEIGHT;
  return Math.round(Math.min(max, Math.max(MIN_PANEL_HEIGHT, height)));
}

export function exitLine(code: number | null): string {
  const detail = code === null ? "" : ` with code ${code}`;
  return `\r\n\x1b[2m[process exited${detail} — press any key to close, or open a new tab]\x1b[0m\r\n`;
}
