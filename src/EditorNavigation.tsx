import { useEffect, useRef, useState } from "react";
import type { OnMount } from "@monaco-editor/react";
import type * as Monaco from "monaco-editor";
import { matchFiles } from "./navigation-model";

export type FileEntry = { name: string; path: string; directory: boolean };
export type EditorInstance = Parameters<OnMount>[0];

export function QuickOpen({ files, loading, incomplete, error, onClose, onOpen }: {
  files: string[];
  loading: boolean;
  incomplete: boolean;
  error: string;
  onClose: () => void;
  onOpen: (path: string) => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [query, setQuery] = useState("");
  const [active, setActive] = useState(0);
  const matches = matchFiles(files, query).slice(0, 50);
  const selected = Math.min(active, matches.length - 1);

  useEffect(() => {
    const element = dialog.current;
    element?.showModal();
    return () => element?.close();
  }, []);
  useEffect(() => {
    dialog.current?.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: "nearest" });
  }, [selected, query]);

  return <dialog ref={dialog} className="quick-open" aria-label="Quick Open" onCancel={onClose}
    onClick={event => { if (event.target === event.currentTarget) onClose(); }}>
    <div className="quick-open-content">
      <label htmlFor="quick-open-query">Quick Open</label>
      <input id="quick-open-query" autoFocus value={query} placeholder="Type a filename or path"
        role="combobox" aria-controls="quick-open-files" aria-expanded="true"
        aria-activedescendant={selected < 0 ? undefined : `quick-open-file-${selected}`}
        onChange={event => { setQuery(event.target.value); setActive(0); }}
        onKeyDown={event => {
          if (event.key === "ArrowDown" || event.key === "ArrowUp") {
            event.preventDefault();
            setActive(Math.max(0, Math.min(matches.length - 1, selected + (event.key === "ArrowDown" ? 1 : -1))));
          }
          if (event.key === "Enter" && selected >= 0) {
            event.preventDefault();
            onOpen(matches[selected]);
          }
        }} />
      <ul id="quick-open-files" role="listbox" aria-label="Files">
        {matches.map((path, index) => <li key={path} id={`quick-open-file-${index}`} role="option"
          aria-selected={index === selected} onMouseDown={event => event.preventDefault()} onClick={() => onOpen(path)}>{path}</li>)}
      </ul>
      <small role="status">{error || (loading ? "Indexing project files…" : matches.length ? "" : "No matching files")}
        {incomplete && " Only part of the workspace could be indexed."}</small>
    </div>
  </dialog>;
}

export function Problems({ editor, monaco, filename }: { editor: EditorInstance; monaco: typeof Monaco; filename: string }) {
  const [markers, setMarkers] = useState<Monaco.editor.IMarker[]>([]);
  useEffect(() => {
    const refresh = () => {
      const model = editor.getModel();
      setMarkers(model ? monaco.editor.getModelMarkers({ resource: model.uri })
        .sort((a, b) => b.severity - a.severity || a.startLineNumber - b.startLineNumber || a.startColumn - b.startColumn) : []);
    };
    refresh();
    const listeners = [editor.onDidChangeModel(refresh), monaco.editor.onDidChangeMarkers(uris => {
      if (uris.some(uri => uri.toString() === editor.getModel()?.uri.toString())) refresh();
    })];
    return () => listeners.forEach(listener => listener.dispose());
  }, [editor, monaco]);

  return <section className="editor-problems" aria-label="Problems in active file">
    <strong>{filename} · {markers.length} {markers.length === 1 ? "problem" : "problems"}</strong>
    {markers.length === 0 && <p>No diagnostics reported for this file.</p>}
    <ul>{markers.map((marker, index) => {
      const severity = monaco.MarkerSeverity[marker.severity];
      return <li key={index}><button onClick={() => {
        editor.setPosition({ lineNumber: marker.startLineNumber, column: marker.startColumn });
        editor.revealLineInCenter(marker.startLineNumber);
        editor.focus();
      }}>
        <span className={`problem-${severity.toLowerCase()}`}>{severity}</span>
        <span>{marker.message}</span><small>{marker.startLineNumber}:{marker.startColumn}</small>
      </button></li>;
    })}</ul>
  </section>;
}
