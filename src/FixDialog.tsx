import { AiReviewDialog } from "./AiReviewDialog";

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
  return <AiReviewDialog title="Fix with Override" submitLabel="Request proposed edit"
    introduction="Review the files and log excerpt that will be sent to OpenAI. Any proposed edit opens in the diff."
    close={close} submit={submit} contents={<>
      <p><strong>Proposed target</strong> <code>{context.target}</code></p>
      <div className="fix-context">
        <details><summary>Run error and logs</summary><pre>{context.logs}</pre></details>
        {context.files.map(file => <details key={file.path}><summary>{file.path}</summary><pre>{file.text}</pre></details>)}
      </div>
    </>} />;
}
