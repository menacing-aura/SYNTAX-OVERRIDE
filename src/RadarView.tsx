import { useMemo, useState } from "react";
import { basename, findingNames, impactChain, isTest, layoutGraph, MAX_CONTEXT_FILES, projectImpact, type FindingKind, type ImpactFile, type Location, type RadarIndex } from "./radar-model";

type Navigate = (location: Location) => void;

interface Props {
  index: RadarIndex | null;
  scanning: boolean;
  error: string;
  ready: boolean;
  opened?: string;
  instruction: string;
  changeInstruction: (text: string) => void;
  scan: () => void;
  openFolder: () => void;
  jump: Navigate;
  generate: (paths: string[]) => void;
  generating: boolean;
  openReview?: () => void;
  runFailure?: string | null;
}

function ProjectGraph({ index, impact, jump }: { index: RadarIndex; impact: ImpactFile[]; jump: Navigate }) {
  const graph = useMemo(() => layoutGraph(index, impact), [index, impact]);
  const positions = new Map(graph.nodes.map(node => [node.file.path, node]));
  return (
    <div className="radar-graph-scroll" role="region" aria-label="Dependency graph" tabIndex={0}>
      <div className="radar-graph" style={{ width: graph.width, height: graph.height }}>
        <svg width={graph.width} height={graph.height} viewBox={"0 0 " + graph.width + " " + graph.height} aria-hidden="true">
          <defs>
            <marker id="radar-arrow" viewBox="0 0 8 8" refX="7" refY="4" markerWidth="6" markerHeight="6" orient="auto-start-reverse">
              <path d="M 0 0 L 8 4 L 0 8 z" fill="#719cf6" />
            </marker>
          </defs>
          {graph.nodes.map(node => {
            const parent = node.from && positions.get(node.from);
            if (!parent) return null;
            const [start, end] = node.inbound ? [node, parent] : [parent, node];
            const x1 = start.x + graph.nodeWidth;
            const x2 = end.x;
            const y1 = start.y + graph.nodeHeight / 2;
            const y2 = end.y + graph.nodeHeight / 2;
            if (x1 >= x2) return <path className="radar-edge" key={node.file.path} d={"M " + x1 + " " + y1 + " C " + (x1 + 15) + " " + y1 + ", " + (x1 + 15) + " " + y2 + ", " + x1 + " " + y2} />;
            const middle = (x1 + x2) / 2;
            return <path className="radar-edge" key={node.file.path} markerEnd="url(#radar-arrow)" d={"M " + x1 + " " + y1 + " C " + middle + " " + y1 + ", " + middle + " " + y2 + ", " + (x2 - 3) + " " + y2} />;
          })}
        </svg>
        {graph.nodes.map(node => (
          <button key={node.file.path} className="radar-node" type="button" data-tone={node.tone}
            style={{ left: node.x, top: node.y, width: graph.nodeWidth, height: graph.nodeHeight }}
            aria-label={"Open " + node.file.path + " at line " + node.line}
            title={node.file.path + " · line " + node.line}
            onClick={() => jump({ path: node.file.path, line: node.line })}>
            <i aria-hidden="true" />
            <span><strong>{basename(node.file.path)}</strong>
              <small>{node.inbound ? "Imported" : node.from ? isTest(node.file.path) ? "Test" : "Affected" : "Focus file"}</small></span>
          </button>
        ))}
      </div>
    </div>
  );
}

const filters = [
  ["all", "All"], ["problems", "Errors & warnings"], ["todo", "TODO"], ["unused", "Unused"], ["duplicate", "Duplicates"]
] as const;

export function RadarView({ index, scanning, error, ready, opened, instruction, changeInstruction, scan, openFolder, jump, generate, generating, openReview, runFailure }: Props) {
  const [focus, setFocus] = useState<string>();
  const [filter, setFilter] = useState<(typeof filters)[number][0]>("all");
  const [search, setSearch] = useState("");
  const [selection, setSelection] = useState<{ root: string; paths: string[] }>();
  const impact = useMemo(() => index ? projectImpact(index, instruction, focus, opened) : [], [index, instruction, focus, opened]);
  const rootFile = impact[0]?.file;
  const root = rootFile?.path ?? "";
  const chain = impactChain(impact);
  const files = index?.files ?? [];
  const known = useMemo(() => new Set(index?.files.map(file => file.path)), [index]);
  const selected = selection?.root === root ? selection.paths.filter(path => known.has(path)) :
    impact.slice(0, MAX_CONTEXT_FILES).map(item => item.file.path);
  const issues = useMemo(() => index?.files.flatMap(file => file.findings.map(finding => ({ ...finding, path: file.path }))) ?? [], [index]);
  const results = issues.filter(issue => filter === "all" || issue.kind === filter || (filter === "problems" && ["error", "warning"].includes(issue.kind)));
  const fileMatches = files.filter(file => file.path.toLowerCase().includes(search.trim().toLowerCase()));
  const affectedTests = impact.filter(item => isTest(item.file.path)).length;

  function choose(path: string, checked: boolean) {
    setSelection({ root, paths: checked ? [...selected, path] : selected.filter(item => item !== path) });
  }

  return (
    <section className="radar-pane" aria-label="Override Radar">
      <header className="radar-header">
        <div><h2><span aria-hidden="true" className="radar-icon">◈</span> Override Radar</h2>
          <p>{index ? files.length + " files · " + issues.length + " findings · " + index.dependencies.length + " declared packages" : "Map your project and see what a change could affect."}</p></div>
        <div className="radar-header-actions">
          {openReview && <button className="ghost radar-action" type="button" onClick={openReview}>Open proposal</button>}
          {ready ? <button className="project-run" type="button" onClick={scan} disabled={scanning}>{scanning ? "Scanning…" : index ? "Rescan Project" : "Scan Project"}</button>
            : <button className="project-run" type="button" onClick={openFolder}>Open project</button>}
        </div>
      </header>
      <div className="radar-body">
        {error && <p className="radar-alert" role="alert">{error}</p>}
        {runFailure && <p className="radar-alert"><strong>Latest project run</strong> {runFailure}</p>}
        {index && (index.skipped > 0 || index.limited) && <p className="radar-scan-note">{index.skipped > 0 ? index.skipped + " files were skipped due to size, permissions, or file type. " : ""}{index.limited ? "The scan reached its project size limit." : ""}</p>}
        {index && !files.length && <p className="radar-scan-note">No indexed source files were found in this folder.</p>}
        {index && rootFile && (
          <>
            <div className="radar-compose">
              <label htmlFor="radar-instruction">Proposed change</label>
              <div>
                <input id="radar-instruction" value={instruction} maxLength={3000}
                  onChange={event => { setFocus(undefined); changeInstruction(event.target.value); }}
                  placeholder="Describe a change, file, or symbol" />
                <button className="apply" type="button" disabled={generating || !instruction.trim() || !selected.length}
                  onClick={() => generate(selected)}>{generating ? "Preparing…" : "Generate Override"}</button>
              </div>
            </div>
            <div className="radar-analysis">
              <section className="radar-card radar-impact" aria-labelledby="radar-impact-title">
                <div className="radar-card-title">
                  <h3 id="radar-impact-title">Estimated impact</h3>
                  <span>{impact.length} {impact.length === 1 ? "file" : "files"} · {affectedTests} {affectedTests === 1 ? "test" : "tests"}</span>
                </div>
                <p className="radar-chain" title={chain.join(" → ")}>{chain.join(" → ")}</p>
                <ProjectGraph index={index} impact={impact} jump={jump} />
                <div className="radar-legend" aria-label="Node colors">
                  {([["normal", "Focus"], ["dependency", "Dependency"], ["warning", "Warning"], ["error", "Error"]] as const).map(([tone, label]) =>
                    <span key={tone}><i data-tone={tone} />{label}</span>)}
                </div>
                {impact.length > 24 && <p className="radar-scan-note">The graph shows the nearest 24 affected files.</p>}
              </section>

              <section className="radar-card radar-symbols" aria-labelledby="radar-symbol-title">
                <div className="radar-card-title"><h3 id="radar-symbol-title">{basename(root)}</h3><span title={root}>{root}</span></div>
                <h4>Symbols</h4>
                <ul className="radar-list">{rootFile.symbols.slice(0, 35).map((symbol, i) =>
                  <li key={symbol.name + symbol.line + i}><button className="radar-link" onClick={() => jump({ path: root, line: symbol.line })}>
                    <span>{symbol.name}</span><small>{symbol.kind} · {symbol.line}</small></button></li>
                )}</ul>
                {rootFile.symbols.length === 0 && <p>No indexed symbols.</p>}
                <h4>Imports</h4>
                <ul className="radar-list">{rootFile.imports.slice(0, 35).map((link, i) =>
                  <li key={link.request + link.line + i}><button className="radar-link"
                    onClick={() => jump(link.target ? { path: link.target, line: 1 } : { path: root, line: link.line })}>
                    <span>{link.request}</span><small>{link.target ? "Local" : link.external ? "External" : "Unresolved"}</small>
                  </button></li>
                )}</ul>
                {rootFile.imports.length === 0 && <p>No imports.</p>}
              </section>
            </div>

            <div className="radar-analysis radar-details">
              <section className="radar-card">
                <div className="radar-card-title"><h3>Findings</h3><span title="Unused code and duplicates are static-analysis estimates.">{results.length} shown by filter</span></div>
                <div className="radar-filters" role="group" aria-label="Finding filters">
                  {filters.map(([value, label]) => <button className="ghost" key={value} aria-pressed={filter === value}
                    onClick={() => setFilter(value)}>{label}</button>)}
                </div>
                {results.length ? <ul className="radar-list radar-issues">{results.slice(0, 120).map((issue, i) => (
                  <li key={issue.path + issue.line + i}>
                    <button type="button" className="radar-link radar-finding" onClick={() => jump({ path: issue.path, line: issue.line })}>
                      <span><b data-kind={issue.kind as FindingKind}>{findingNames[issue.kind]}</b> {issue.message}</span>
                      <small>{basename(issue.path)}:{issue.line}</small>
                    </button>
                    {issue.related && <button className="radar-link radar-related" onClick={() => jump(issue.related!)}>
                      Original in {issue.related.path}:{issue.related.line}
                    </button>}
                  </li>
                ))}</ul> : <p>No findings in this filter.</p>}
                {results.length > 120 && <p className="radar-scan-note">Showing the first 120 findings.</p>}
              </section>

              <section className="radar-card" aria-label="Project files and AI context">
                <div className="radar-card-title"><h3>Project files</h3><span>{selected.length}/{MAX_CONTEXT_FILES} selected for AI</span></div>
                <input type="search" aria-label="Search project files" placeholder="Find a file" value={search} onChange={event => setSearch(event.target.value)} />
                <ul className="radar-list radar-files">{fileMatches.slice(0, 100).map(file => (
                  <li key={file.path}>
                    <label title={"Share " + file.path}>
                      <input type="checkbox" aria-label={"Share " + file.path} checked={selected.includes(file.path)}
                        disabled={!selected.includes(file.path) && selected.length >= MAX_CONTEXT_FILES}
                        onChange={event => choose(file.path, event.target.checked)} />
                    </label>
                    <button type="button" className="radar-link" title={file.path} onClick={() => jump({ path: file.path, line: 1 })}>
                      <span>{file.path}</span>
                    </button>
                    <button type="button" className="ghost" aria-label={"Map " + file.path} onClick={() => setFocus(file.path)}>Map</button>
                  </li>
                ))}</ul>
                {fileMatches.length === 0 && <p>No matching files.</p>}
                {fileMatches.length > 100 && <p className="radar-scan-note">Search to narrow {fileMatches.length} matches.</p>}
              </section>
            </div>

            {index.dependencies.length > 0 && <details className="radar-card radar-dependencies">
              <summary>Declared dependencies <span>{index.dependencies.length}</span></summary>
              <ul className="radar-list">{index.dependencies.map((dependency, i) =>
                <li key={dependency.name + i}><strong>{dependency.name}</strong><code>{dependency.version}</code><small>{dependency.kind}</small></li>
              )}</ul>
            </details>}
          </>
        )}
      </div>
    </section>
  );
}
