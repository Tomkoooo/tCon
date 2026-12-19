// Boards of the host's projects, kept fresh by the event stream (docs/host-api.md "Events").
// - Cached per project in localStorage, so the app opens instantly (and offline) on the last state.
// - Board events reload only that board; several events in a row cause one reload.
// - The stream resumes after the last event id, so a reconnect replays what was missed; only a
//   `resync` (host restarted, or too much missed) reloads everything.
// - Moves, edits and creates apply locally first (optimistic) and roll back with a toast on error.
import { create } from "zustand";
import { tasksApi } from "../tasks/api";
import { HostError, listen } from "../transport";
import type { Overview } from "../tasks/overview";
import type { BoardState } from "../tasks/types";
import { addTask, applyMove, applyPatch, isPending, pendingTask, type CardPatch } from "./board";
import { errText, fetchProjects, useHostUi } from "./host";
import { hostApi, type HostProject } from "./hostApi";

type Op = (s: BoardState) => BoardState;

interface PwaState {
  projects: HostProject[] | null;
  boards: Record<string, BoardState>;
  /** the cross-project dashboard, computed by the host (`dashboard_get`) */
  dashboard: Overview | null;
  loadDashboard: () => Promise<void>;
  /** live terminal output of watched agents, by `tailKey` */
  tails: Record<string, string>;
  loading: boolean;
  loadAll: () => Promise<void>;
  reload: (root: string) => Promise<void>;
  setBoard: (root: string, s: BoardState) => void;
  setTail: (root: string, id: string, text: string) => void;
  move: (root: string, id: string, column: string, index: number) => Promise<boolean>;
  edit: (root: string, id: string, patch: CardPatch, call?: () => Promise<unknown>) => Promise<boolean>;
  add: (root: string, title: string, description: string, status: string) => Promise<boolean>;
}

export const tailKey = (root: string, id: string) => `${root}\n${id}`;

const CACHE_KEY = "tcon.pwa.cache.v1";
interface Cache {
  projects: HostProject[] | null;
  boards: Record<string, BoardState>;
}
function readCache(): Cache {
  try {
    const raw = localStorage.getItem(CACHE_KEY);
    if (raw) {
      const c = JSON.parse(raw) as Cache;
      if (c && typeof c.boards === "object") return { projects: c.projects ?? null, boards: c.boards };
    }
  } catch {
    /* no storage, or a cache from another version */
  }
  return { projects: null, boards: {} };
}

// Optimistic changes still waiting for the host, per project: re-applied over every board that
// arrives meanwhile, so a reload never makes a card jump back while its move is on the way.
const pending = new Map<string, Op[]>();
const withPending = (root: string, s: BoardState) => (pending.get(root) ?? []).reduce((acc, op) => op(acc), s);
// The last board the host sent per project, without local changes: what a rollback returns to
// (a reload can't be relied on, the host may be the thing that's down).
const confirmed = new Map<string, BoardState>();

// One reload per project at a time; events during a reload cause exactly one more.
let dashRunning: Promise<void> | null = null;
let dashAgain = false;
let dashTimer: ReturnType<typeof setTimeout> | null = null;
/** Refresh the dashboard soon; a burst of events causes one request. */
function scheduleDashboard() {
  if (dashTimer) clearTimeout(dashTimer);
  dashTimer = setTimeout(() => {
    dashTimer = null;
    void usePwa.getState().loadDashboard();
  }, 400);
}
const reloading = new Map<string, Promise<void>>();
const again = new Set<string>();

let tmpId = 0;
const cached = readCache();
for (const [root, b] of Object.entries(cached.boards)) confirmed.set(root, b);

export const usePwa = create<PwaState>((set, get) => {
  /** Apply `op` now, run `call`, then take the host's board; on error drop `op` and say why. */
  async function optimistic(root: string, op: Op, call: () => Promise<unknown>): Promise<boolean> {
    const ops = pending.get(root) ?? [];
    pending.set(root, [...ops, op]);
    const cur = get().boards[root];
    if (cur) set((st) => ({ boards: { ...st.boards, [root]: op(cur) } }));
    let ok = true;
    let unreachable = false;
    let result: unknown;
    try {
      result = await call();
    } catch (e) {
      ok = false;
      unreachable = e instanceof HostError && e.status === 0;
      useHostUi.getState().toast(`${errText(e)} — change undone`);
    }
    pending.set(
      root,
      (pending.get(root) ?? []).filter((o) => o !== op),
    );
    if (ok && isBoardState(result)) {
      get().setBoard(root, result);
    } else {
      // drop the failed change right away, then catch up with the host
      const base = confirmed.get(root);
      if (!ok && base) set((st) => ({ boards: { ...st.boards, [root]: withPending(root, base) } }));
      // unreachable: the event stream catches up (replay or resync) once the host is back
      if (!unreachable) await get().reload(root);
    }
    return ok;
  }

  return {
    projects: cached.projects,
    boards: cached.boards,
    tails: {},
    dashboard: null,
    loadDashboard: () => {
      if (dashRunning) {
        dashAgain = true;
        return dashRunning;
      }
      dashRunning = (async () => {
        try {
          do {
            dashAgain = false;
            const dashboard = await hostApi.dashboard();
            set({ dashboard });
            // a project the list doesn't have yet (new on the host): load it too
            const known = get().projects;
            if (known && dashboard.projects.some((d) => !known.some((p) => p.root === d.root))) {
              const projects = await fetchProjects();
              set({ projects });
              for (const p of projects) if (!get().boards[p.root]) void get().reload(p.root);
            }
          } while (dashAgain);
        } catch (e) {
          // the dashboard is a summary: when it fails the board screens still work
          if (!get().dashboard) useHostUi.getState().toast(errText(e));
        } finally {
          dashRunning = null;
        }
      })();
      return dashRunning;
    },
    loading: true,
    setBoard: (root, s) => {
      confirmed.set(root, s);
      set((st) => ({ boards: { ...st.boards, [root]: withPending(root, s) } }));
    },
    setTail: (root, id, text) =>
      set((st) => (st.tails[tailKey(root, id)] === text ? st : { tails: { ...st.tails, [tailKey(root, id)]: text } })),
    reload: (root) => {
      const running = reloading.get(root);
      if (running) {
        again.add(root);
        return running;
      }
      const p = (async () => {
        try {
          do {
            again.delete(root);
            get().setBoard(root, await tasksApi.load(root));
          } while (again.has(root));
        } catch (e) {
          useHostUi.getState().toast(errText(e));
        } finally {
          reloading.delete(root);
        }
      })();
      reloading.set(root, p);
      return p;
    },
    loadAll: async () => {
      set({ loading: true });
      try {
        const projects = await fetchProjects();
        set({ projects });
        await Promise.all([get().loadDashboard(), ...projects.map((p) => get().reload(p.root))]);
      } catch (e) {
        useHostUi.getState().toast(errText(e));
      } finally {
        set({ loading: false });
      }
    },
    move: (root, id, column, index) =>
      optimistic(
        root,
        (s) => applyMove(s, id, column, index),
        () => tasksApi.move(root, id, column, index),
      ),
    edit: (root, id, patch, call) =>
      optimistic(root, (s) => applyPatch(s, id, patch), call ?? (() => tasksApi.update(root, id, patch))),
    add: (root, title, description, status) => {
      const t = pendingTask(++tmpId, title, description, status);
      return optimistic(
        root,
        (s) => addTask(s, t),
        () => tasksApi.create(root, title, description, status),
      );
    },
  };
});

function isBoardState(v: unknown): v is BoardState {
  return !!v && typeof v === "object" && "tasks" in v && "columns" in v && "board" in v;
}

// Save the boards a second after they settle (not on every event).
let saveTimer: ReturnType<typeof setTimeout> | null = null;
usePwa.subscribe((s, prev) => {
  if (s.boards === prev.boards && s.projects === prev.projects) return;
  if (saveTimer) clearTimeout(saveTimer);
  saveTimer = setTimeout(() => {
    const boards: Record<string, BoardState> = {};
    // never persist unconfirmed placeholder cards
    for (const [root, b] of Object.entries(s.boards)) {
      boards[root] = { ...b, tasks: b.tasks.filter((t) => !isPending(t)) };
    }
    try {
      localStorage.setItem(CACHE_KEY, JSON.stringify({ projects: s.projects, boards }));
    } catch {
      /* full or unavailable: the cache is only a head start */
    }
  }, 1000);
});

/** Events that mean "this project's board may have changed". */
const BOARD_EVENTS = [
  "board-changed",
  "agent",
  "agent.started",
  "agent.exited",
  "agent.limited",
  "agent.resumed",
  "agent.interrupted",
  "queue.released",
  "stream.started",
  "review.started",
];

let started = false;
export function startEvents() {
  if (started) return;
  started = true;
  const refresh = ({ payload }: { payload: { root?: string } | null }) => {
    if (payload?.root) void usePwa.getState().reload(payload.root);
    scheduleDashboard();
  };
  for (const name of BOARD_EVENTS) void listen<{ root: string }>(name, refresh);
  // the host couldn't replay what we missed (restart, long sleep): reload everything
  void listen("resync", () => void usePwa.getState().loadAll());
  void listen<{ root: string; id: string; text: string }>("agent.output", ({ payload }) => {
    if (payload) usePwa.getState().setTail(payload.root, payload.id, payload.text);
  });
}

/** Load a running agent's output before its card opens (touch/hover on the row). */
export function prefetchTail(root: string, id: string) {
  if (usePwa.getState().tails[tailKey(root, id)] !== undefined) return;
  hostApi.tail(root, id, 60).then(
    (r) => usePwa.getState().setTail(root, id, r.text),
    () => undefined,
  );
}
