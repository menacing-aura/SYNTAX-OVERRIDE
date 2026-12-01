import { invoke } from "@tauri-apps/api/core";
import { useEffect, useRef, useState } from "react";
import type { Draft, ProjectProposal, RadarIndex } from "./radar-model";
import { message, sameRun, type RunSnapshot } from "./run-model";

export function useRadar(workspaceId: number | undefined, visible: boolean) {
  const [data, setData] = useState<{ workspaceId: number; index: RadarIndex } | null>(null);
  const [scanning, setScanning] = useState(false);
  const [error, setError] = useState("");
  const pending = useRef<number | undefined>(undefined);
  const active = useRef(workspaceId);
  active.current = workspaceId;
  const index = data?.workspaceId === workspaceId ? data?.index ?? null : null;
  const revision = useRef(index?.revision);
  revision.current = index?.revision;

  async function scan(force = true) {
    if (workspaceId === undefined || pending.current === workspaceId) return;
    pending.current = workspaceId;
    if (force) setScanning(true);
    if (force) setError("");
    try {
      const result = await invoke<RadarIndex | null>("radar_scan", { workspaceId, previous: revision.current ?? null, force });
      if (active.current === workspaceId) {
        if (result) setData({ workspaceId, index: result });
        setError("");
      }
    } catch (error) {
      if (active.current === workspaceId) setError(message(error));
    } finally {
      if (pending.current === workspaceId) pending.current = undefined;
      if (active.current === workspaceId) setScanning(false);
    }
  }

  const refresh = useRef(scan);
  refresh.current = scan;
  useEffect(() => {
    setScanning(false);
    setError("");
  }, [workspaceId]);

  useEffect(() => {
    if (!visible || !index) return;
    void refresh.current(false);
    const timer = window.setInterval(() => { void refresh.current(false); }, 4500);
    return () => window.clearInterval(timer);
  }, [visible, Boolean(index), workspaceId]);

  return { index, scanning, error, scan };
}

export function useProjectReview(workspaceId: number | undefined) {
  const [draft, setDraft] = useState<Draft | null>(null);
  const [proposal, setProposal] = useState<ProjectProposal | null>(null);
  const [tests, setTests] = useState<RunSnapshot | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const active = useRef(workspaceId);
  const request = useRef(0);
  const operation = useRef<number | undefined>(undefined);
  active.current = workspaceId;
  const currentDraft = draft?.workspaceId === workspaceId ? draft : null;
  const currentProposal = proposal?.workspaceId === workspaceId ? proposal : null;

  useEffect(() => {
    setDraft(null);
    setProposal(null);
    setTests(null);
    setBusy(false);
    setError("");
  }, [workspaceId]);

  async function perform<T>(action: (workspaceId: number) => Promise<T>): Promise<T | undefined> {
    if (workspaceId === undefined || operation.current === workspaceId) return;
    operation.current = workspaceId;
    setBusy(true);
    setError("");
    try {
      const value = await action(workspaceId);
      if (active.current === workspaceId) return value;
    } catch (error) {
      if (active.current === workspaceId) setError(message(error));
    } finally {
      if (operation.current === workspaceId) operation.current = undefined;
      if (active.current === workspaceId) setBusy(false);
    }
  }

  async function prepare(instruction: string, paths: string[]) {
    const value = await perform(id => invoke<Draft>("radar_prepare", { workspaceId: id, instruction, paths }));
    if (value) setDraft(value);
  }

  function cancel() {
    request.current++;
    if (currentDraft) {
      void invoke("radar_cancel", { workspaceId: currentDraft.workspaceId, id: currentDraft.id }).catch(() => undefined);
    }
    setDraft(null);
  }

  async function generate(apiKey: string) {
    if (!currentDraft) return false;
    const guard = ++request.current;
    const { workspaceId, id } = currentDraft;
    const value = await invoke<ProjectProposal>("radar_generate", { workspaceId, id, apiKey });
    if (guard !== request.current || active.current !== workspaceId) return false;
    setProposal(value);
    setTests(null);
    setDraft(null);
    setError("");
    return true;
  }

  async function manageTests(action: "start" | "stop") {
    if (!currentProposal) return;
    const value = await perform(workspaceId => invoke<RunSnapshot>("radar_tests", { workspaceId, id: currentProposal.id, action }));
    if (value) setTests(value);
  }

  async function finish(approve: boolean) {
    if (!currentProposal) return false;
    const result = await perform(async workspaceId => {
      await invoke("radar_finish", { workspaceId, id: currentProposal.id, approve });
      return true;
    });
    if (!result) return false;
    setProposal(null);
    setTests(null);
    return true;
  }

  useEffect(() => {
    if (!currentProposal || tests?.status !== "running") return;
    const { workspaceId, id } = currentProposal;
    let closed = false;
    let timer: number;
    async function poll() {
      if (operation.current !== workspaceId) {
        try {
          const next = await invoke<RunSnapshot>("radar_tests", { workspaceId, id, action: "status" });
          if (closed) return;
          setTests(previous => previous && sameRun(previous, next) ? previous : next);
        } catch (error) {
          if (!closed && operation.current !== workspaceId) setError(message(error));
        }
      }
      if (!closed) timer = window.setTimeout(poll, 460);
    }
    timer = window.setTimeout(poll, 460);
    return () => { closed = true; window.clearTimeout(timer); };
  }, [currentProposal?.id, currentProposal?.workspaceId, tests?.status]);

  return { draft: currentDraft, proposal: currentProposal, tests: currentProposal ? tests : null, busy, error, prepare, cancel, generate, manageTests, finish };
}
