import { useEffect, useRef, useState } from "react";

export interface FixContext {
  workspaceId: number;
  runId: number;
  target: string;
  logs: string;
  files: { path: string; text: string }[];
}

export interface FixResult {
  source: string;
  summary: string;
}

export function FixDialog({ context, close, submit }: { context: FixContext; close: () => void; submit: (key: string) => Promise<void> }) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [key, setKey] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  useEffect(() => { dialog.current?.showModal(); }, []);

  async function request(event: React.FormEvent) {
    event.preventDefault();
    if (busy) return;
    setError("");
    setBusy(true);
    try {
      await submit(key.trim());
    } catch (error) {
      setError(error instanceof Error ? error.message : String(error));
      setBusy(false);
    }
  }

  return (
    <dialog ref={dialog} className="fix-dialog" aria-labelledby="fix-title" onCancel={event => { event.preventDefault(); close(); }}>
      <form onSubmit={request}>
        <h2 id="fix-title">Fix with Override</h2>
        <p>Review the files and log excerpt that will be sent to OpenAI. Any proposed edit opens in the diff.</p>
        <p><strong>Proposed target</strong> <code>{context.target}</code></p>
        <div className="fix-context">
          <details><summary>Run error and logs</summary><pre>{context.logs}</pre></details>
          {context.files.map(file => <details key={file.path}><summary>{file.path}</summary><pre>{file.text}</pre></details>)}
        </div>
        <label htmlFor="override-api-key">OpenAI API key</label>
        <input id="override-api-key" type="password" value={key} onChange={event => setKey(event.target.value)}
          autoComplete="off" spellCheck={false} maxLength={500} required placeholder="sk-…" />
        <small>The key is used for this request.</small>
        {error && <p role="alert" className="preview-error">{error}</p>}
        <div className="review-actions">
          <button className="reject" type="button" onClick={close}>Cancel</button>
          <button className="apply" type="submit" disabled={busy || !key.trim()}>{busy ? "Requesting…" : "Request proposed edit"}</button>
        </div>
      </form>
    </dialog>
  );
}
