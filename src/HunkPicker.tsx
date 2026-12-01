import { type Hunk, hunkSummary } from "./hunks";

type Props = {
  hunks: readonly Hunk[];
  keep: ReadonlySet<number>;
  focused: number | null;
  onToggle: (id: number) => void;
  onFocus: (id: number) => void;
  onKeepAll: () => void;
  onSkipAll: () => void;
};

const PREVIEW_LINES = 3;

function preview(lines: readonly string[]) {
  const shown = lines.slice(0, PREVIEW_LINES);
  const more = lines.length - shown.length;
  return { shown, more };
}

export default function HunkPicker({ hunks, keep, focused, onToggle, onFocus, onKeepAll, onSkipAll }: Props) {
  const kept = hunks.filter((hunk) => keep.has(hunk.id)).length;

  return (
    <aside className="hunk-picker" aria-label="Hunk Picker">
      <div className="hunk-head">
        <div>
          <p className="eyebrow">HUNK PICKER</p>
          <strong>
            {kept}/{hunks.length} edits kept
          </strong>
        </div>
        <div className="hunk-bulk">
          <button className="ghost" onClick={onKeepAll} disabled={kept === hunks.length}>
            Keep all
          </button>
          <button className="ghost" onClick={onSkipAll} disabled={kept === 0}>
            Skip all
          </button>
        </div>
      </div>

      <div className="hunk-meter" aria-hidden="true">
        {hunks.map((hunk) => (
          <i key={hunk.id} className={keep.has(hunk.id) ? "on" : ""} />
        ))}
      </div>

      {hunks.length === 0 ? (
        <p className="hunk-empty">No line changes in this proposal.</p>
      ) : (
        <ol className="hunk-list">
          {hunks.map((hunk) => {
            const isKept = keep.has(hunk.id);
            const removed = preview(hunk.removed);
            const added = preview(hunk.added);
            return (
              <li key={hunk.id}>
                <div
                  className={["hunk-card", isKept ? "kept" : "skipped", focused === hunk.id ? "focused" : ""].join(" ")}
                  onClick={() => onFocus(hunk.id)}
                >
                  <div className="hunk-card-head">
                    <span className="hunk-loc">
                      #{hunk.id + 1} · L{hunk.originalStart}
                    </span>
                    <span className="hunk-size">{hunkSummary(hunk)}</span>
                    <button
                      className={isKept ? "hunk-toggle on" : "hunk-toggle"}
                      role="switch"
                      aria-checked={isKept}
                      aria-label={`${isKept ? "Skip" : "Keep"} edit ${hunk.id + 1} at line ${hunk.originalStart}`}
                      onClick={(event) => {
                        event.stopPropagation();
                        onFocus(hunk.id);
                        onToggle(hunk.id);
                      }}
                    >
                      {isKept ? "KEEP" : "SKIP"}
                    </button>
                  </div>
                  <pre className="hunk-lines">
                    {removed.shown.map((line, index) => (
                      <span key={"r" + index} className="del">
                        − {line || " "}
                      </span>
                    ))}
                    {removed.more > 0 && <span className="more">… {removed.more} more removed</span>}
                    {added.shown.map((line, index) => (
                      <span key={"a" + index} className="add">
                        + {line || " "}
                      </span>
                    ))}
                    {added.more > 0 && <span className="more">… {added.more} more added</span>}
                  </pre>
                </div>
              </li>
            );
          })}
        </ol>
      )}

      <p className="hunk-keys">
        <kbd>J</kbd> <kbd>K</kbd> move · <kbd>X</kbd> keep / skip · diff shows kept edits
      </p>
    </aside>
  );
}
