// Boards of the host's projects, kept fresh by the event stream.
import { create } from "zustand";
import { tasksApi } from "../tasks/api";
import { listen } from "../transport";
import type { BoardState } from "../tasks/types";
import { errText, fetchProjects, useHostUi } from "./host";
import type { HostProject } from "./hostApi";

interface PwaState {
  projects: HostProject[] | null;
  boards: Record<string, BoardState>;
  loading: boolean;
  loadAll: () => Promise<void>;
  reload: (root: string) => Promise<void>;
  setBoard: (root: string, s: BoardState) => void;
}

export const usePwa = create<PwaState>((set, get) => ({
  projects: null,
  boards: {},
  loading: true,
  setBoard: (root, s) => set((st) => ({ boards: { ...st.boards, [root]: s } })),
  reload: async (root) => {
    try {
      get().setBoard(root, await tasksApi.load(root));
    } catch (e) {
      useHostUi.getState().toast(errText(e));
    }
  },
  loadAll: async () => {
    set({ loading: true });
    try {
      const projects = await fetchProjects();
      set({ projects });
      await Promise.all(projects.map((p) => get().reload(p.root)));
    } catch (e) {
      useHostUi.getState().toast(errText(e));
    } finally {
      set({ loading: false });
    }
  },
}));

let started = false;
/** Reload a board whenever the host says its files or agents changed. */
export function startEvents() {
  if (started) return;
  started = true;
  const refresh = ({ payload }: { payload: { root?: string } | null }) => {
    if (payload?.root) void usePwa.getState().reload(payload.root);
  };
  void listen<{ root: string }>("board-changed", refresh);
  void listen<{ root: string }>("agent", refresh);
  // after the stream reconnects, anything may have changed meanwhile
  let last = useHostUi.getState().conn;
  useHostUi.subscribe((s) => {
    if (last === "lost" && s.conn === "open") void usePwa.getState().loadAll();
    last = s.conn;
  });
}
