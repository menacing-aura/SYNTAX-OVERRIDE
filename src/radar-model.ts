export type FindingKind = "error" | "warning" | "todo" | "unused" | "duplicate";

export interface Location {
  path: string;
  line: number;
}

export interface Finding {
  kind: FindingKind;
  line: number;
  message: string;
  related: Location | null;
}

export interface RadarFile {
  path: string;
  symbols: { name: string; kind: string; line: number }[];
  imports: { request: string; line: number; target: string | null; external: boolean }[];
  findings: Finding[];
}

export interface RadarIndex {
  revision: number;
  files: RadarFile[];
  dependencies: { name: string; version: string; kind: string }[];
  skipped: number;
  limited: boolean;
}

export interface Draft {
  id: number;
  workspaceId: number;
  instruction: string;
  files: { path: string; text: string }[];
  omitted: string[];
}

export interface ProjectProposal {
  id: number;
  workspaceId: number;
  summary: string;
  edits: { path: string; before: string; after: string }[];
  testCommand: string | null;
}

export interface ImpactFile {
  file: RadarFile;
  depth: number;
  from: string | null;
  line: number;
}

export const MAX_CONTEXT_FILES = 8;

export const findingNames: Record<FindingKind, string> = {
  error: "Error", warning: "Warning", todo: "TODO", unused: "Possibly unused", duplicate: "Duplicate"
};

export function basename(path: string) {
  return path.split("/").at(-1) || path;
}

export function isTest(path: string) {
  return /(?:^|\/)(?:test|tests|__tests__)\//i.test(path) || /(?:^test_|[._](?:spec|test)\.|_test\.)/i.test(basename(path));
}

function queryScore(file: RadarFile, lower: string, words: Set<string>) {
  const name = basename(file.path).toLowerCase();
  if (lower.includes(file.path.toLowerCase()) || lower.includes(name)) return 8;
  if (words.has(name.replace(/\.[^.]+$/, ""))) return 4;
  return file.symbols.some(symbol => words.has(symbol.name.toLowerCase())) ? 2 : 0;
}

export function projectImpact(index: RadarIndex, instruction: string, selected?: string, opened?: string): ImpactFile[] {
  const byPath = new Map(index.files.map(file => [file.path, file]));
  const incoming = new Map<string, { file: RadarFile; line: number }[]>();
  for (const file of index.files) {
    for (const link of file.imports) {
      if (!link.target) continue;
      const dependents = incoming.get(link.target) || [];
      dependents.push({ file, line: link.line });
      incoming.set(link.target, dependents);
    }
  }
  const lower = instruction.toLowerCase();
  const words = new Set(lower.match(/[a-z\d_$-]+/g) || []);
  let named: RadarFile | undefined;
  let highest = 0;
  let connected: RadarFile | undefined;
  let mostLinks = 0;
  for (const file of index.files) {
    const score = queryScore(file, lower, words);
    const links = (incoming.get(file.path)?.length || 0) + file.imports.filter(link => link.target).length;
    if (score > highest || (score > 0 && score === highest && named && isTest(named.path) && !isTest(file.path))) {
      named = file;
      highest = score;
    }
    if (links > mostLinks) {
      mostLinks = links;
      connected = file;
    }
  }
  const root = (selected && byPath.get(selected)) || named || (opened && byPath.get(opened)) || connected || index.files[0];
  if (!root) return [];
  const impact: ImpactFile[] = [{ file: root, depth: 0, from: null, line: root.symbols[0]?.line ?? 1 }];
  const visited = new Set([root.path]);
  for (let i = 0; i < impact.length; i++) {
    const parent = impact[i];
    for (const link of incoming.get(parent.file.path) || []) {
      if (visited.has(link.file.path)) continue;
      visited.add(link.file.path);
      impact.push({ file: link.file, depth: parent.depth + 1, from: parent.file.path, line: link.line });
    }
  }
  return impact;
}

export function impactChain(impact: ImpactFile[]) {
  const leaf = impact.at(-1);
  if (!leaf) return [];
  const byPath = new Map(impact.map(item => [item.file.path, item]));
  const history: string[] = [];
  let step: ImpactFile | undefined = leaf;
  while (step) {
    history.unshift(basename(step.file.path));
    step = step.from ? byPath.get(step.from) : undefined;
  }
  return history;
}

export interface GraphNode {
  file: RadarFile;
  x: number;
  y: number;
  line: number;
  tone: "normal" | "dependency" | "warning" | "error";
  from: string | null;
  inbound: boolean;
}

export function layoutGraph(index: RadarIndex, impact: ImpactFile[]) {
  const width = 152;
  const height = 49;
  const root = impact[0];
  if (!root) return { width: 0, height: 0, nodeWidth: width, nodeHeight: height, nodes: [] as GraphNode[] };
  const maxNodes = 24;
  const byPath = new Map(index.files.map(file => [file.path, file]));
  const neighbors = new Set(impact.map(item => item.file.path));
  const imports: ImpactFile[] = [];
  for (const link of root.file.imports) {
    const target = link.target && byPath.get(link.target);
    if (target && !neighbors.has(target.path)) {
      neighbors.add(target.path);
      imports.push({ file: target, from: root.file.path, depth: -1, line: target.symbols[0]?.line ?? 1 });
    }
  }
  const columns = new Map<number, ImpactFile[]>();
  for (const node of [...imports.slice(0, 4), ...impact.slice(0, maxNodes)]) {
    const position = Math.min(node.depth, 5);
    const column = columns.get(position) || [];
    column.push(node);
    columns.set(position, column);
  }
  const graphHeight = Math.max(230, ...Array.from(columns.values(), column => column.length * 67 + 24));
  const nodes = Array.from(columns.values()).flatMap((column, x) => {
    return column.map((item, y): GraphNode => {
      const findings = item.file.findings;
      const tone = findings.some(finding => finding.kind === "error") ? "error" :
        findings.some(finding => ["warning", "unused", "duplicate"].includes(finding.kind)) ? "warning" :
        item.depth === 0 ? "normal" : "dependency";
      return {
        file: item.file, x: 22 + x * 182, y: (graphHeight - column.length * 67) / 2 + y * 67 + 9,
        line: item.line, tone, from: item.from, inbound: item.depth < 0
      };
    });
  });
  return { nodeWidth: width, nodeHeight: height, width: Math.max(22 * 2 + width, columns.size * 182 + 10), height: graphHeight, nodes };
}
