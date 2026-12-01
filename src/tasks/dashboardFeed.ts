// Data feed of the cross-project dashboard, shared by the dashboard tab and the activity-bar
// badge so they read `tasks_dashboard` once. It polls only while something is mounted that uses it.
import { useEffect, useMemo } from "react";
import { create } from "zustand";
import { api } from "../api";
import { useWorkspace } from "../store/workspace";
import { onRefresh } from "../refresh";
import { useTasks } from "./store";
import { hasBackend, tasksApi } from "./api";
import { DEFAULT_THRESHOLDS, type DashProject, type Overview, type Thresholds } from "./overview";

const RELOAD_MS = 60_000;
const trim = (p: string) => (p.length > 1 ? p.replace(/\/+$/, "") : p);
const base = (p: string) => trim(p).split("/").filter(Boolean).pop() ?? p;

interface FeedState {
  /** recently opened project roots (from the recent list) */
  recent: string[];
  ov: Overview | null;
  error: string | null;
}

const useFeed = create<FeedState>(() => ({ recent: [], ov: null, error: null }));

/** Thresholds of the dashboard that is mounted (the numbers depend on them). */
let thresholds: Thresholds = DEFAULT_THRESHOLDS;

/** Projects the dashboard covers: open ones first, then the recent list. */
export function knownProjects(
  projects: Record<string, { rootPath: string; name: string; color: string | null }>,
  order: string[],
  recent: string[],
): DashProject[] {
  const out = new Map<string, DashProject>();
  for (const id of order) {
    const p = projects[id];
    if (p) out.set(trim(p.rootPath), { root: trim(p.rootPath), name: p.name, color: p.color, open: true });
  }
  for (const r of recent)
    if (!out.has(trim(r))) out.set(trim(r), { root: trim(r), name: base(r), color: null, open: false });
  return [...out.values()];
}

function currentKnown(): DashProject[] {
  const ws = useWorkspace.getState();
  return knownProjects(ws.projects, ws.order, useFeed.getState().recent);
}
const currentRoots = () => currentKnown().map((k) => k.root);

let seq = 0;
/** Re-read every known project's board now. */
export async function reloadDashboard() {
  const known = currentKnown();
  if (!hasBackend()) return;
  const n = ++seq;
  try {
    const ov = await tasksApi.dashboard(known, thresholds);
    if (n === seq) useFeed.setState({ ov, error: null });
  } catch (e) {
    if (n === seq) useFeed.setState({ error: e instanceof Error ? e.message : String(e) });
  }
}

let users = 0;
let stopFeed: (() => void) | null = null;

function startFeed(): () => void {
  let debounce: number | undefined;
  const soon = () => {
    window.clearTimeout(debounce);
    debounce = window.setTimeout(() => void reloadDashboard(), 400);
  };
  if (hasBackend())
    void api
      .recentList(100)
      .then((r) => {
        useFeed.setState({ recent: r.map((x) => x.path) });
        soon();
      })
      .catch(() => {});
  void reloadDashboard();
  const timer = window.setInterval(() => void reloadDashboard(), RELOAD_MS);
  // Open boards are re-read by the task store as files change; follow them.
  const offTasks = useTasks.subscribe((s, prev) => {
    if (s.boards !== prev.boards) soon();
  });
  // A project opened or closed changes the set of roots.
  let rootsKey = currentRoots().join("\n");
  const offWs = useWorkspace.subscribe((s, prev) => {
    if (s.projects === prev.projects && s.order === prev.order) return;
    const key = currentRoots().join("\n");
    if (key !== rootsKey) {
      rootsKey = key;
      soon();
    }
  });
  const offRefresh = onRefresh(null, () => void reloadDashboard());
  return () => {
    window.clearTimeout(debounce);
    window.clearInterval(timer);
    offTasks();
    offWs();
    offRefresh();
  };
}

/** Keep the feed running while the calling component is mounted (`active` = false opts out). */
function useFeedSubscription(active: boolean) {
  useEffect(() => {
    if (!active) return;
    if (++users === 1) stopFeed = startFeed();
    return () => {
      if (--users === 0) {
        stopFeed?.();
        stopFeed = null;
      }
    };
  }, [active]);
}

export interface DashboardFeed {
  known: DashProject[];
  ov: Overview | null;
  error: string | null;
}

/** The dashboard's overview, kept fresh while mounted. Pass `active: false` to only read it. */
export function useDashboardOverview(th: Thresholds, active = true): DashboardFeed {
  useFeedSubscription(active);
  // Only names, colors and roots matter: don't rebuild on every tab or pane change.
  const openKey = useWorkspace((s) =>
    JSON.stringify(s.order.map((id) => s.projects[id]).map((p) => p && [p.rootPath, p.name, p.color])),
  );
  const recent = useFeed((s) => s.recent);
  const ov = useFeed((s) => s.ov);
  const error = useFeed((s) => s.error);
  const thKey = JSON.stringify(th);
  useEffect(() => {
    thresholds = th;
    if (users > 0) void reloadDashboard();
    // eslint-disable-next-line react-hooks/exhaustive-deps -- thKey stands for th
  }, [thKey]);
  const known = useMemo(() => {
    const ws = useWorkspace.getState();
    return knownProjects(ws.projects, ws.order, recent);
    // eslint-disable-next-line react-hooks/exhaustive-deps -- openKey stands for projects/order
  }, [openKey, recent]);
  return { known, ov, error };
}
