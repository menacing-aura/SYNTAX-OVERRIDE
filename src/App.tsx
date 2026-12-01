import { useEffect, useMemo, useRef, useState } from "react";
import Editor, { DiffEditor, type DiffOnMount } from "@monaco-editor/react";
import { presets, starterCode } from "./demo";
import { runDemoOverride } from "./transform";
import HunkPicker from "./HunkPicker";
import { buildHunks, composedLine, composeSelection } from "./hunks";
import AiFixPanel from "./AiFixPanel";
import { requestAiFix } from "./aiFix";

const FILENAME = "playground.ts";
const LANGUAGE = "typescript";

type DiffEditorInstance = Parameters<DiffOnMount>[0];

type ViewMode = "editor" | "diff";
type ProposalOrigin = "demo" | "ai";

export default function App() {
  const [source, setSource] = useState(starterCode);
  const [instruction, setInstruction] = useState("Remove console logs");
  const [proposal, setProposal] = useState<string | null>(null);
  const [history, setHistory] = useState<string[]>([]);
  const [view, setView] = useState<ViewMode>("editor");
  const [keep, setKeep] = useState<ReadonlySet<number>>(new Set());
  const [focused, setFocused] = useState<number | null>(null);
  const diffEditor = useRef<DiffEditorInstance | null>(null);
  const [origin, setOrigin] = useState<ProposalOrigin>("demo");
  const [aiOpen, setAiOpen] = useState(false);
  const [aiInstruction, setAiInstruction] = useState("");
  const [aiLoading, setAiLoading] = useState(false);
  const [aiError, setAiError] = useState<string | null>(null);
  const aiRequest = useRef<AbortController | null>(null);
  const sourceRef = useRef(source);
  sourceRef.current = source;

  const hunks = useMemo(() => (proposal === null ? [] : buildHunks(source, proposal)), [source, proposal]);
  const selection = useMemo(
    () => (proposal === null ? null : composeSelection(source, hunks, keep)),
    [source, proposal, hunks, keep]
  );
  const keptCount = hunks.filter((hunk) => keep.has(hunk.id)).length;
  const changed = proposal !== null && hunks.length > 0;
  const willChange = selection !== null && selection !== source;
  const lineCount = useMemo(() => source.split("\n").length, [source]);
  const reviewing = view === "diff" && proposal !== null;

  function openProposal(next: string, from: ProposalOrigin) {
    setProposal(next);
    setOrigin(from);
    setKeep(new Set(buildHunks(source, next).map((hunk) => hunk.id)));
    setFocused(null);
    setView("diff");
  }

  function runOverride() {
    openProposal(runDemoOverride(source, instruction), "demo");
  }

  async function runAiFix() {
    if (aiLoading) return;
    const sent = source;
    const controller = new AbortController();
    aiRequest.current = controller;
    setAiLoading(true);
    setAiError(null);
    const result = await requestAiFix(
      { instruction: aiInstruction, filename: FILENAME, language: LANGUAGE, code: sent },
      { signal: controller.signal }
    );
    if (aiRequest.current !== controller) return;
    aiRequest.current = null;
    setAiLoading(false);
    if (!result.ok) {
      if (result.kind !== "aborted") setAiError(result.message);
      return;
    }
    if (sourceRef.current !== sent) {
      setAiError("The file changed while AI Fix was running. Run it again on the current file.");
      return;
    }
    setAiOpen(false);
    openProposal(result.code, "ai");
  }

  function cancelAiFix() {
    aiRequest.current?.abort();
    aiRequest.current = null;
    setAiLoading(false);
  }

  function closeAiFix() {
    cancelAiFix();
    setAiOpen(false);
    setAiError(null);
  }


  function applyOverride() {
    if (selection === null || selection === source) return;
    setHistory((items) => [...items, source]);
    setSource(selection);
    setProposal(null);
    setView("editor");
  }

  function toggleHunk(id: number) {
    setKeep((current) => {
      const next = new Set(current);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  }

  function focusHunk(id: number) {
    setFocused(id);
    const editor = diffEditor.current;
    if (!editor) return;
    // The diff shows kept edits only, so a skipped hunk is located by its original lines.
    if (keep.has(id)) {
      editor.getModifiedEditor().revealLineInCenter(composedLine(hunks, keep, id));
    } else {
      const hunk = hunks[id];
      editor.getOriginalEditor().revealLineInCenter(hunk ? hunk.originalStart : 1);
    }
  }

  // Editing the source under an open proposal re-diffs it, so start the new hunks all kept.
  useEffect(() => {
    if (proposal !== null) setKeep(new Set(buildHunks(source, proposal).map((hunk) => hunk.id)));
    setFocused(null);
  }, [source]);

  useEffect(() => {
    if (!reviewing) diffEditor.current = null;
  }, [reviewing]);

  // Keyboard review: J/K move between hunks, X keeps or skips the focused one.
  const keyState = useRef({ reviewing, hunks, focused, focusHunk, toggleHunk });
  keyState.current = { reviewing, hunks, focused, focusHunk, toggleHunk };
  useEffect(() => {
    function onKey(event: KeyboardEvent) {
      const state = keyState.current;
      if (!state.reviewing || !state.hunks.length || event.metaKey || event.ctrlKey || event.altKey) return;
      const target = event.target as HTMLElement | null;
      if (target && (target.tagName === "TEXTAREA" || target.tagName === "INPUT")) return;
      const key = event.key.toLowerCase();
      const last = state.hunks.length - 1;
      if (key === "j" || key === "k") {
        event.preventDefault();
        const step = key === "j" ? 1 : -1;
        const from = state.focused ?? (step === 1 ? -1 : last + 1);
        state.focusHunk(Math.min(last, Math.max(0, from + step)));
      } else if (key === "x" && state.focused !== null) {
        event.preventDefault();
        state.toggleHunk(state.focused);
      }
    }
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  useEffect(() => {
    function onAiKey(event: KeyboardEvent) {
      if ((event.ctrlKey || event.metaKey) && !event.altKey && !event.shiftKey && event.key.toLowerCase() === "k") {
        event.preventDefault();
        event.stopPropagation();
        setAiOpen(true);
      }
    }
    window.addEventListener("keydown", onAiKey, true);
    return () => window.removeEventListener("keydown", onAiKey, true);
  }, []);

  useEffect(() => () => aiRequest.current?.abort(), []);

  function rejectOverride() {
    setProposal(null);
    setView("editor");
  }

  function undo() {
    const previous = history.at(-1);
    if (previous === undefined) return;
    setSource(previous);
    setHistory((items) => items.slice(0, -1));
    setProposal(null);
    setView("editor");
  }

  return (
    <div className="app-shell">
      <aside className="sidebar">
        <div className="brand">
          <div className="brand-mark">&lt;//&gt;</div>
          <div>
            <strong>SYNTAX</strong>
            <span>// OVERRIDE</span>
          </div>
        </div>

        <div className="sidebar-section">
          <p className="eyebrow">PROJECT</p>
          <button className="project-row active">
            <span className="dot" />
            {FILENAME}
          </button>
          <button className="project-row muted" disabled>
            + Open folder
            <span className="soon">SOON</span>
          </button>
        </div>

        <div className="sidebar-section">
          <p className="eyebrow">SAVED OVERRIDES</p>
          <div className="preset-list">
            {presets.map((preset) => (
              <button
                className="preset"
                key={preset.name}
                onClick={() => setInstruction(preset.command)}
                title={preset.description}
              >
                <span>{preset.name}</span>
                <small>{preset.command}</small>
              </button>
            ))}
          </div>
        </div>

        <div className="sidebar-footer">
          <span>LOCAL MODE</span>
          <i />
          Code leaves only when you run AI Fix
        </div>
      </aside>

      <main className="workspace">
        <header className="topbar">
          <div className="file-meta">
            <span className="ts-badge">TS</span>
            <div>
              <strong>{FILENAME}</strong>
              <small>{lineCount} lines · demo workspace</small>
            </div>
          </div>
          <div className="top-actions">
            <button
              className={aiOpen ? "ghost ai-fix-trigger active" : "ghost ai-fix-trigger"}
              onClick={() => setAiOpen(true)}
              title="AI Fix (Ctrl+K)"
            >
              AI Fix <kbd>Ctrl K</kbd>
            </button>
            <button
              className={view === "editor" ? "ghost active" : "ghost"}
              onClick={() => setView("editor")}
            >
              Editor
            </button>
            <button
              className={view === "diff" ? "ghost active" : "ghost"}
              onClick={() => proposal && setView("diff")}
              disabled={!proposal}
            >
              Diff
            </button>
            <button className="ghost" onClick={undo} disabled={!history.length}>
              Undo
            </button>
          </div>
        </header>

        <section className="editor-frame">
          <div className="editor-toolbar">
            <div>
              <span className="status-light" />
              {reviewing ? "OVERRIDE PREVIEW" : "LIVE EDITOR"}
            </div>
            <span>TypeScript</span>
          </div>

          <div className="editor-host">
            {reviewing && selection !== null ? (
              <div className="diff-layout">
                <div className="diff-pane">
                  <DiffEditor
                    height="100%"
                    language="typescript"
                    original={source}
                    modified={selection}
                    theme="vs-dark"
                    onMount={(editor) => {
                      diffEditor.current = editor;
                    }}
                    options={{
                      fontSize: 14,
                      minimap: { enabled: false },
                      renderSideBySide: true,
                      readOnly: true,
                      smoothScrolling: true,
                      padding: { top: 18 }
                    }}
                  />
                </div>
                <HunkPicker
                  hunks={hunks}
                  keep={keep}
                  focused={focused}
                  onToggle={toggleHunk}
                  onFocus={focusHunk}
                  onKeepAll={() => setKeep(new Set(hunks.map((hunk) => hunk.id)))}
                  onSkipAll={() => setKeep(new Set())}
                />
              </div>
            ) : (
              <Editor
                height="100%"
                language="typescript"
                value={source}
                onChange={(value) => setSource(value ?? "")}
                theme="vs-dark"
                options={{
                  fontSize: 14,
                  minimap: { enabled: false },
                  smoothScrolling: true,
                  cursorSmoothCaretAnimation: "on",
                  padding: { top: 18 },
                  fontLigatures: true
                }}
              />
            )}
          </div>
        </section>

        {aiOpen ? (
          <AiFixPanel
            filename={FILENAME}
            instruction={aiInstruction}
            loading={aiLoading}
            error={aiError}
            onInstructionChange={(value) => {
              setAiInstruction(value);
              if (aiError) setAiError(null);
            }}
            onSubmit={runAiFix}
            onCancel={cancelAiFix}
            onClose={closeAiFix}
          />
        ) : (
          <section className="command-deck">
            <div className="command-head">
              <div>
                <span className="slash">//</span>
                <strong>OVERRIDE COMMAND</strong>
              </div>
              <span className="mode-pill">{proposal !== null && origin === "ai" ? "SPEXCON CODE ASSIST" : "DEMO ENGINE"}</span>
            </div>

            <div className="command-row">
              <textarea
                value={instruction}
                onChange={(event) => setInstruction(event.target.value)}
                placeholder="Describe what should change..."
                rows={2}
                onKeyDown={(event) => {
                  if ((event.metaKey || event.ctrlKey) && event.key === "Enter") {
                    runOverride();
                  }
                }}
              />
              <button className="run-button" onClick={runOverride}>
                RUN OVERRIDE
                <span>⌘↵</span>
              </button>
            </div>

            {proposal && (
              <div className="review-bar">
                <div>
                  <strong>
                    {!changed
                      ? "No changes detected."
                      : keptCount === hunks.length
                        ? origin === "ai"
                          ? "AI Fix ready."
                          : "Override ready."
                        : `Keeping ${keptCount} of ${hunks.length} edits.`}
                  </strong>
                  <span>
                    {!changed
                      ? "Try another command or edit the source."
                      : willChange
                        ? "Review the diff before anything touches your source."
                        : "Every edit is skipped. Keep at least one to apply."}
                  </span>
                </div>
                <div className="review-actions">
                  <button className="reject" onClick={rejectOverride}>
                    Reject
                  </button>
                  <button className="apply" onClick={applyOverride} disabled={!willChange}>
                    {changed && keptCount < hunks.length
                      ? `Apply ${keptCount} of ${hunks.length}`
                      : "Apply changes"}
                  </button>
                </div>
              </div>
            )}
          </section>
        )}
      </main>
    </div>
  );
}
