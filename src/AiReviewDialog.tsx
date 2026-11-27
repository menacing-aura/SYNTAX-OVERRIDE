import { useEffect, useRef, useState, type ReactNode } from "react";

interface Props {
  title: string;
  introduction: string;
  submitLabel: string;
  contents: ReactNode;
  close: () => void;
  submit: (key: string) => Promise<void>;
}

export function AiReviewDialog({ title, introduction, submitLabel, contents, close, submit }: Props) {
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
    <dialog ref={dialog} className="fix-dialog" aria-labelledby="ai-review-title" onCancel={event => { event.preventDefault(); close(); }}>
      <form onSubmit={request}>
        <h2 id="ai-review-title">{title}</h2>
        <p>{introduction}</p>
        {contents}
        <label htmlFor="override-api-key">OpenAI API key</label>
        <input id="override-api-key" type="password" value={key} onChange={event => setKey(event.target.value)}
          autoComplete="off" spellCheck={false} maxLength={500} required placeholder="sk-…" />
        <small>The key is used for this request.</small>
        {error && <p role="alert" className="preview-error">{error}</p>}
        <div className="review-actions">
          <button className="reject" type="button" onClick={close}>Cancel</button>
          <button className="apply" type="submit" disabled={busy || !key.trim()}>{busy ? "Requesting…" : submitLabel}</button>
        </div>
      </form>
    </dialog>
  );
}
