import { useEffect, useMemo, useRef, useState } from "react";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import Editor, { DiffEditor, type DiffOnMount, type OnMount } from "@monaco-editor/react";
import { FixDialog, type FixContext, type FixResult } from "./FixDialog";
import { RadarView } from "./RadarView";
import { RadarDiff, RadarDraft } from "./RadarReview";
import { RunCenter } from "./RunCenter";
import { RunPreview } from "./RunPreview";
import { TimeShift } from "./TimeShift";
import { presets, starterCode } from "./demo";
import { message, shortcut, type RunSnapshot, type Shortcut } from "./run-model";
import { runDemoOverride } from "./transform";
import { useRunCenter } from "./use-run-center";
import HunkPicker from "./HunkPicker";
import { buildHunks, composedLine, composeSelection } from "./hunks";
import AiFixPanel from "./AiFixPanel";
import { requestAiFix } from "./aiFix";
import TerminalPanel from "./terminal/TerminalPanel";
import { DEFAULT_PANEL_HEIGHT, isToggleShortcut } from "./terminal/terminal-model";
import { useProjectReview, useRadar } from "./use-radar";
import type { Location } from "./radar-model";
import type * as Monaco from "monaco-editor";
import { Problems, QuickOpen, type FileEntry } from "./EditorNavigation";
import "./navigation.css";
import type { Attribution, Inspection } from "./timeshift-model";

type View = "editor" | "diff" | "preview" | "radar" | "timeline";

type Workspace = { id: number; name: string; files: FileEntry[] };
type SourceFile = { path: string; saved: string };
type Proposal = { original: string; source: string; summary?: string; origin: ProposalOrigin; attribution: Attribution };
type ProposalOrigin = "demo" | "ai" | "fix";
type DiffEditorInstance = Parameters<DiffOnMount>[0];
type Accepted = { path: string; source: string; original: string; attribution: Attribution };

const languages: Record<string, string> = {
  ts: "typescript", tsx: "typescript", js: "javascript", jsx: "javascript",
  mjs: "javascript", cjs: "javascript", py: "python", html: "html", css: "css",
  json: "json", md: "markdown", yaml: "yaml", yml: "yaml", toml: "ini", rs: "rust"
};

function fileLanguage(path: string) {
  const name = path.split("/").at(-1) ?? path;
  return languages[name.split(".").at(-1)?.toLowerCase() ?? ""] ?? "plaintext";
}

function FileTree({ files, levels, active, onChoose, depth = 0 }: {
  files: FileEntry[];
  levels: Record<string, FileEntry[]>;
  active?: string;
  onChoose: (file: FileEntry) => void;
  depth?: number;
}) {
  return (
    <ul className="project-tree">
      {files.map(file => {
        const children = levels[file.path];
        return <li key={file.path}>
          <button className={`project-row ${active === file.path ? "active" : ""}`} onClick={() => onChoose(file)}
            aria-expanded={file.directory ? Boolean(children) : undefined}
            aria-current={active === file.path ? "true" : undefined} title={file.path}
            style={{ paddingInlineStart: 10 + depth * 12 }}>
            <span className="tree-indicator" aria-hidden="true">{file.directory ? children ? "⌄" : "›" : "·"}</span>
            <span className="file-name">{file.name}</span>
          </button>
          {file.directory && children && <FileTree files={children} levels={levels} active={active} depth={depth + 1} onChoose={onChoose} />}
        </li>;
      })}
    </ul>
  );
}

export default function App() {
  const native = isTauri();
  const center = useRunCenter(native);
  const [workspace, setWorkspace] = useState<Workspace | null>(null);
  const [levels, setLevels] = useState<Record<string, FileEntry[]>>({});
  const [file, setFile] = useState<SourceFile | null>(null);
  const [source, setSource] = useState(starterCode);
  const [instruction, setInstruction] = useState("Remove console logs");
  const [proposal, setProposal] = useState<Proposal | null>(null);
  const [history, setHistory] = useState<{ source: string; accepted: Accepted | null }[]>([]);
  const [accepted, setAccepted] = useState<Accepted | null>(null);
  const [view, setView] = useState<View>("editor");
  const [diffKind, setDiffKind] = useState<"file" | "project">("file");
  const [radarInstruction, setRadarInstruction] = useState("");
  const [jumpTarget, setJumpTarget] = useState<Location | null>(null);
  const [notice, setNotice] = useState("");
  const [fixContext, setFixContext] = useState<FixContext | null>(null);
  const [opening, setOpening] = useState(false);
  const [saving, setSaving] = useState(false);
  const [timeBusy, setTimeBusy] = useState(false);
  const [preparingFix, setPreparingFix] = useState(false);
  const [keep, setKeep] = useState<ReadonlySet<number>>(new Set());
  const [focused, setFocused] = useState<number | null>(null);
  const [aiOpen, setAiOpen] = useState(false);
  const [aiInstruction, setAiInstruction] = useState("");
  const [aiLoading, setAiLoading] = useState(false);
  const [aiError, setAiError] = useState<string | null>(null);
  const aiRequest = useRef<AbortController | null>(null);
  const diffEditor = useRef<DiffEditorInstance | null>(null);
  const [terminalOpen, setTerminalOpen] = useState(false);
  const [terminalHeight, setTerminalHeight] = useState(DEFAULT_PANEL_HEIGHT);
  const radar = useRadar(workspace?.id, view === "radar");
  const review = useProjectReview(workspace?.id);
  const focusedEditor = useRef<Parameters<OnMount>[0] | null>(null);
  const [quickOpen, setQuickOpen] = useState(false);
  const [fileIndex, setFileIndex] = useState({ files: [] as string[], loading: false, incomplete: false, error: "" });
  const [problemsOpen, setProblemsOpen] = useState(false);
  const [editorApi, setEditorApi] = useState<{ editor: Parameters<OnMount>[0]; monaco: typeof Monaco } | null>(null);

  useEffect(() => {
    if (!quickOpen) return;
    if (!workspace) {
      setFileIndex({ files: ["playground.ts"], loading: false, incomplete: false, error: "" });
      return;
    }
    let cancelled = false;
    const project = workspace;
    setFileIndex({ files: [], loading: true, incomplete: false, error: "" });
    async function indexFiles() {
      const pending = [{ entries: project.files, depth: 0 }];
      const files: string[] = [];
      let incomplete = false;
      let directories = 0;
      while (pending.length && !cancelled) {
        const { entries, depth } = pending.pop()!;
        incomplete ||= entries.length >= 1500;
        for (const entry of entries) {
          if (files.length >= 8000 || cancelled) break;
          if (!entry.directory) {
            files.push(entry.path);
            continue;
          }
          if (depth >= 12 || directories >= 350) {
            incomplete = true;
            continue;
          }
          directories++;
          try {
            const children = await invoke<FileEntry[]>("ide_list_files", { workspaceId: project.id, path: entry.path });
            pending.push({ entries: children, depth: depth + 1 });
          } catch {
            incomplete = true;
          }
        }
        if (files.length >= 8000) {
          incomplete = true;
          break;
        }
        if (!cancelled) setFileIndex({ files: [...files], loading: pending.length > 0, incomplete, error: "" });
      }
    }
    void indexFiles();
    return () => { cancelled = true; };
  }, [quickOpen, workspace]);

  useEffect(() => {
    function openQuickly(event: KeyboardEvent) {
      if ((event.ctrlKey || event.metaKey) && !event.shiftKey && !event.altKey && event.key.toLowerCase() === "p" &&
          !timeBusy && !opening && !review.busy && !fixContext && !review.draft) {
        event.preventDefault();
        event.stopPropagation();
        setQuickOpen(true);
      }
    }
    window.addEventListener("keydown", openQuickly, true);
    return () => window.removeEventListener("keydown", openQuickly, true);
  }, [timeBusy, opening, review.busy, fixContext, review.draft]);

  const fileRequest = useRef(0);
  const fixRequest = useRef(0);
  const inPicker = useRef(false);
  const current = useRef({ workspace, file, source, runId: center.run.runId });
  current.current = { workspace, file, source, runId: center.run.runId };
  const dirty = file !== null && source !== file.saved;
  const basename = file?.path.split("/").at(-1) ?? "playground.ts";
  const extension = basename.split(".").at(-1)?.toLowerCase() ?? "";
  const language = fileLanguage(basename);
  const projectDiff = diffKind === "project" ? review.proposal : null;
  const hunks = useMemo(() => (proposal === null ? [] : buildHunks(proposal.original, proposal.source)), [proposal]);
  const selection = useMemo(
    () => (proposal === null ? null : composeSelection(proposal.original, hunks, keep)),
    [proposal, hunks, keep]
  );
  const keptCount = hunks.filter(hunk => keep.has(hunk.id)).length;
  const changed = proposal !== null && hunks.length > 0 && source === proposal.original;
  const willChange = changed && selection !== null && selection !== proposal.original;
  const reviewing = view === "diff" && !projectDiff && proposal !== null;

  function reveal(editor: Parameters<OnMount>[0], row: number) {
    const model = editor.getModel();
    if (!model) return;
    const lineNumber = Math.min(Math.max(1, row), model.getLineCount());
    editor.setPosition({ lineNumber, column: 1 });
    editor.revealLineInCenter(lineNumber);
    editor.focus();
  }

  useEffect(() => {
    if (view === "editor" && jumpTarget?.path === file?.path && jumpTarget && focusedEditor.current) {
      reveal(focusedEditor.current, jumpTarget.line);
    }
  }, [view, file?.path, jumpTarget]);

  function loadDocument(path: string | null, value: string) {
    setFile(path ? { path, saved: value } : null);
    setSource(value);
    setHistory([]);
    setAccepted(null);
    setProposal(null);
    setView("editor");
  }

  async function openFolder(): Promise<Workspace | null> {
    if (!native) {
      setNotice("Open the desktop app to select a project folder.");
      return null;
    }
    if (timeBusy || inPicker.current || (dirty && !window.confirm("Discard unsaved changes and open another folder?"))) return null;
    inPicker.current = true;
    setOpening(true);
    setNotice("");
    try {
      const next = await invoke<Workspace | null>("ide_open_folder");
      if (next) {
        fileRequest.current++;
        fixRequest.current++;
        setWorkspace(next);
        setLevels({});
        setRadarInstruction("");
        setJumpTarget(null);
        loadDocument(null, starterCode);
      }
      return next;
    } catch (error) {
      setNotice(message(error));
      return null;
    } finally {
      inPicker.current = false;
      setOpening(false);
    }
  }

  async function chooseFile(entry: FileEntry) {
    if (!workspace || timeBusy) return;
    const workspaceId = workspace.id;
    if (entry.directory) {
      if (levels[entry.path]) {
        setLevels(previous => {
          const next = { ...previous };
          delete next[entry.path];
          return next;
        });
      } else {
        try {
          const files = await invoke<FileEntry[]>("ide_list_files", { workspaceId, path: entry.path });
          if (current.current.workspace?.id === workspaceId) setLevels(previous => ({ ...previous, [entry.path]: files }));
        } catch (error) { setNotice(message(error)); }
      }
      return;
    }
    await openFile(entry.path);
  }

  async function openFile(path: string, line?: number) {
    if (!workspace || review.busy || timeBusy) return;
    const workspaceId = workspace.id;
    if (path === file?.path) {
      setJumpTarget(line === undefined ? null : { path, line });
      setView("editor");
      return;
    }
    if (dirty && !window.confirm("Discard unsaved changes and open this file?")) return;
    const revision = ++fileRequest.current;
    try {
      const value = await invoke<string>("ide_read_file", { workspaceId, path });
      if (revision === fileRequest.current && current.current.workspace?.id === workspaceId) {
        setJumpTarget(line === undefined ? null : { path, line });
        loadDocument(path, value);
        setNotice("");
      }
    } catch (error) { if (revision === fileRequest.current) setNotice(message(error)); }
  }

  async function saveFile() {
    if (!workspace || !file || !dirty || saving || timeBusy || review.busy) return;
    const workspaceId = workspace.id;
    const { path, saved } = file;
    const text = source;
    const attribution = accepted?.path === path ? {
      ...accepted.attribution,
      title: accepted.source === text && accepted.original === saved ? accepted.attribution.title :
        accepted.attribution.title + " with editor changes"
    } : null;
    setSaving(true);
    setNotice("");
    try {
      await invoke("ide_save_file", { workspaceId, path, expected: saved, text, attribution });
      if (current.current.workspace?.id === workspaceId && current.current.file?.path === path) {
        setFile({ path, saved: text });
        setAccepted(null);
        setNotice(attribution ? "File saved and checkpoint recorded in Timeline." : "File saved.");
        if (radar.index) void radar.scan(false);
      }
    } catch (error) {
      setNotice(message(error));
    } finally {
      setSaving(false);
    }
  }

  function runProject(restart = false) {
    if (opening || timeBusy) return;
    void center.perform(async () => {
      const project = workspace ?? await openFolder();
      if (!project) return null;
      if (dirty) setNotice("Run uses saved files. Save your edits to include them.");
      return invoke<RunSnapshot>("run_start", { workspaceId: project.id, restart });
    });
  }

  function runCommand(command: "run_stop" | "run_clear") {
    void center.perform(() => invoke<RunSnapshot>(command));
  }

  function openProposal(next: Proposal) {
    setProposal(next);
    setKeep(new Set(buildHunks(next.original, next.source).map(hunk => hunk.id)));
    setFocused(null);
    setDiffKind("file");
    setView("diff");
  }

  function demoOverride() {
    openProposal({ original: source, source: runDemoOverride(source, instruction), origin: "demo",
      attribution: { prompt: instruction, title: "Apply preset override", local: true } });
  }

  function applyOverride() {
    if (view !== "diff" || !proposal || !willChange || selection === null) return;
    const partial = keptCount < hunks.length;
    const attribution = partial
      ? { ...proposal.attribution, title: `${proposal.attribution.title} (kept ${keptCount} of ${hunks.length} edits)` }
      : proposal.attribution;
    setHistory(items => [...items, { source, accepted }]);
    if (file) setAccepted({ path: file.path, source: selection, original: proposal.original, attribution });
    setSource(selection);
    setProposal(null);
    setView("editor");
    if (file) setNotice("Changes applied to the editor. Save to write them to disk.");
  }

  function undo() {
    const value = history.at(-1);
    if (value === undefined) return;
    setSource(value.source);
    setAccepted(value.accepted);
    setHistory(items => items.slice(0, -1));
    setProposal(null);
    setView("editor");
  }

  async function prepareFix() {
    if (!workspace || preparingFix) return;
    setPreparingFix(true);
    setNotice("");
    const attempt = ++fixRequest.current;
    try {
      const context = await invoke<FixContext>("prepare_fix", { workspaceId: workspace.id, path: file?.path ?? null, text: source });
      if (attempt !== fixRequest.current || current.current.workspace?.id !== context.workspaceId) return;
      if (dirty && context.target !== file?.path) {
        setNotice(`Save or discard your edits before opening the fix for ${context.target}.`);
        return;
      }
      setFixContext(context);
    } catch (error) {
      setNotice(message(error));
    } finally {
      setPreparingFix(false);
    }
  }

  function closeFix() {
    fixRequest.current++;
    setFixContext(null);
  }

  async function requestFix(apiKey: string) {
    const context = fixContext;
    if (!context) return;
    const original = context.files[0].text;
    const attempt = fixRequest.current;
    const result = await invoke<FixResult>("suggest_fix", { context, apiKey });
    if (attempt !== fixRequest.current) return;
    if (current.current.runId !== context.runId || current.current.workspace?.id !== context.workspaceId) {
      throw new Error("The run changed while preparing the fix.");
    }
    if (current.current.file?.path === context.target) {
      if (current.current.source !== original) throw new Error("The editor contents changed. Prepare the fix again.");
    } else {
      const disc = await invoke<string>("ide_read_file", { workspaceId: context.workspaceId, path: context.target });
      if (attempt !== fixRequest.current) return;
      if (disc !== original) throw new Error("The target file changed on disk. Prepare the fix again.");
      loadDocument(context.target, disc);
    }
    openProposal({ original, source: result.source, summary: result.summary, origin: "fix",
      attribution: { prompt: "Fix the error from the failed run", title: result.summary, local: false, runId: context.runId } });
    closeFix();
  }

  async function runAiFix() {
    if (aiLoading) return;
    const sent = source;
    const sentPath = file?.path ?? null;
    const sentWorkspace = workspace?.id ?? null;
    const prompt = aiInstruction.trim();
    const controller = new AbortController();
    aiRequest.current = controller;
    setAiLoading(true);
    setAiError(null);
    const result = await requestAiFix(
      { instruction: prompt, filename: basename, language, code: sent },
      { signal: controller.signal }
    );
    if (aiRequest.current !== controller) return;
    aiRequest.current = null;
    setAiLoading(false);
    if (!result.ok) {
      if (result.kind !== "aborted") setAiError(result.message);
      return;
    }
    const now = current.current;
    if (now.source !== sent || (now.file?.path ?? null) !== sentPath || (now.workspace?.id ?? null) !== sentWorkspace) {
      setAiError("The file changed while AI Fix was running. Run it again on the current file.");
      return;
    }
    setAiOpen(false);
    openProposal({ original: sent, source: result.code, origin: "ai",
      attribution: { prompt, title: `AI Fix: ${prompt.length > 72 ? prompt.slice(0, 69) + "..." : prompt}`, local: false } });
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

  function toggleHunk(id: number) {
    setKeep(previous => {
      const next = new Set(previous);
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

  useEffect(() => {
    if (!reviewing) diffEditor.current = null;
  }, [reviewing]);

  // Keyboard review: J/K move between hunks, X keeps or skips the focused one.
  const hunkKeys = useRef({ reviewing, hunks, focused, focusHunk, toggleHunk });
  hunkKeys.current = { reviewing, hunks, focused, focusHunk, toggleHunk };
  useEffect(() => {
    function onKey(event: KeyboardEvent) {
      const state = hunkKeys.current;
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

  // Ctrl+K / Cmd+K opens AI Fix from anywhere, including inside Monaco.
  const openAi = useRef<() => void>(() => undefined);
  openAi.current = () => {
    if (timeBusy || fixContext || review.draft) return;
    if (!(view === "editor" || (view === "diff" && !projectDiff))) setView("editor");
    setAiOpen(true);
  };
  useEffect(() => {
    function onAiKey(event: KeyboardEvent) {
      if ((event.ctrlKey || event.metaKey) && !event.altKey && !event.shiftKey && event.key.toLowerCase() === "k") {
        event.preventDefault();
        event.stopPropagation();
        openAi.current();
      }
    }
    window.addEventListener("keydown", onAiKey, true);
    return () => window.removeEventListener("keydown", onAiKey, true);
  }, []);

  useEffect(() => () => aiRequest.current?.abort(), []);

  // Ctrl+` toggles the terminal from anywhere, including inside Monaco.
  useEffect(() => {
    function onTerminalKey(event: KeyboardEvent) {
      if (!isToggleShortcut(event)) return;
      event.preventDefault();
      event.stopPropagation();
      setTerminalOpen(open => !open);
    }
    window.addEventListener("keydown", onTerminalKey, true);
    return () => window.removeEventListener("keydown", onTerminalKey, true);
  }, []);

  function showProjectDiff() {
    setDiffKind("project");
    setView("diff");
  }

  async function finishProject(approve: boolean) {
    const pending = review.proposal;
    if (!pending) return;
    const currentEdit = pending.edits.find(edit => edit.path === file?.path);
    if (approve && currentEdit && dirty) {
      setNotice("Save or discard your editor changes before applying this proposal.");
      return;
    }
    if (!await review.finish(approve)) return;
    setJumpTarget(null);
    if (approve) {
      if (currentEdit) loadDocument(currentEdit.path, currentEdit.after);
      else if (!file && pending.edits[0]) loadDocument(pending.edits[0].path, pending.edits[0].after);
      setNotice("Applied " + pending.edits.length + (pending.edits.length === 1 ? " file change." : " file changes."));
      void radar.scan(true);
      setView("editor");
    } else {
      setNotice("Project proposal rejected.");
      setView("radar");
    }
  }

  async function refreshAfterTimeShift(changes: Inspection["files"]) {
    const active = current.current;
    if (!active.workspace) return;
    const workspaceId = active.workspace.id;
    fileRequest.current++;
    const edited = changes.find(change => change.path === active.file?.path);
    try {
      const files = await invoke<FileEntry[]>("ide_list_files", { workspaceId, path: "" });
      if (current.current.workspace?.id !== workspaceId) return;
      setWorkspace({ ...active.workspace, files });
      setLevels({});
      if (edited && current.current.file?.path === active.file?.path) {
        if (edited.status === "deleted") {
          setFile(null);
          setSource(starterCode);
        } else {
          const text = await invoke<string>("ide_read_file", { workspaceId, path: edited.path });
          if (current.current.workspace?.id !== workspaceId || current.current.file?.path !== edited.path) return;
          setFile({ path: edited.path, saved: text });
          setSource(text);
        }
        setHistory([]);
        setAccepted(null);
        setProposal(null);
      }
      if (radar.index) void radar.scan(true);
    } catch (error) {
      setNotice("TimeShift applied the changes. Reopen the file to refresh the editor. " + message(error));
    }
  }

  const keys = useRef<(action: Shortcut | "save") => void>(() => undefined);
  const lastShortcut = useRef<{ action?: Shortcut | "save"; at: number }>({ at: 0 });
  keys.current = action => {
    if (fixContext || review.draft || review.busy || opening || timeBusy || (lastShortcut.current.action === action && Date.now() - lastShortcut.current.at < 170)) return;
    lastShortcut.current = { action, at: Date.now() };
    switch (action) {
      case "run": if (center.run.status !== "running") runProject(); break;
      case "restart": if (workspace) runProject(true); break;
      case "preview": setView("preview"); break;
      case "stop": if (center.run.status === "running") runCommand("run_stop"); break;
      case "save": void saveFile(); break;
    }
  };
  useEffect(() => {
    const handle = (event: KeyboardEvent) => {
      if (event.isComposing) return;
      const action = (event.ctrlKey || event.metaKey) && !event.shiftKey && !event.altKey && event.key.toLowerCase() === "s"
        ? "save" : shortcut(event);
      if (!action) return;
      event.preventDefault();
      event.stopPropagation();
      keys.current(action);
    };
    window.addEventListener("keydown", handle, true);
    let cancelled = false;
    let unlisten: (() => void) | undefined;
    if (native) {
      void listen<Shortcut>("run-center:shortcut", event => keys.current(event.payload))
        .then(remove => { if (cancelled) remove(); else unlisten = remove; })
        .catch(error => { if (!cancelled) setNotice(message(error)); });
    }
    return () => { cancelled = true; unlisten?.(); window.removeEventListener("keydown", handle, true); };
  }, [native]);

  return (
    <div className="app-shell">
      <aside className="sidebar">
        <div className="brand">
          <div className="brand-mark"><img src="/syntax-mark.png" width={34} height={34} alt="" /></div>
          <div><strong>SYNTAX</strong><span>// OVERRIDE</span></div>
        </div>
        <div className="sidebar-section project-section">
          <div className="project-heading"><p className="eyebrow">PROJECT</p>
            <button className="ghost" aria-keyshortcuts="Control+P Meta+P" title="Quick Open (Ctrl/Cmd+P)"
              disabled={opening || timeBusy || review.busy || !!fixContext || !!review.draft} onClick={() => setQuickOpen(true)}>Quick Open</button>
          </div>
          {workspace
            ? <p className="workspace-name" title={workspace.name}>{workspace.name}</p>
            : <button className="project-row active" onClick={() => setView("editor")}><span className="dot" /> playground.ts</button>}
          <button className="project-row open-folder" onClick={() => void openFolder()} disabled={opening || center.busy || review.busy || timeBusy}>+ Open folder</button>
          {workspace && <FileTree files={workspace.files} levels={levels} active={file?.path} onChoose={entry => void chooseFile(entry)} />}
        </div>
        <div className="sidebar-section sidebar-presets">
          <p className="eyebrow">SAVED OVERRIDES</p>
          <div className="preset-list">
            {presets.map(preset => <button className="preset" key={preset.name} onClick={() => setInstruction(preset.command)}
              title={preset.description}><span>{preset.name}</span><small>{preset.command}</small></button>)}
          </div>
        </div>
        <div className="sidebar-footer"><span>LOCAL WORKSPACE</span><i />Share code when you request an AI fix</div>
      </aside>

      {quickOpen && <QuickOpen {...fileIndex} onClose={() => setQuickOpen(false)} onOpen={path => {
        setQuickOpen(false);
        if (workspace) void openFile(path);
        else setView("editor");
      }} />}
      <main className={terminalOpen ? "workspace with-terminal" : "workspace"}>
        <header className="topbar">
          <div className="file-meta">
            <span className="ts-badge">{extension.toUpperCase().slice(0, 3) || "TXT"}</span>
            <div><strong title={file?.path}>{basename}{dirty ? " ●" : ""}</strong>
              <small>{source.split("\n").length} lines · {file ? workspace?.name : "demo workspace"}</small></div>
          </div>
          <div className="top-actions" aria-label="Editor toolbar">
            <button className="ghost" aria-pressed={view === "editor"} onClick={() => setView("editor")} disabled={timeBusy}>Editor</button>
            <button className="ghost" aria-pressed={view === "diff"} onClick={() => {
              if (!proposal && review.proposal) setDiffKind("project");
              if (proposal && !review.proposal) setDiffKind("file");
              setView("diff");
            }} disabled={timeBusy || (!proposal && !review.proposal)}>Diff</button>
            <button className="ghost" aria-pressed={view === "preview"} aria-keyshortcuts="Control+Shift+P" onClick={() => setView("preview")} disabled={timeBusy}>Preview</button>
            <button className="ghost radar-tab" aria-pressed={view === "radar"} onClick={() => setView("radar")} disabled={timeBusy}>Radar</button>
            <button className="ghost radar-tab" aria-pressed={view === "timeline"} onClick={() => setView("timeline")} disabled={timeBusy}>Timeline</button>
            <button className={aiOpen ? "ghost ai-fix-trigger active" : "ghost ai-fix-trigger"} onClick={() => openAi.current()}
              disabled={timeBusy} title="AI Fix (Ctrl+K)">AI Fix <kbd>Ctrl K</kbd></button>
            <button className={terminalOpen ? "ghost active" : "ghost"} aria-pressed={terminalOpen}
              onClick={() => setTerminalOpen(open => !open)} title="Toggle terminal (Ctrl+`)">Terminal</button>
            <button className="ghost" onClick={undo} disabled={!history.length || timeBusy}>Undo</button>
            {file && <button className="ghost" onClick={() => void saveFile()} disabled={!dirty || saving || review.busy || timeBusy}>Save</button>}
            <button className="project-run" aria-keyshortcuts="Control+Enter" title="Run project (Ctrl+Enter)"
              disabled={center.busy || opening || timeBusy || center.run.status === "running"} onClick={() => runProject()}>
              <span aria-hidden="true">▶</span> Run
            </button>
          </div>
        </header>

        {view === "preview" ? <RunPreview run={center.run} native={native} obscured={fixContext !== null || review.draft !== null || opening || quickOpen} /> :
          view === "timeline" ? <TimeShift key={workspace?.id ?? "starter"} workspace={workspace} language={fileLanguage}
            openFile={file?.path} dirty={dirty} saving={saving || review.busy} setBusy={setTimeBusy}
            openFolder={() => void openFolder().then(next => { if (next) setView("timeline"); })} applied={refreshAfterTimeShift} /> :
          view === "radar" ? <RadarView key={workspace?.id ?? "starter"} index={radar.index} scanning={radar.scanning}
            ready={workspace !== null} error={radar.error || review.error} opened={file?.path}
            instruction={radarInstruction} changeInstruction={setRadarInstruction}
            scan={() => void radar.scan()} openFolder={() => void openFolder().then(next => { if (next) setView("radar"); })}
            jump={location => void openFile(location.path, location.line)}
            generate={paths => void review.prepare(radarInstruction, paths)} generating={review.busy || review.tests?.status === "running"}
            openReview={review.proposal ? showProjectDiff : undefined}
            runFailure={center.run.workspaceId === workspace?.id ? center.run.failure : null} /> :
          view === "diff" && projectDiff ? <RadarDiff key={projectDiff.id} proposal={projectDiff} run={review.tests} busy={review.busy}
            language={fileLanguage} error={review.error} runTests={() => void review.manageTests("start")}
            stopTests={() => void review.manageTests("stop")} apply={() => void finishProject(true)} reject={() => void finishProject(false)} /> : (
          <section className={view === "editor" && problemsOpen ? "editor-frame with-problems" : "editor-frame"}>
            <div className="editor-toolbar"><div><span className="status-light" />{view === "diff" ? "OVERRIDE PREVIEW" : "LIVE EDITOR"}</div><div>{view === "editor" && <button className="ghost" aria-pressed={problemsOpen} onClick={() => setProblemsOpen(open => !open)}>Problems</button>}
              <span>{language}</span></div></div>
            <div className="editor-host">
              {reviewing && proposal && selection !== null ? (
                <div className="diff-layout">
                  <div className="diff-pane">
                    <DiffEditor height="100%" language={language} original={proposal.original} modified={selection}
                      onMount={editor => { diffEditor.current = editor; }}
                      theme="vs-dark" options={{ fontSize: 14, minimap: { enabled: false }, renderSideBySide: true, readOnly: true, smoothScrolling: true, padding: { top: 18 } }} />
                  </div>
                  <HunkPicker hunks={hunks} keep={keep} focused={focused} onToggle={toggleHunk} onFocus={focusHunk}
                    onKeepAll={() => setKeep(new Set(hunks.map(hunk => hunk.id)))} onSkipAll={() => setKeep(new Set())} />
                </div>
              ) : (
                <Editor height="100%" language={language} path={file?.path ?? "playground.ts"} value={source} onChange={value => setSource(value ?? "")}
                  onMount={(editor, monaco) => {
                    focusedEditor.current = editor;
                    setEditorApi({ editor, monaco });
                    editor.onDidDispose(() => setEditorApi(current => current?.editor === editor ? null : current));
                    if (jumpTarget && jumpTarget.path === file?.path) reveal(editor, jumpTarget.line);
                  }}
                  theme="vs-dark" options={{ fontSize: 14, minimap: { enabled: false }, smoothScrolling: true, cursorSmoothCaretAnimation: "on", padding: { top: 18 }, fontLigatures: true }} />
              )}
            </div>
            {view === "editor" && problemsOpen && editorApi && <Problems {...editorApi} filename={basename} />}
          </section>
        )}

        <div className="workspace-deck">
          {(view === "editor" || (view === "diff" && !projectDiff)) && (aiOpen ? (
            <AiFixPanel filename={basename} instruction={aiInstruction} loading={aiLoading} error={aiError}
              onInstructionChange={value => { setAiInstruction(value); if (aiError) setAiError(null); }}
              onSubmit={() => void runAiFix()} onCancel={cancelAiFix} onClose={closeAiFix} />
          ) : <section className="command-deck">
            <div className="command-head">
              <div><span className="slash">//</span><strong>OVERRIDE COMMAND</strong></div>
              <span className="mode-pill">{proposal?.origin === "ai" ? "SPEXCON CODE ASSIST" : proposal?.origin === "fix" ? "AI PROPOSAL" : "DEMO ENGINE"}</span>
            </div>
            <div className="command-row">
              <textarea aria-label="Override command" value={instruction} onChange={event => setInstruction(event.target.value)}
                placeholder="Describe what should change…" rows={2} />
              <button className="run-button" onClick={demoOverride}>RUN OVERRIDE</button>
            </div>
            {proposal && view === "diff" && <div className="review-bar">
              <div><strong>{!changed ? "No changes to apply"
                : keptCount === hunks.length ? (proposal.origin === "ai" ? "AI Fix ready" : "Override ready")
                : `Keeping ${keptCount} of ${hunks.length} edits`}</strong>
                <span>{!changed ? "Try another rule or edit the source."
                  : !willChange ? "Every edit is skipped. Keep at least one to apply."
                  : proposal.summary || "Review the diff before applying the change."}</span></div>
              <div className="review-actions">
                <button className="reject" onClick={() => { setProposal(null); setView("editor"); }}>Reject</button>
                <button className="apply" onClick={applyOverride} disabled={!willChange}>
                  {changed && keptCount < hunks.length ? `Apply ${keptCount} of ${hunks.length}` : "Apply changes"}</button>
              </div>
            </div>}
          </section>)}
          {notice && <p className="workspace-notice" role="status">{notice}</p>}
        </div>

        <TerminalPanel open={terminalOpen} height={terminalHeight} onHeightChange={setTerminalHeight}
          onHide={() => setTerminalOpen(false)} />

        <RunCenter run={center.run} visible={center.visible} busy={center.busy || opening || preparingFix} error={center.error}
          canRestart={workspace !== null} canFix={workspace?.id === center.run.workspaceId && center.run.status === "failed"}
          toggle={() => center.setVisible(v => !v)} stop={() => runCommand("run_stop")} restart={() => runProject(true)}
          clear={() => runCommand("run_clear")} fix={() => void prepareFix()} />
        {fixContext && <FixDialog context={fixContext} close={closeFix} submit={requestFix} />}
        {review.draft && <RadarDraft draft={review.draft} close={review.cancel} submit={async key => {
          if (await review.generate(key)) showProjectDiff();
        }} />}
      </main>
    </div>
  );
}
