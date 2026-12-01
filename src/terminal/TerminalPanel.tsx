import { useEffect, useReducer, useRef, useState, type PointerEvent as ReactPointerEvent } from "react";
import { Terminal, type ITheme } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import "@xterm/xterm/css/xterm.css";
import "./terminal.css";
import { pickBackend, type OutputEvent, type TerminalBackend } from "./backend";
import {
  MAX_TABS,
  clampPanelHeight,
  exitLine,
  initialTabs,
  isToggleShortcut,
  tabsReducer,
  type TabsAction,
  type TerminalTab
} from "./terminal-model";

const theme: ITheme = {
  background: "#090c12",
  foreground: "#d9dfea",
  cursor: "#7c8fff",
  cursorAccent: "#090c12",
  selectionBackground: "rgba(117, 140, 255, 0.32)",
  black: "#1b202a",
  red: "#ff6b7d",
  green: "#65d69b",
  yellow: "#f2c66d",
  blue: "#758cff",
  magenta: "#c08bff",
  cyan: "#5fd3e6",
  white: "#cbd2dd",
  brightBlack: "#586173",
  brightRed: "#ff8a98",
  brightGreen: "#86e3b2",
  brightYellow: "#f7d791",
  brightBlue: "#a8b4ff",
  brightMagenta: "#d4adff",
  brightCyan: "#8fe3f0",
  brightWhite: "#f2f5fa"
};

interface TerminalPanelProps {
  open: boolean;
  height: number;
  onHeightChange: (height: number) => void;
  onHide: () => void;
  /** Folder the shell starts in; the backend falls back to the home folder. */
  cwd?: string | null;
}

export default function TerminalPanel({ open, height, onHeightChange, onHide, cwd }: TerminalPanelProps) {
  const [backend, setBackend] = useState<TerminalBackend | null | undefined>(undefined);
  const [state, dispatch] = useReducer(tabsReducer, initialTabs);

  useEffect(() => {
    let alive = true;
    pickBackend()
      .then((picked) => alive && setBackend(picked))
      .catch(() => alive && setBackend(null));
    return () => {
      alive = false;
    };
  }, []);

  // First time the panel opens, start a shell so it is never an empty box.
  useEffect(() => {
    if (open && backend && state.tabs.length === 0) dispatch({ type: "add" });
  }, [open, backend, state.tabs.length]);

  function startResize(event: ReactPointerEvent<HTMLDivElement>) {
    event.preventDefault();
    const startY = event.clientY;
    const startHeight = height;
    const handle = event.currentTarget;
    handle.setPointerCapture(event.pointerId);
    const move = (moveEvent: PointerEvent) =>
      onHeightChange(clampPanelHeight(startHeight + startY - moveEvent.clientY, window.innerHeight));
    const stop = () => {
      handle.removeEventListener("pointermove", move);
      handle.removeEventListener("pointerup", stop);
      handle.removeEventListener("pointercancel", stop);
    };
    handle.addEventListener("pointermove", move);
    handle.addEventListener("pointerup", stop);
    handle.addEventListener("pointercancel", stop);
  }

  return (
    <section
      className="terminal-panel"
      style={{ height, display: open ? undefined : "none" }}
      aria-label="Terminal"
      aria-hidden={!open}
    >
      <div className="terminal-resize" onPointerDown={startResize} title="Drag to resize" />
      <header className="terminal-head">
        <div className="terminal-tabs" role="tablist">
          <span className="terminal-label">
            <span className="slash">&gt;_</span> TERMINAL
          </span>
          {state.tabs.map((tab, index) => (
            <div
              key={tab.key}
              role="tab"
              aria-selected={tab.key === state.activeKey}
              className={tab.key === state.activeKey ? "terminal-tab active" : "terminal-tab"}
              onClick={() => dispatch({ type: "select", key: tab.key })}
            >
              <i className={`terminal-status ${tab.status}`} />
              <span>
                {index + 1}: {tab.title}
              </span>
              <button
                className="terminal-tab-close"
                title="Kill terminal"
                onClick={(event) => {
                  event.stopPropagation();
                  dispatch({ type: "close", key: tab.key });
                }}
              >
                ×
              </button>
            </div>
          ))}
          {backend && (
            <button
              className="terminal-icon"
              title="New terminal"
              disabled={state.tabs.length >= MAX_TABS}
              onClick={() => dispatch({ type: "add" })}
            >
              +
            </button>
          )}
        </div>
        <div className="terminal-actions">
          {backend?.kind === "mock" && <span className="terminal-mock">MOCK BACKEND · DEV PREVIEW</span>}
          {backend?.kind === "desktop" && <span className="terminal-local">LOCAL SHELL</span>}
          <span className="terminal-hint">Ctrl+`</span>
          <button className="terminal-icon" title="Hide terminal (Ctrl+`)" onClick={onHide}>
            ⌄
          </button>
        </div>
      </header>

      <div className="terminal-body">
        {backend === undefined && <div className="terminal-empty">Starting terminal…</div>}
        {backend === null && (
          <div className="terminal-empty">
            <strong>The terminal needs the Syntax Override desktop app.</strong>
            <span>
              A browser tab can't start a shell on your computer. Run <code>npm run tauri dev</code> (or
              open the installed app) to use your own shell here.
            </span>
          </div>
        )}
        {backend &&
          state.tabs.map((tab) => (
            <TerminalView
              key={tab.key}
              tab={tab}
              backend={backend}
              visible={open && tab.key === state.activeKey}
              cwd={cwd ?? null}
              dispatch={dispatch}
            />
          ))}
        {backend && open && state.tabs.length === 0 && (
          <div className="terminal-empty">
            <button className="terminal-new" onClick={() => dispatch({ type: "add" })}>
              + New terminal
            </button>
          </div>
        )}
      </div>
    </section>
  );
}

interface TerminalViewProps {
  tab: TerminalTab;
  backend: TerminalBackend;
  visible: boolean;
  cwd: string | null;
  dispatch: (action: TabsAction) => void;
}

function TerminalView({ tab, backend, visible, cwd, dispatch }: TerminalViewProps) {
  const hostRef = useRef<HTMLDivElement>(null);
  const termRef = useRef<Terminal | null>(null);
  const fitRef = useRef<FitAddon | null>(null);
  const sessionRef = useRef<number | null>(null);
  const sizeRef = useRef({ cols: 0, rows: 0 });

  useEffect(() => {
    const host = hostRef.current;
    if (!host) return;
    let disposed = false;
    let exited = false;
    const pending: OutputEvent[] = [];
    const unlisteners: Array<() => void> = [];

    const term = new Terminal({
      theme,
      fontFamily: 'ui-monospace, SFMono-Regular, Menlo, Consolas, "Liberation Mono", monospace',
      fontSize: 13,
      lineHeight: 1.2,
      cursorBlink: true,
      scrollback: 5000,
      allowProposedApi: false
    });
    const fit = new FitAddon();
    term.loadAddon(fit);
    term.open(host);
    termRef.current = term;
    fitRef.current = fit;
    safeFit(fit);

    // Leave Ctrl+` to the app; give copy/paste the usual terminal chords.
    term.attachCustomKeyEventHandler((event) => {
      if (isToggleShortcut(event)) return false;
      if (event.type === "keydown" && event.ctrlKey && event.shiftKey) {
        if (event.code === "KeyC" && term.hasSelection()) {
          void navigator.clipboard?.writeText(term.getSelection());
          return false;
        }
        if (event.code === "KeyV") {
          void navigator.clipboard?.readText().then((text) => text && term.paste(text));
          return false;
        }
      }
      return true;
    });

    term.onData((data) => {
      if (exited) {
        dispatch({ type: "close", key: tab.key });
        return;
      }
      const id = sessionRef.current;
      if (id !== null) void backend.write(id, data).catch(() => {});
    });
    term.onResize(({ cols, rows }) => {
      const id = sessionRef.current;
      if (id === null || (cols === sizeRef.current.cols && rows === sizeRef.current.rows)) return;
      sizeRef.current = { cols, rows };
      void backend.resize(id, cols, rows).catch(() => {});
    });

    (async () => {
      unlisteners.push(
        await backend.onOutput((event) => {
          if (sessionRef.current === null) pending.push(event);
          else if (event.id === sessionRef.current) term.write(event.data);
        })
      );
      unlisteners.push(
        await backend.onExit((event) => {
          if (event.id !== sessionRef.current) return;
          exited = true;
          term.write(exitLine(event.code));
          dispatch({ type: "exited", sessionId: event.id, code: event.code });
        })
      );
      if (disposed) return;
      try {
        const spawned = await backend.spawn({ cols: term.cols, rows: term.rows, cwd });
        if (disposed) {
          void backend.kill(spawned.id).catch(() => {});
          return;
        }
        sessionRef.current = spawned.id;
        sizeRef.current = { cols: term.cols, rows: term.rows };
        for (const event of pending.splice(0)) {
          if (event.id === spawned.id) term.write(event.data);
        }
        dispatch({ type: "started", key: tab.key, sessionId: spawned.id, shell: spawned.shell });
      } catch (error) {
        const message = error instanceof Error ? error.message : String(error);
        term.write(`\x1b[31mCould not start a shell: ${message}\x1b[0m\r\n`);
        dispatch({ type: "failed", key: tab.key, message });
      }
    })();

    const observer = new ResizeObserver(() => safeFit(fit));
    observer.observe(host);

    return () => {
      disposed = true;
      observer.disconnect();
      unlisteners.forEach((unlisten) => unlisten());
      const id = sessionRef.current;
      sessionRef.current = null;
      if (id !== null) void backend.kill(id).catch(() => {});
      term.dispose();
      termRef.current = null;
      fitRef.current = null;
    };
    // The session lives exactly as long as this tab's view.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [backend, tab.key]);

  useEffect(() => {
    if (!visible) return;
    const frame = requestAnimationFrame(() => {
      if (fitRef.current) safeFit(fitRef.current);
      termRef.current?.focus();
    });
    return () => cancelAnimationFrame(frame);
  }, [visible]);

  return <div className="terminal-view" ref={hostRef} style={{ display: visible ? undefined : "none" }} />;
}

function safeFit(fit: FitAddon) {
  try {
    // Hidden tabs have no size; fitting them would shrink the shell to 1 column.
    const dims = fit.proposeDimensions();
    if (dims && dims.cols > 1 && dims.rows > 0) fit.fit();
  } catch {
    // The terminal was disposed between the observer firing and this call.
  }
}
