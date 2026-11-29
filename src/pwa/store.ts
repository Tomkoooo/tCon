// State of the phone app: the connection, the boards of every project and live pane status.
import { create } from "zustand";
import type { BoardState, Task, TaskPatch } from "../tasks/types";
import { HostClient, SCOPE_RANK, type HostInfo, type Link, type Scope } from "./client";
import { forgetPairing, loadPaired, type PairedHost } from "./device";
import { attention, isWorktreeRoot, type Attention, type PaneStatus } from "./logic";

interface PwaState {
  paired: PairedHost | null;
  link: Link;
  info: HostInfo | null;
  roots: string[];
  boards: Record<string, BoardState>;
  /** live `pane-status` per terminal pane */
  live: Record<string, PaneStatus>;
  loading: boolean;
  error: string | null;
  /** root::taskId already announced as needing you */
  announced: Record<string, true>;
}

export const usePwa = create<PwaState>(() => ({
  paired: loadPaired(),
  link: "idle",
  info: null,
  roots: [],
  boards: {},
  live: {},
  loading: false,
  error: null,
  announced: {},
}));

let client: HostClient | null = null;
export const getClient = () => client;

export function hasScope(need: Scope): boolean {
  const s = usePwa.getState().info?.scope;
  return !!s && SCOPE_RANK[s] >= SCOPE_RANK[need];
}

export function connect(paired: PairedHost) {
  client?.stop();
  const c = (client = new HostClient(paired));
  usePwa.setState({ paired, link: "connecting", error: null });
  c.onLink((link) => {
    usePwa.setState({ link, info: c.info });
    if (link === "online") void refreshAll();
  });
  c.on("pane-status", (p) => {
    const { paneId, status } = p as { paneId: string; status: PaneStatus };
    usePwa.setState((s) => ({ live: { ...s.live, [paneId]: status } }));
    announce();
  });
  c.on("pane-exit", (p) => {
    const { paneId } = p as { paneId: string };
    usePwa.setState((s) => {
      const live = { ...s.live };
      delete live[paneId];
      return { live };
    });
  });
  let t: ReturnType<typeof setTimeout> | null = null;
  c.on("fs-changed", (p) => {
    const root = (p as { root?: string }).root;
    if (!root) return;
    if (t) clearTimeout(t);
    t = setTimeout(() => void refreshBoard(root), 400);
  });
  c.start();
}

export function disconnect() {
  client?.stop();
  client = null;
}

export async function unpair() {
  disconnect();
  await forgetPairing();
  usePwa.setState({ paired: null, link: "idle", info: null, roots: [], boards: {}, live: {} });
}

export async function refreshBoard(root: string) {
  if (!client) return;
  try {
    const b = await client.call<BoardState>("tasks_load", { root });
    usePwa.setState((s) => ({ boards: { ...s.boards, [root]: b } }));
    announce();
  } catch {
    /* the next refresh retries */
  }
}

export async function refreshAll() {
  if (!client) return;
  usePwa.setState({ loading: true });
  try {
    const roots = (await client.call<string[]>("projects.list")).filter((r) => !isWorktreeRoot(r));
    usePwa.setState({ roots });
    await Promise.all(roots.map(refreshBoard));
    usePwa.setState({ error: null });
  } catch (e) {
    usePwa.setState({ error: (e as Error).message });
  } finally {
    usePwa.setState({ loading: false });
  }
}

/** Boards that exist (a project without `.tcon` has `initialized: false`). */
export function projectsWithBoards(s: Pick<PwaState, "roots" | "boards">): string[] {
  return s.roots.filter((r) => s.boards[r]?.initialized);
}

export interface Needs { root: string; task: Task; why: Attention }

export function needsYou(s: Pick<PwaState, "roots" | "boards" | "live">): Needs[] {
  const out: Needs[] = [];
  for (const root of projectsWithBoards(s)) {
    for (const task of s.boards[root].tasks) {
      const why = attention(task, s.live[task.paneId]);
      if (why) out.push({ root, task, why });
    }
  }
  return out;
}

// ───────── actions ─────────

async function call<T>(cmd: string, args: Record<string, unknown>): Promise<T> {
  if (!client) throw new Error("not connected");
  return client.call<T>(cmd, args);
}

export async function updateTask(root: string, id: string, patch: TaskPatch) {
  await call("task_update", { root, id, patch });
  await refreshBoard(root);
}

export async function createTask(root: string, title: string, description = "", status = "inbox") {
  await call("task_create", { root, title, description, status });
  await refreshBoard(root);
}

// ───────── alerts (in-app only: no push service) ─────────

function announce() {
  const s = usePwa.getState();
  const list = needsYou(s).filter((n) => n.why === "blocked");
  const fresh = list.filter((n) => !s.announced[`${n.root}::${n.task.id}`]);
  const open = new Set(list.map((n) => `${n.root}::${n.task.id}`));
  // Forget answered ones so a later question announces again.
  const keep: Record<string, true> = {};
  for (const k of Object.keys(s.announced)) if (open.has(k)) keep[k] = true;
  for (const n of fresh) {
    keep[`${n.root}::${n.task.id}`] = true;
    notify(`${n.task.id} needs you`, n.task.title);
  }
  if (fresh.length || Object.keys(keep).length !== Object.keys(s.announced).length) usePwa.setState({ announced: keep });
  try {
    document.title = list.length ? `(${list.length}) tCon` : "tCon";
  } catch {
    /* no document */
  }
}

function notify(title: string, body: string) {
  try {
    if (document.visibilityState === "visible" && document.hasFocus()) {
      navigator.vibrate?.(60);
      return;
    }
    if ("Notification" in window && Notification.permission === "granted") new Notification(title, { body, tag: title });
  } catch {
    /* not supported */
  }
}

export async function askNotifications(): Promise<string> {
  if (!("Notification" in window)) return "unsupported";
  return Notification.requestPermission();
}
