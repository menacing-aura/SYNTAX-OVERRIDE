// Hunk Picker model: split an override proposal into independent hunks so the
// user can keep some edits and skip others before anything touches the source.
// Pure functions only, so the model runs the same in the app and in node tests.

export type Hunk = {
  /** Stable index of the hunk inside its proposal (0-based). */
  id: number;
  /** 1-based line in the original where the hunk starts (insertions point at the next line). */
  originalStart: number;
  /** 1-based line in the full proposal where the hunk starts. */
  proposedStart: number;
  /** Lines the hunk removes from the original. */
  removed: string[];
  /** Lines the hunk adds in their place. */
  added: string[];
  /** Up to two unchanged original lines right before the hunk, for orientation. */
  context: string[];
};

type Op = { kind: "equal" | "remove" | "add"; line: string };

/** Above this many cells the middle section is treated as one hunk instead of diffed line by line. */
const MAX_CELLS = 4_000_000;

export function splitLines(text: string): string[] {
  return text.split("\n");
}

/** Line diff via longest common subsequence, after trimming the shared prefix and suffix. */
export function diffLines(original: string[], proposed: string[]): Op[] {
  let start = 0;
  while (start < original.length && start < proposed.length && original[start] === proposed[start]) start++;

  let endA = original.length;
  let endB = proposed.length;
  while (endA > start && endB > start && original[endA - 1] === proposed[endB - 1]) {
    endA--;
    endB--;
  }

  const ops: Op[] = original.slice(0, start).map((line) => ({ kind: "equal", line }));
  const a = original.slice(start, endA);
  const b = proposed.slice(start, endB);

  if (a.length * b.length > MAX_CELLS) {
    for (const line of a) ops.push({ kind: "remove", line });
    for (const line of b) ops.push({ kind: "add", line });
  } else {
    // lcs[i][j] = LCS length of a[i..] and b[j..], stored row-major.
    const width = b.length + 1;
    const lcs = new Uint32Array((a.length + 1) * width);
    for (let i = a.length - 1; i >= 0; i--) {
      for (let j = b.length - 1; j >= 0; j--) {
        lcs[i * width + j] =
          a[i] === b[j]
            ? lcs[(i + 1) * width + j + 1] + 1
            : Math.max(lcs[(i + 1) * width + j], lcs[i * width + j + 1]);
      }
    }
    let i = 0;
    let j = 0;
    while (i < a.length || j < b.length) {
      if (i < a.length && j < b.length && a[i] === b[j]) {
        ops.push({ kind: "equal", line: a[i++] });
        j++;
      } else if (j < b.length && (i === a.length || lcs[i * width + j + 1] >= lcs[(i + 1) * width + j])) {
        ops.push({ kind: "add", line: b[j++] });
      } else {
        ops.push({ kind: "remove", line: a[i++] });
      }
    }
    // Present each change block as removals followed by additions.
    normalizeBlocks(ops, start);
  }

  for (const line of original.slice(endA)) ops.push({ kind: "equal", line });
  return ops;
}

function normalizeBlocks(ops: Op[], from: number) {
  let i = from;
  while (i < ops.length) {
    if (ops[i].kind === "equal") {
      i++;
      continue;
    }
    let end = i;
    while (end < ops.length && ops[end].kind !== "equal") end++;
    const block = ops.slice(i, end);
    const sorted = [...block.filter((op) => op.kind === "remove"), ...block.filter((op) => op.kind === "add")];
    ops.splice(i, block.length, ...sorted);
    i = end;
  }
}

/**
 * Group a proposal's changes into hunks. A run of consecutive changed lines is
 * split further when its lines pair up as separate edits (a rewritten line next
 * to a deleted one), so each edit can be kept or skipped on its own.
 */
export function buildHunks(original: string, proposal: string): Hunk[] {
  const ops = diffLines(splitLines(original), splitLines(proposal));
  const hunks: Hunk[] = [];
  let lineA = 1;
  let lineB = 1;
  const recent: string[] = [];
  let i = 0;

  while (i < ops.length) {
    if (ops[i].kind === "equal") {
      recent.push(ops[i].line);
      if (recent.length > 2) recent.shift();
      lineA++;
      lineB++;
      i++;
      continue;
    }
    const removed: string[] = [];
    const added: string[] = [];
    while (i < ops.length && ops[i].kind !== "equal") {
      (ops[i].kind === "remove" ? removed : added).push(ops[i].line);
      i++;
    }
    let context = [...recent];
    for (const part of splitBlock(removed, added)) {
      hunks.push({
        id: hunks.length,
        originalStart: lineA + part.a,
        proposedStart: lineB + part.b,
        removed: part.removed,
        added: part.added,
        context
      });
      context = [];
    }
    lineA += removed.length;
    lineB += added.length;
  }
  return hunks;
}

type Part = { a: number; b: number; removed: string[]; added: string[] };

/** Largest block that is aligned line by line; bigger blocks stay one hunk. */
const MAX_BLOCK_CELLS = 40_000;
const PAIR_THRESHOLD = 0.5;

/**
 * Split one change block into ordered parts. Removed and added lines that look
 * alike are paired as one-line rewrites; the lines between pairs form their own
 * parts. Parts stay in order and never overlap, so any subset composes cleanly.
 */
function splitBlock(removed: string[], added: string[]): Part[] {
  if (!removed.length || !added.length || removed.length * added.length > MAX_BLOCK_CELLS) {
    return [{ a: 0, b: 0, removed, added }];
  }
  const n = removed.length;
  const m = added.length;
  const width = m + 1;
  const score = new Float64Array((n + 1) * width);
  const sim = (r: number, c: number) => similarity(removed[r], added[c]);
  for (let r = n - 1; r >= 0; r--) {
    for (let c = m - 1; c >= 0; c--) {
      const s = sim(r, c);
      const pair = s >= PAIR_THRESHOLD ? score[(r + 1) * width + c + 1] + s : -1;
      score[r * width + c] = Math.max(pair, score[(r + 1) * width + c], score[r * width + c + 1]);
    }
  }

  const parts: Part[] = [];
  let pending: Part | null = null;
  const flush = () => {
    if (pending) parts.push(pending);
    pending = null;
  };
  let r = 0;
  let c = 0;
  while (r < n || c < m) {
    const s = r < n && c < m ? sim(r, c) : 0;
    if (r < n && c < m && s >= PAIR_THRESHOLD && score[r * width + c] === score[(r + 1) * width + c + 1] + s) {
      flush();
      parts.push({ a: r, b: c, removed: [removed[r]], added: [added[c]] });
      r++;
      c++;
      continue;
    }
    pending ??= { a: r, b: c, removed: [], added: [] };
    if (r < n && (c === m || score[r * width + c] === score[(r + 1) * width + c])) {
      pending.removed.push(removed[r++]);
    } else {
      pending.added.push(added[c++]);
    }
  }
  flush();
  return parts;
}

/** Dice coefficient over character bigrams of the trimmed lines (0..1). */
export function similarity(left: string, right: string): number {
  const a = left.trim();
  const b = right.trim();
  if (a === b) return 1;
  if (a.length < 2 || b.length < 2) return 0;
  const grams = new Map<string, number>();
  for (let i = 0; i < a.length - 1; i++) {
    const gram = a.slice(i, i + 2);
    grams.set(gram, (grams.get(gram) ?? 0) + 1);
  }
  let shared = 0;
  for (let i = 0; i < b.length - 1; i++) {
    const gram = b.slice(i, i + 2);
    const count = grams.get(gram) ?? 0;
    if (count > 0) {
      shared++;
      grams.set(gram, count - 1);
    }
  }
  return (2 * shared) / (a.length - 1 + b.length - 1);
}

/** Rebuild the source with only the kept hunks applied. Skipped hunks leave the original lines as they were. */
export function composeSelection(original: string, hunks: readonly Hunk[], keep: ReadonlySet<number>): string {
  const lines = splitLines(original);
  const out: string[] = [];
  let cursor = 0; // 0-based index into the original lines
  for (const hunk of hunks) {
    const start = hunk.originalStart - 1;
    out.push(...lines.slice(cursor, start));
    out.push(...(keep.has(hunk.id) ? hunk.added : hunk.removed));
    cursor = start + hunk.removed.length;
  }
  out.push(...lines.slice(cursor));
  return out.join("\n");
}

/** Line in the composed result where a hunk lands, so the diff view can jump to it. */
export function composedLine(hunks: readonly Hunk[], keep: ReadonlySet<number>, id: number): number {
  let shift = 0;
  for (const hunk of hunks) {
    if (hunk.id === id) return Math.max(1, hunk.originalStart + shift);
    if (keep.has(hunk.id)) shift += hunk.added.length - hunk.removed.length;
  }
  return 1;
}

export function hunkSummary(hunk: Hunk): string {
  if (!hunk.removed.length) return `+${hunk.added.length}`;
  if (!hunk.added.length) return `−${hunk.removed.length}`;
  return `−${hunk.removed.length} +${hunk.added.length}`;
}
