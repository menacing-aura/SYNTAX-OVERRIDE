export interface Metrics {
  addedLines: number;
  removedLines: number;
  changedFiles: number;
  dependenciesAdded: number;
  errorsFixed: number;
  errorsIntroduced: number;
}

export interface Outcome {
  status: string;
  command: string | null;
}

export interface Checkpoint {
  id: string;
  timestamp: number;
  kind: "override" | "restore" | "undo";
  title: string;
  prompt: string | null;
  model: string | null;
  tests: Outcome | null;
  run: Outcome | null;
  affected: string[];
  metrics: Metrics;
  limited: boolean;
  interrupted: boolean;
}

export type View =
  | { kind: "change"; id: string }
  | { kind: "snapshot"; id: string; before: boolean }
  | { kind: "compare"; from: string; to: string }
  | { kind: "prepared"; id: string };

export type Recovery = "restore" | "undo";
export type FileStatus = "added" | "deleted" | "modified" | "snapshot";

export interface Inspection {
  files: { path: string; status: FileStatus }[];
  metrics: Metrics;
  limited: boolean;
}

export interface FileDiff {
  before: string | null;
  after: string | null;
}

export interface Prepared {
  id: string;
  title: string;
  inspection: Inspection;
}

export interface Branch {
  path: string;
  files: number;
  limited: boolean;
}

export interface Attribution {
  prompt: string;
  title: string;
  local: boolean;
  runId?: number;
}
