import { invoke } from "@tauri-apps/api/core";
import { useEffect, useRef, useState } from "react";
import { idleRun, message, sameRun, type RunSnapshot } from "./run-model";

export function useRunCenter(native: boolean) {
  const [run, setRun] = useState(idleRun);
  const [visible, setVisible] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const epoch = useRef(0);
  const pending = useRef(false);

  useEffect(() => {
    if (!native) return;
    let cancelled = false;
    let timer: ReturnType<typeof setTimeout>;
    async function poll() {
      const requestEpoch = epoch.current;
      try {
        if (!pending.current) {
          const next = await invoke<RunSnapshot>("run_snapshot");
          if (!cancelled && requestEpoch === epoch.current) {
            setRun(previous => sameRun(previous, next) ? previous : next);
          }
        }
      } catch (error) {
        if (!cancelled && requestEpoch === epoch.current) setError(message(error));
      } finally {
        if (!cancelled) timer = setTimeout(poll, 400);
      }
    }
    void poll();
    return () => { cancelled = true; clearTimeout(timer); };
  }, [native]);

  useEffect(() => {
    if (run.status === "failed") setVisible(true);
  }, [run.runId, run.status]);

  async function perform(action: () => Promise<RunSnapshot | null>) {
    if (pending.current) return;
    setVisible(true);
    setError("");
    if (!native) {
      setError("Open the desktop app to run local projects.");
      return;
    }
    epoch.current++;
    pending.current = true;
    setBusy(true);
    try {
      const result = await action();
      if (result) setRun(result);
    } catch (error) {
      setError(message(error));
    } finally {
      pending.current = false;
      setBusy(false);
    }
  }

  return { run, visible, setVisible, busy, error, perform };
}
