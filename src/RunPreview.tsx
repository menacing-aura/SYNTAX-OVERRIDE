import { invoke } from "@tauri-apps/api/core";
import { useEffect, useRef, useState } from "react";
import { devices, message, previewSource, type Device, type RunSnapshot } from "./run-model";

let sequence = 0;

export function RunPreview({ run, native, obscured }: { run: RunSnapshot; native: boolean; obscured: boolean }) {
  const [device, setDevice] = useState<Device>("desktop");
  const [error, setError] = useState("");
  const slot = useRef<HTMLDivElement>(null);
  const url = previewSource(run);
  const id = run.runId;

  useEffect(() => {
    if (!native) return;
    let disposed = false;
    let frame = 0;
    const sync = (bounds: { x: number; y: number; width: number; height: number } | null) =>
      invoke("preview_sync", { runId: id, sequence: ++sequence, bounds });
    function measure() {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(() => {
        const box = slot.current?.getBoundingClientRect();
        const bounds = !box || obscured || !url || box.width < 1 || box.height < 1 ? null :
          { x: box.x, y: box.y, width: box.width, height: box.height };
        void sync(bounds).then(() => { if (!disposed) setError(""); })
          .catch(error => { if (!disposed) setError(message(error)); });
      });
    }
    const observer = new ResizeObserver(measure);
    if (slot.current) observer.observe(slot.current);
    window.addEventListener("resize", measure);
    measure();
    return () => {
      disposed = true;
      observer.disconnect();
      window.removeEventListener("resize", measure);
      cancelAnimationFrame(frame);
      void sync(null).catch(() => undefined);
    };
  }, [native, obscured, url, id, device]);

  async function action(command: "preview_refresh" | "preview_open_browser") {
    setError("");
    try {
      await invoke(command, { runId: id });
    } catch (error) {
      setError(message(error));
    }
  }

  return (
    <section className="preview-pane" aria-label="Live preview">
      <div className="preview-toolbar">
        <div className="preview-devices" role="group" aria-label="Preview size">
          {(Object.keys(devices) as Device[]).map(size => (
            <button className="ghost" key={size} type="button" aria-pressed={size === device} onClick={() => setDevice(size)}>
              {devices[size].label}
            </button>
          ))}
        </div>
        <span className="preview-address" title={url ?? ""}>{url ?? "Local preview"}</span>
        <div className="preview-actions">
          <button className="ghost" type="button" disabled={!url || !native} onClick={() => void action("preview_refresh")}>Refresh</button>
          <button className="ghost" type="button" disabled={!url || !native} onClick={() => void action("preview_open_browser")}>Open in browser <span aria-hidden="true">↗︎</span></button>
        </div>
      </div>
      {error && <p className="preview-error" role="alert">{error}</p>}
      <div className="preview-canvas">
        {url && native ? <div className="preview-slot" style={{ width: devices[device].width ?? "100%" }} ref={slot} /> : (
          <div className="preview-empty">
            <span aria-hidden="true">［ ⁄ ］</span>
            <h2>{run.status === "running" ? "Waiting for a local server" : "Live Preview"}</h2>
            <p>{run.status === "running"
              ? "The preview opens when your project starts a local web server."
              : run.status === "failed" ? "See the error in the Run Center below." : "Open a project folder and choose Run."}</p>
          </div>
        )}
      </div>
    </section>
  );
}
