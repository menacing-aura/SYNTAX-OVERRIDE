import { useEffect, useRef } from "react";
import { AI_FIX_LABEL, AI_FIX_MAX_INSTRUCTION } from "./aiFix";

type Props = {
  filename: string;
  instruction: string;
  loading: boolean;
  error: string | null;
  onInstructionChange: (value: string) => void;
  onSubmit: () => void;
  onCancel: () => void;
  onClose: () => void;
};

export default function AiFixPanel({
  filename,
  instruction,
  loading,
  error,
  onInstructionChange,
  onSubmit,
  onCancel,
  onClose
}: Props) {
  const input = useRef<HTMLTextAreaElement | null>(null);

  useEffect(() => {
    input.current?.focus();
  }, []);

  return (
    <div className="ai-fix-panel" role="dialog" aria-label="AI Fix" aria-busy={loading}>
      <div className="ai-fix-head">
        <div>
          <span className="slash">//</span>
          <strong>AI FIX</strong>
          <span className="ai-fix-file">{filename}</span>
        </div>
        <button className="ai-fix-close" onClick={onClose} aria-label="Close AI Fix" disabled={loading}>
          ESC
        </button>
      </div>

      <div className="command-row">
        <textarea
          ref={input}
          value={instruction}
          onChange={(event) => onInstructionChange(event.target.value)}
          placeholder="What should AI Fix change? e.g. Fix the off-by-one in the loop"
          rows={2}
          maxLength={AI_FIX_MAX_INSTRUCTION}
          disabled={loading}
          onKeyDown={(event) => {
            if (event.key === "Escape") {
              event.preventDefault();
              if (loading) onCancel();
              else onClose();
            } else if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing) {
              event.preventDefault();
              onSubmit();
            }
          }}
        />
        {loading ? (
          <button className="run-button ai-fix-run loading" onClick={onCancel}>
            <i className="ai-fix-spinner" aria-hidden="true" />
            THINKING…
            <span>Cancel · Esc</span>
          </button>
        ) : (
          <button className="run-button ai-fix-run" onClick={onSubmit} disabled={!instruction.trim()}>
            PROPOSE FIX
            <span>↵</span>
          </button>
        )}
      </div>

      <div className="ai-fix-foot">
        {error ? (
          <span className="ai-fix-error" role="alert">
            {error}
          </span>
        ) : (
          <span>
            {loading
              ? "Sending this file to Spexcon Code Assist. Nothing changes until you apply."
              : "Sends this file once. The fix opens in the diff so you keep or skip each edit."}
          </span>
        )}
        <small className="ai-fix-label">{AI_FIX_LABEL}</small>
      </div>
    </div>
  );
}
