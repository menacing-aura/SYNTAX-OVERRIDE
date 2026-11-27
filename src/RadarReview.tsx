import { useEffect, useRef, useState } from "react";
import { DiffEditor } from "@monaco-editor/react";
import { AiReviewDialog } from "./AiReviewDialog";
import { basename, type Draft, type ProjectProposal } from "./radar-model";
import type { RunSnapshot } from "./run-model";

export function RadarDraft({ draft, close, submit }: { draft: Draft; close: () => void; submit: (key: string) => Promise<void> }) {
  return <AiReviewDialog title="Generate Override" submitLabel="Request project diff"
    introduction="Review the instruction and files that will be sent to OpenAI."
    close={close} submit={submit} contents={<>
      <p className="radar-instruction-preview">{draft.instruction}</p>
      <div className="fix-context">
        {draft.files.map(file => <details key={file.path}><summary>{file.path}</summary><pre>{file.text}</pre></details>)}
      </div>
      {draft.omitted.length > 0 && <p className="radar-scan-note">Skipped due to size or file access: {draft.omitted.join(", ")}</p>}
    </>} />;
}

interface DiffProps {
  proposal: ProjectProposal;
  run: RunSnapshot | null;
  busy: boolean;
  error: string;
  language: (path: string) => string;
  runTests: () => void;
  stopTests: () => void;
  apply: () => void;
  reject: () => void;
}

export function RadarDiff({ proposal, run, busy, error, language, runTests, stopTests, apply, reject }: DiffProps) {
  const [selected, setSelected] = useState(0);
  const active = proposal.edits[selected] ?? proposal.edits[0];
  const terminal = useRef<HTMLDivElement>(null);
  const testing = run?.status === "running";
  const result = run?.status === "exited" ? "Passed" : run?.status === "failed" ? "Failed" :
    run?.status === "stopped" ? "Stopped" : testing ? "Running" : "Pending";
  useEffect(() => {
    const panel = terminal.current;
    if (panel) panel.scrollTop = panel.scrollHeight;
  }, [run?.logs]);

  return <section className="radar-review" aria-label="Project diff">
    <header className="radar-header">
      <div><h2>Project diff</h2><p>{proposal.summary}</p></div>
      <span className="radar-file-count">{proposal.edits.length} changed {proposal.edits.length === 1 ? "file" : "files"}</span>
    </header>
    {active ? <>
      <div className="radar-diff-files" role="group" aria-label="Changed files">
        {proposal.edits.map((edit, i) => <button key={edit.path} className="ghost radar-action"
          type="button" onClick={() => setSelected(i)} aria-pressed={edit.path === active.path} title={edit.path}>{basename(edit.path)}</button>)}
      </div>
      <div className="radar-diff-path">{active.path}</div>
      <div className="radar-diff-editor">
        <DiffEditor key={active.path} height="100%" language={language(active.path)} original={active.before} modified={active.after}
          theme="vs-dark" options={{ readOnly: true, originalEditable: false, renderSideBySide: true, fontSize: 13, minimap: { enabled: false }, padding: { top: 10 } }} />
      </div>
    </> : <p className="radar-scan-note">This proposal has no file edits.</p>}
    {error && <p className="radar-alert" role="alert">{error}</p>}
    {active && <div className="radar-test-panel">
      <div className="radar-test-header">
        <strong>Proposal tests</strong>
        {proposal.testCommand ? <><code title={proposal.testCommand}>{run?.command ?? proposal.testCommand}</code>
          <span className="run-status" data-status={run?.status ?? "idle"}>{result}</span></> :
          <span>No test command detected.</span>}
      </div>
      {proposal.testCommand && <p>Runs the project test command in a temporary copy with these edits.</p>}
      {run?.failure && <p className="radar-alert" role="alert">{run.failure}</p>}
      {run && run.logs.length > 0 && <div className="run-logs radar-test-logs" aria-label="Proposal test logs" tabIndex={0} ref={terminal}>
        {run.logs.map(log => <div className="run-line" data-stream={log.stream} key={log.seq}><span>{log.stream}</span><code>{log.text}</code></div>)}
      </div>}
    </div>}
    <footer className="radar-review-footer">
      <div>
        {active && proposal.testCommand && <button type="button" className="ghost radar-action" onClick={testing ? stopTests : runTests} disabled={busy}>
          {testing ? "Stop tests" : "Run tests"}
        </button>}
      </div>
      <div className="review-actions">
        <button type="button" className="reject" onClick={reject} disabled={busy}>Reject</button>
        <button type="button" className="apply" onClick={apply} disabled={busy || testing || !active}>Apply changes</button>
      </div>
    </footer>
  </section>;
}
