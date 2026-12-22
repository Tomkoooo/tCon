// This desktop's identity, per board: whether the board is synced with a host, whether its
// automation runs here, and where new queue entries should run ("Run on").
import { create } from "zustand";
import { isRemotePath } from "../remote/paths";
import { hasBackend, tasksApi, type MachineInfo } from "./api";
import { HOST_RUNNER } from "./runnerLogic.ts";

const trim = (p: string) => (p.length > 1 ? p.replace(/\/+$/, "") : p);
const RUN_ON_KEY = "tasks.runOnHost";

const readRunOn = (): Record<string, boolean> => {
  try {
    return JSON.parse(localStorage.getItem(RUN_ON_KEY) ?? "{}") as Record<string, boolean>;
  } catch {
    return {};
  }
};

export const useMachine = create<{ byRoot: Record<string, MachineInfo>; onHost: Record<string, boolean> }>(() => ({
  byRoot: {},
  onHost: typeof localStorage === "undefined" ? {} : readRunOn(),
}));

/** Read it again (the board's settings or sync state may have changed). */
export async function loadMachine(root: string): Promise<MachineInfo | null> {
  root = trim(root);
  if (!hasBackend() || isRemotePath(root)) return null;
  const info = await tasksApi.machine(root).catch(() => null);
  if (!info) return useMachine.getState().byRoot[root] ?? null;
  const cur = useMachine.getState().byRoot[root];
  if (!cur || cur.id !== info.id || cur.synced !== info.synced || cur.automation !== info.automation)
    useMachine.setState((s) => ({ byRoot: { ...s.byRoot, [root]: info } }));
  return info;
}

/** This machine's runner id ("" until a board was loaded: then nothing counts as elsewhere). */
export const myRunner = (root: string): string => useMachine.getState().byRoot[trim(root)]?.id ?? "";

/** The runner new queue entries of a board get: the "Run on" choice. */
export function runOnRunner(root: string): string | undefined {
  const s = useMachine.getState();
  const key = trim(root);
  if (!s.byRoot[key]?.synced) return undefined;
  return s.onHost[key] ? HOST_RUNNER : s.byRoot[key].id;
}

export function setRunOnHost(root: string, on: boolean) {
  const onHost = { ...useMachine.getState().onHost, [trim(root)]: on };
  useMachine.setState({ onHost });
  localStorage.setItem(RUN_ON_KEY, JSON.stringify(onHost));
}
