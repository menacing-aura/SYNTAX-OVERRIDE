import { invoke } from "@tauri-apps/api/core";
import Editor, { DiffEditor } from "@monaco-editor/react";
import { useEffect, useMemo, useState } from "react";
import { message } from "./run-model";
import type { Branch, Checkpoint, FileDiff, Inspection, Prepared, Recovery, View } from "./timeshift-model";

type Pane = "change" | "snapshot" | "compare";

interface Props {
  workspace: { id: number; name: string } | null;
  openFile?: string;
  dirty: boolean;
  saving: boolean;
  language: (path: string) => string;
  openFolder: () => void;
  applied: (changes: Inspection["files"]) => Promise<void>;
  setBusy: (busy: boolean) => void;
}

const date = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "short" });
const kinds = { override: "Override", restore: "Restore", undo: "Selective undo" } as const;
const panes = [["change", "Saved diff"], ["snapshot", "Preview state"], ["compare", "Compare"]] as const;
const diffOptions = { readOnly: true, originalEditable: false, renderSideBySide: true, fontSize: 13, minimap: { enabled: false } };

interface OpenInspection {
  view: View;
  result: Inspection;
  path: string;
}

interface OpenDiff {
  view: View;
  path: string;
  result: FileDiff;
}

function MetricBar({ inspection }: { inspection: Inspection }) {
  const model = inspection.metrics;
  return <div className="timeshift-metrics" aria-label="Comparison summary">
    <strong>{model.changedFiles} {model.changedFiles === 1 ? "file" : "files"} changed</strong>
    <span className="positive" aria-label={model.addedLines + " added lines"}>+{model.addedLines}</span>
    <span className="negative" aria-label={model.removedLines + " removed lines"}>−{model.removedLines}</span>
    {model.dependenciesAdded > 0 && <span>{model.dependenciesAdded} added {model.dependenciesAdded === 1 ? "dependency" : "dependencies"}</span>}
    {model.errorsFixed > 0 && <span className="positive">{model.errorsFixed} syntax {model.errorsFixed === 1 ? "error" : "errors"} fixed</span>}
    {model.errorsIntroduced > 0 && <span className="negative">{model.errorsIntroduced} new syntax {model.errorsIntroduced === 1 ? "error" : "errors"}</span>}
  </div>;
}

function Details({ entry }: { entry: Checkpoint }) {
  return <details className="timeshift-details">
    <summary>Checkpoint details</summary>
    <dl>
      <div><dt>Saved</dt><dd>{date.format(entry.timestamp)}</dd></div>
      {entry.model && <div><dt>Model</dt><dd>{entry.model}</dd></div>}
      {entry.prompt && <div><dt>Prompt</dt><dd>{entry.prompt}</dd></div>}
      {entry.kind === "override" && <div><dt>Proposal tests</dt><dd>{entry.tests?.status || "Pending"}
        {entry.tests?.command && <code>{entry.tests.command}</code>}</dd></div>}
      {entry.run && <div><dt>Run Center at save</dt><dd>{entry.run.status}{entry.run.command && <code>{entry.run.command}</code>}</dd></div>}
      {entry.affected.length > 0 && <div><dt>Estimated affected files</dt><dd>{entry.affected.join(", ")}</dd></div>}
    </dl>
  </details>;
}

export function TimeShift({ workspace, openFile, dirty, saving, language, openFolder, applied, setBusy }: Props) {
  const [entries, setEntries] = useState<Checkpoint[]>([]);
  const [current, setCurrent] = useState("");
  const [pane, setPane] = useState<Pane>("change");
  const [before, setBefore] = useState(false);
  const [from, setFrom] = useState("");
  const [to, setTo] = useState("");
  const [review, setReview] = useState<Prepared | null>(null);
  const [loadedInspection, setLoadedInspection] = useState<OpenInspection | null>(null);
  const [loadedDiff, setLoadedDiff] = useState<OpenDiff | null>(null);
  const [search, setSearch] = useState("");
  const [folderName, setFolderName] = useState("");
  const [branching, setBranching] = useState(false);
  const [loading, setLoading] = useState(Boolean(workspace));
  const [working, setWorking] = useState(false);
  const [error, setError] = useState("");
  const [notice, setNotice] = useState("");
  const workspaceId = workspace?.id;
  const entry = entries.find(item => item.id === current) ?? entries[0];

  function acceptEntries(list: Checkpoint[]) {
    setEntries(list);
    setCurrent(id => list.some(item => item.id === id) ? id : list[0]?.id ?? "");
    setFrom(id => list.some(item => item.id === id) ? id : list[1]?.id ?? list[0]?.id ?? "");
    setTo(id => list.some(item => item.id === id) ? id : list[0]?.id ?? "");
  }

  useEffect(() => {
    if (workspaceId === undefined) return;
    let stale = false;
    void invoke<Checkpoint[]>("timeshift_entries", { workspaceId }).then(items => {
      if (!stale) acceptEntries(items);
    }).catch(error => {
      if (!stale) setError(message(error));
    }).finally(() => {
      if (!stale) setLoading(false);
    });
    return () => { stale = true; };
  }, [workspaceId]);

  const source = useMemo<View | null>(() => {
    if (review) return { kind: "prepared", id: review.id };
    if (!entry) return null;
    if (pane === "compare") return from && to ? { kind: "compare", from, to } : null;
    if (pane === "snapshot") return { kind: "snapshot", id: entry.id, before };
    return { kind: "change", id: entry.id };
  }, [entry?.id, pane, from, to, before, review?.id]);

  const openInspection = loadedInspection?.view === source ? loadedInspection : null;
  const inspection = openInspection?.result;
  const selected = openInspection?.path ?? "";
  const diff = loadedDiff?.view === source && loadedDiff.path === selected ? loadedDiff.result : null;

  useEffect(() => {
    if (!source || workspaceId === undefined) return;
    function firstFile(view: View, result: Inspection) {
      setLoadedInspection({ view, result, path: result.files[0]?.path ?? "" });
    }
    if (source.kind === "prepared" && review) {
      firstFile(source, review.inspection);
      return;
    }
    let stale = false;
    void invoke<Inspection>("timeshift_inspect", { workspaceId, view: source }).then(model => {
      if (!stale) firstFile(source, model);
    }).catch(error => {
      if (!stale) setError(message(error));
    });
    return () => { stale = true; };
  }, [workspaceId, source]);

  useEffect(() => {
    if (!source || !selected || workspaceId === undefined) return;
    let stale = false;
    void invoke<FileDiff>("timeshift_file", { workspaceId, view: source, path: selected }).then(model => {
      if (!stale) setLoadedDiff({ view: source, path: selected, result: model });
    }).catch(error => {
      if (!stale) setError(message(error));
    });
    return () => { stale = true; };
  }, [source, selected, workspaceId]);

  async function action(task: () => Promise<void>) {
    if (working) return;
    setError("");
    setNotice("");
    setWorking(true);
    setBusy(true);
    try {
      await task();
    } catch (error) {
      setError(message(error));
    } finally {
      setWorking(false);
      setBusy(false);
    }
  }

  function pick(id: string) {
    setCurrent(id);
    setPane("change");
    setBefore(false);
    setReview(null);
    setBranching(false);
    setError("");
    setSearch("");
  }

  function switchPane(value: Pane) {
    setReview(null);
    setPane(value);
    setSearch("");
    setError("");
    if (value === "compare" && from === to && entries.length > 1) {
      setFrom(entries[1].id);
      setTo(entries[0].id);
    }
  }

  function prepare(recovery: Recovery) {
    if (!entry) return;
    void action(async () => {
      const plan = await invoke<Prepared>("timeshift_prepare", {
        workspaceId, id: entry.id, before: pane === "snapshot" && before, recovery,
      });
      setReview(plan);
      setSearch("");
    });
  }

  const hasDraftConflict = Boolean(dirty && openFile && review?.inspection.files.some(file => file.path === openFile));
  function approve() {
    if (!review || hasDraftConflict || saving) return;
    void action(async () => {
      const paths = await invoke<Inspection["files"]>("timeshift_apply", { workspaceId, id: review.id });
      setReview(null);
      setPane("change");
      await applied(paths);
      const list = await invoke<Checkpoint[]>("timeshift_entries", { workspaceId });
      acceptEntries(list);
      if (list.length) setCurrent(list[0].id);
      setNotice("Applied " + paths.length + " " + (paths.length === 1 ? "file change" : "file changes") + ". The previous state is saved in TimeShift.");
    });
  }

  function branch(event: React.FormEvent) {
    event.preventDefault();
    if (!entry || pane !== "snapshot") return;
    void action(async () => {
      const result = await invoke<Branch | null>("timeshift_branch", { workspaceId, id: entry.id, before, name: folderName.trim() });
      if (result) {
        setBranching(false);
        setFolderName("");
        setNotice("Created " + result.path + " with " + result.files + " " + (result.files === 1 ? "file" : "files") + ".");
      }
    });
  }

  const fileMatches = inspection?.files.filter(file => file.path.toLowerCase().includes(search.toLowerCase().trim())) ?? [];
  const readOnlySnapshot = source?.kind === "snapshot";

  return <section className="timeshift-pane" aria-label="TimeShift Timeline">
    <header className="radar-header timeshift-header">
      <div><h2><span className="radar-icon" aria-hidden="true">◷</span> TimeShift</h2>
        <p>{workspace ? workspace.name + " · " + entries.length + (entries.length === 1 ? " local checkpoint" : " local checkpoints") : "Open a project folder to see its checkpoints."}</p></div>
      {!workspace && <button className="project-run" type="button" onClick={openFolder}>Open project</button>}
      {workspace && <span className="timeshift-header-note">Stored on this device</span>}
    </header>
    {(error || notice) && <p role={error ? "alert" : "status"} className={error ? "radar-alert" : "timeshift-status"}>{error || notice}</p>}
    {workspace && !entries.length && !error && <div className="timeshift-empty">
      <h3>{loading ? "Loading Timeline…" : "No checkpoints yet"}</h3>
      {!loading && <p>Apply a Radar proposal or save an accepted file override to create a checkpoint.</p>}
    </div>}
    {entry && <div className="timeshift-layout">
      <aside className="timeshift-list" aria-label="Saved checkpoints">
        {entries.map(item => <button className="timeshift-event" type="button" key={item.id}
          aria-pressed={entry.id === item.id} disabled={working} onClick={() => pick(item.id)}>
          <span className="timeshift-event-mark" aria-hidden="true" />
          <span><small>{date.format(item.timestamp)}</small><strong>{item.title}</strong>
            <small>{item.interrupted ? "Interrupted write" : kinds[item.kind]} · {item.metrics.changedFiles} {item.metrics.changedFiles === 1 ? "file" : "files"}</small></span>
        </button>)}
      </aside>
      <div className="timeshift-content">
        <div className="timeshift-toprow">
          <div><h3>{review?.title ?? (pane === "compare" ? "Compare checkpoint states" : entry.title)}</h3>
            {entry.interrupted && !review && <p>This checkpoint records an interrupted write and the recovered on-disk state.</p>}</div>
          {!review && <div className="timeshift-switch" role="group" aria-label="Checkpoint view">
            {panes.map(([id, label]) => <button key={id} type="button" className="ghost radar-action" aria-pressed={pane === id}
              onClick={() => switchPane(id)} disabled={(id === "compare" && entries.length < 2) || working}>{label}</button>)}
          </div>}
        </div>
        {!review && pane !== "compare" && <Details entry={entry} />}
        {pane === "compare" && !review && <div className="timeshift-comparison">
          <label>From <select value={from} onChange={event => setFrom(event.target.value)}>
            {entries.map(item => <option key={item.id} value={item.id}>{item.title} · {date.format(item.timestamp)}</option>)}
          </select></label>
          <label>To <select value={to} onChange={event => setTo(event.target.value)}>
            {entries.map(item => <option key={item.id} value={item.id}>{item.title} · {date.format(item.timestamp)}</option>)}
          </select></label>
        </div>}
        {pane === "snapshot" && !review && <div className="timeshift-snapshot" role="group" aria-label="Snapshot moment">
          <button className="ghost radar-action" type="button" aria-pressed={before} onClick={() => setBefore(true)}>Before change</button>
          <button className="ghost radar-action" type="button" aria-pressed={!before} onClick={() => setBefore(false)}>After change</button>
          <span>{inspection?.files.length ?? 0} captured text files</span>
        </div>}
        {inspection && !readOnlySnapshot && <MetricBar inspection={inspection} />}
        {inspection?.limited && <p className="timeshift-scope">{review
          ? "This restore is limited to the captured files."
          : "This checkpoint covers a partial set of project files."}</p>}
        <div className="timeshift-diff-area">
          {inspection && inspection.files.length > 0 ? <>
            <aside className="timeshift-files" aria-label={readOnlySnapshot ? "Captured files" : "Changed files"}>
              <input type="search" aria-label="Find a checkpoint file" placeholder="Find a file" value={search} onChange={event => setSearch(event.target.value)} />
              <ul>{fileMatches.slice(0, 160).map(item => <li key={item.path}>
                <button type="button" className="radar-link" title={item.path} aria-pressed={selected === item.path}
                  onClick={() => openInspection && setLoadedInspection({ ...openInspection, path: item.path })}>
                  <span>{item.path}</span>{item.status !== "snapshot" && <small data-change={item.status}>{item.status}</small>}
                </button>
              </li>)}</ul>
              {fileMatches.length === 0 && <p>No matching files.</p>}
              {fileMatches.length > 160 && <p>Showing 160 of {fileMatches.length}. Search to narrow the list.</p>}
            </aside>
            <div className="timeshift-editor">
              <header><code>{selected}</code>{readOnlySnapshot ? <span>Read-only</span> : <span>{review ? "Current → Proposed" : "Before → After"}</span>}</header>
              <div className="timeshift-monaco">
                {diff && (readOnlySnapshot ?
                  <Editor height="100%" language={language(selected)} value={diff.after ?? ""} theme="vs-dark" options={diffOptions} /> :
                  <DiffEditor height="100%" language={language(selected)} original={diff.before ?? ""} modified={diff.after ?? ""}
                    theme="vs-dark" options={diffOptions} />)}
              </div>
            </div>
          </> : <div className="timeshift-empty"><p>{inspection ? readOnlySnapshot ? "This snapshot has no captured files." : "There are no file changes in this view." : "Loading checkpoint…"}</p></div>}
        </div>
        {review ? <footer className="timeshift-actions">
          {hasDraftConflict && <p>Save or discard your open file edits first.</p>}
          <button className="reject" type="button" onClick={() => setReview(null)} disabled={working}>Cancel review</button>
          <button className="apply" type="button" onClick={approve} disabled={working || saving || hasDraftConflict || review.inspection.files.length === 0}>
            {working ? "Applying…" : "Apply reviewed changes"}
          </button>
        </footer> : pane !== "compare" && <footer className="timeshift-actions">
          <button className="ghost radar-action" type="button" onClick={() => prepare("restore")} disabled={working || saving}>Review restore</button>
          <button className="ghost radar-action" type="button" onClick={() => prepare("undo")} disabled={working || saving}>Undo this change</button>
          {pane === "snapshot" && <button className="ghost radar-action" type="button" onClick={() => setBranching(value => !value)} disabled={working}>Branch from here</button>}
        </footer>}
        {pane === "snapshot" && branching && !review && <form className="timeshift-branch" onSubmit={branch}>
          <label htmlFor="experiment-name">Experiment folder</label>
          <input id="experiment-name" pattern="[A-Za-z0-9][A-Za-z0-9_-]*" maxLength={64} value={folderName}
            onChange={event => setFolderName(event.target.value)} placeholder="dashboard-experiment" required />
          <button className="apply" disabled={working || !folderName.trim()}>{working ? "Working…" : "Choose parent folder"}</button>
        </form>}
      </div>
    </div>}
  </section>;
}
