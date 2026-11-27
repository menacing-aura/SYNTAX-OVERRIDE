import { useLayoutEffect, useRef } from "react";
import type { RunSnapshot, RunStatus } from "./run-model";

const statusText: Record<RunStatus, string> = {
  idle: "Ready", running: "Running", exited: "Finished", failed: "Failed", stopped: "Stopped"
};

interface Props {
  run: RunSnapshot;
  visible: boolean;
  busy: boolean;
  error: string;
  canRestart: boolean;
  canFix: boolean;
  toggle: () => void;
  stop: () => void;
  restart: () => void;
  clear: () => void;
  fix: () => void;
}

export function RunCenter({ run, visible, busy, error, canRestart, canFix, toggle, stop, restart, clear, fix }: Props) {
  const consoleRef = useRef<HTMLDivElement>(null);
  const followTail = useRef(true);
  useLayoutEffect(() => {
    followTail.current = true;
  }, [run.runId, run.logRevision]);
  useLayoutEffect(() => {
    const console = consoleRef.current;
    if (console && followTail.current) console.scrollTop = console.scrollHeight;
  }, [run.logs, visible]);

  return (
    <section className="run-center" aria-labelledby="run-center-heading">
      <header className="run-center-head">
        <h2 id="run-center-heading">
          <button className="run-center-toggle" type="button" onClick={toggle} aria-expanded={visible} aria-controls="run-center-body">
            <span aria-hidden="true">{visible ? "⌄" : "›"}</span> Run Center
          </button>
        </h2>
        <span className="run-status" data-status={run.status} role="status">{busy ? "Working…" : statusText[run.status]}</span>
        <div className="run-tools">
          <button className="ghost" type="button" onClick={stop} disabled={busy || run.status !== "running"}>Stop</button>
          <button className="ghost" type="button" onClick={restart} disabled={busy || !canRestart}>Restart</button>
          <button className="ghost" type="button" onClick={clear} disabled={busy || run.logs.length === 0}>Clear logs</button>
        </div>
      </header>
      {visible && (
        <div id="run-center-body" className="run-center-body">
          <dl className="run-details">
            <div><dt>Process</dt><dd title={run.command ?? ""}>{run.command ?? "—"}{run.pid ? ` · PID ${run.pid}` : ""}</dd></div>
            <div><dt>Project</dt><dd>{run.kind ?? "—"}</dd></div>
            <div><dt>Local port</dt><dd>{run.port ?? "—"}</dd></div>
          </dl>
          {(run.failure || error) && (
            <div className="run-failure" role="alert">
              <div><strong>{run.failure ? "Project failed" : "Run Center"}</strong><span>{error || run.failure}</span></div>
              {canFix && <button className="override-fix" type="button" onClick={fix} disabled={busy}>Fix with Override</button>}
            </div>
          )}
          <div className="run-logs" aria-label="Process logs" tabIndex={0} ref={consoleRef}
            onScroll={event => {
              const element = event.currentTarget;
              followTail.current = element.scrollHeight - element.scrollTop - element.clientHeight < 28;
            }}>
            {run.logs.length === 0 ? <p>Output appears here when a project runs.</p> : run.logs.map(line => (
              <div className="run-line" data-stream={line.stream} key={line.seq}>
                <span>{line.stream}</span><code>{line.text}</code>
              </div>
            ))}
          </div>
        </div>
      )}
    </section>
  );
}
