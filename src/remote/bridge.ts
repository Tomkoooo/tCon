// Main window side of host mode (src-tauri/src/remote/host.rs): pushes the `remote.*` settings
// and the open projects to Rust, runs the agent actions paired devices ask for with the
// desktop's own runner, keeps the status fresh for the settings page and the status-bar chip,
// and holds the "keep the computer awake" assertion while agents work. The server runs in Rust.
import { scheduleOf } from "../tasks/scheduled";
import { useEffect } from "react";
import { create } from "zustand";
import { listen } from "../transport";
import { useTheming } from "../theming/store";
import { collectAgents } from "../tasks/status";
import { useTasks } from "../tasks/store";
import { useWorkspace } from "../store/workspace";
import { planTasks, pumpQueue, resumeAgent, startAgent, startNextOnly, stopAgent } from "../tasks/agent";
import { remoteApi, type RemoteStatus } from "./api";
import { isRemotePath } from "./paths";

export const REMOTE_ENABLED_KEY = "remote.enabled";
export const REMOTE_BIND_KEY = "remote.bind";
export const REMOTE_PORT_KEY = "remote.port";
export const REMOTE_KEEP_AWAKE_KEY = "remote.keepAwake";
export const SCHEDULE_KEEP_AWAKE_KEY = "agents.scheduleKeepAwake";

/** A scheduled card waits or works on a board of this machine that has a time window: a
 *  computer that idle-sleeps before the window opens would run nothing. */
function scheduledWork(): boolean {
  return Object.entries(useTasks.getState().boards).some(
    ([root, b]) =>
      !isRemotePath(root) &&
      !!b.state?.board.settings.scheduleStart &&
      b.state.tasks.some((t) => !!scheduleOf(t) && (t.agent === "queued" || t.agent === "running")),
  );
}
export const DEFAULT_REMOTE_PORT = 7878;

export const useRemote = create<{ status: RemoteStatus | null }>(() => ({ status: null }));

/** Re-read the status from Rust into the store. */
export async function refreshRemote() {
  try {
    useRemote.setState({ status: await remoteApi.status() });
  } catch {
    /* backend unavailable */
  }
}

function pick(settings: Record<string, unknown>) {
  const s = settings;
  return {
    enabled: s[REMOTE_ENABLED_KEY] === true,
    bind: typeof s[REMOTE_BIND_KEY] === "string" ? (s[REMOTE_BIND_KEY] as string) : "loopback",
    port: typeof s[REMOTE_PORT_KEY] === "number" ? (s[REMOTE_PORT_KEY] as number) : DEFAULT_REMOTE_PORT,
    keepAwake: s[REMOTE_KEEP_AWAKE_KEY] === true,
  };
}

/** Agents that are doing something now (not interrupted or failed ones waiting for a person). */
const BUSY = new Set(["working", "planning", "waiting", "queued", "blocked"]);
export function agentsBusy(): boolean {
  return collectAgents().some((a) => BUSY.has(a.view.kind));
}

/** What tcon-host hands to the desktop (`tcon_host::desktop::AgentAction`). */
export type RemoteAgentAction =
  | { action: "start"; root: string; id: string; mode: string }
  | { action: "stop"; root: string; id: string }
  | { action: "resume"; root: string; id: string; prompt: string | null }
  | { action: "pump"; root: string; id: string; oneShot: boolean };

/** Run a paired device's agent request the same way the board's buttons do. */
export async function runRemoteAgentAction(a: RemoteAgentAction): Promise<void> {
  switch (a.action) {
    case "start":
      if (a.mode === "plan") await planTasks(a.root, [a.id]);
      else await startAgent(a.root, a.id);
      return;
    case "stop":
      return stopAgent(a.root, a.id);
    case "resume":
      await resumeAgent(a.root, a.id, "Resumed from a paired device", a.prompt ?? undefined);
      return;
    case "pump":
      return a.oneShot ? startNextOnly(a.root) : pumpQueue(a.root);
  }
}

export function useRemoteBridge() {
  useEffect(() => {
    let applied = "";
    const apply = () => {
      const st = useTheming.getState();
      if (!st.settingsText) return; // settings.json not read yet: don't push defaults over it
      const p = pick(st.settings);
      const key = JSON.stringify([p.enabled, p.bind, p.port]);
      if (key !== applied) {
        applied = key;
        remoteApi
          .apply({ enabled: p.enabled, bind: p.bind, port: p.port })
          .then((s) => useRemote.setState({ status: s }))
          .catch(() => {});
      }
      syncAwake();
    };

    let held = false;
    const syncAwake = () => {
      const st = useTheming.getState();
      if (!st.settingsText) return;
      const want =
        (pick(st.settings).keepAwake && agentsBusy()) ||
        (st.settings[SCHEDULE_KEEP_AWAKE_KEY] !== false && scheduledWork());
      if (want === held) return;
      held = want;
      remoteApi
        .keepAwake(want)
        .then(() => refreshRemote())
        .catch(() => {});
    };

    let roots = "";
    const syncProjects = () => {
      // Projects that live on another tCon (T-44) aren't this machine's to share.
      const list = Object.values(useWorkspace.getState().projects)
        .map((p) => p.rootPath)
        .filter((r) => !isRemotePath(r));
      const key = JSON.stringify(list);
      if (key === roots) return;
      roots = key;
      remoteApi.setProjects(list).catch(() => {});
    };

    apply();
    syncProjects();
    const offs = [
      useTheming.subscribe(apply),
      useTasks.subscribe(syncAwake),
      useWorkspace.subscribe(syncAwake),
      useWorkspace.subscribe(syncProjects),
    ];
    const events = [
      listen("remote-changed", () => void refreshRemote()),
      listen<RemoteAgentAction>("remote-agent", (e) => {
        runRemoteAgentAction(e.payload).catch((err) => console.warn("remote agent action failed", err));
      }),
    ];
    return () => {
      offs.forEach((f) => f());
      events.forEach((p) => p.then((f) => f()).catch(() => {}));
      remoteApi.keepAwake(false).catch(() => {});
    };
  }, []);
}
