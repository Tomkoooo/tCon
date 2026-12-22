// Typed wrappers for the task board commands (src-tauri/src/tasks.rs).
import { invoke } from "../transport";
import { isRemotePath } from "../remote/paths";
import type { DashProject, Overview, Thresholds } from "./overview";
import type { WindowStep } from "./scheduled.ts";
import type { Board, BoardSettings, BoardState, BulkOp, Task, TaskPatch } from "./types";

/** The triage lines of a task's `## Plan` (engine: `agent::schedule::plan_meta`). */
export interface PlanMeta {
  /** Files the plan expects to change; null = the plan doesn't say (the task runs alone). */
  files: string[] | null;
  parallelSafe: boolean | null;
  /** Task ids from `Depends:` lines and the `depends:` frontmatter. */
  depends: string[];
  phase: number | null;
  conflictsWith: string[];
}

export interface ScheduleResult {
  start: string[];
  /** New value of the board's `batch` (batch mode), when it changes. */
  batch: string[] | null;
  /** Why queued tasks aren't starting (id -> text). */
  waiting: Record<string, string>;
  queue: string[];
}

export interface QueuePreview {
  order: string[];
  waiting: Record<string, string>;
  /** What starts now, then next, ... */
  groups: string[][];
  phases: Record<string, { phase: number; after: string[] }>;
}

export interface StreamSchedIn {
  /** `<plan>-<stream>` */
  key: string;
  phase: number;
  tasks: string[];
  files: string[];
}

/** This desktop as a runner (`runner:` of a card), for one board. */
export interface MachineInfo {
  id: string;
  name: string;
  /** The board is synced with a host. */
  synced: boolean;
  /** Auto-pickup, inbox planning, review and ship of the board run here. */
  automation: boolean;
}

export interface Integration {
  path: string;
  branch: string;
  base: string;
  merged: string[];
  conflicts: [string, string][];
}

/** A tCon worktree or `tcon/*` branch of a project (agent_worktree.rs `WorktreeEntry`). */
export interface WorktreeEntry {
  branch: string;
  /** "" = branch without a worktree */
  path: string;
  /** false with a path = leftover folder git no longer knows */
  registered: boolean;
  local: boolean;
  remote: boolean;
  /** where it is merged ("main", "origin/main (squash)"), null = not merged */
  merged: string | null;
  dirty: boolean;
  sizeKb: number;
  lastCommit: string;
  current: boolean;
}

export interface CleanReport {
  removed: string[];
  skipped: [string, string][];
  freedKb: number;
}

export interface PrState {
  /** OPEN | MERGED | CLOSED */
  state: string;
  head: string;
}

/** The Tauri bridge is missing when the UI runs in a plain browser (vite dev preview). */
export const hasBackend = () => typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

export interface PlanFile {
  id: string;
  json: string;
}

export const tasksApi = {
  machine: (root: string) => invoke<MachineInfo>("agent_machine", { root }),
  /** Move a card another machine holds to this one. */
  takeOver: (root: string, id: string) => invoke<void>("agent_take_over", { root, id }),
  plansLoad: (root: string) => invoke<PlanFile[]>("plans_load", { root }),
  planDelete: (root: string, id: string) => invoke<void>("plan_delete", { root, id }),
  planSave: (root: string, id: string, json: string, markdown?: string) =>
    invoke<void>("plan_save", { root, id, json, markdown: markdown ?? null }),
  load: (root: string) => invoke<BoardState>("tasks_load", { root }),
  /** mark agents no process runs any more `interrupted`; `live` = task ids with an open pane */
  reconcile: (root: string, live: string[]) => invoke<string[]>("tasks_reconcile", { root, live }),
  init: (root: string) => invoke<BoardState>("tasks_init", { root }),
  create: (root: string, title: string, description: string, status: string) =>
    invoke<Task>("task_create", { root, title, description, status }),
  update: (root: string, id: string, patch: TaskPatch) => invoke<Task>("task_update", { root, id, patch }),
  move: (root: string, id: string, column: string, index: number) =>
    invoke<BoardState>("task_move", { root, id, column, index }),
  remove: (root: string, id: string) => invoke<void>("task_delete", { root, id }),
  bulk: (root: string, ops: BulkOp[]) =>
    invoke<{ state: BoardState; failed: [string, string][] }>("task_bulk", { root, ops }),
  saveSettings: (root: string, settings: BoardSettings) => invoke<Board>("tasks_save_settings", { root, settings }),
  setQueue: (root: string, queue: string[], batch?: string[]) =>
    invoke<Board>("tasks_set_queue", { root, queue, batch: batch ?? null }),
  worktreeAdd: (root: string, taskId: string, deps: string[] = []) =>
    invoke<{ path: string; branch: string; base: string; from: string[] }>("task_worktree_add", { root, taskId, deps }),
  /** `mergedPr`: GitHub says the pull request merged (with `via`: the PR's head contains the branch). */
  worktreeRemove: (root: string, path: string, branch: string, force: boolean, mergedPr = false, via = "") =>
    invoke<string>("task_worktree_remove", { root, path, branch, force, mergedPr, via }),
  worktreeList: (root: string, sizes = true) => invoke<WorktreeEntry[]>("task_worktree_list", { root, sizes }),
  /** Remove merged, clean worktrees and branches (local + origin), except `keep`. */
  worktreeClean: (root: string, keep: string[]) => invoke<CleanReport>("task_worktree_clean", { root, keep }),
  worktreeRemoveLeftover: (root: string, path: string) =>
    invoke<string>("task_worktree_remove_leftover", { root, path }),
  syncBase: (root: string) => invoke<string>("task_sync_base", { root }),
  prState: (root: string, url: string) => invoke<PrState>("task_pr_state", { root, url }),
  ciWarning: (root: string) => invoke<string | null>("task_ci_warning", { root }),
  worktreeMerge: (root: string, branch: string, requires: string[] = []) =>
    invoke<string>("task_worktree_merge", { root, branch, requires }),
  worktreePr: (root: string, branch: string, title: string) =>
    invoke<string>("task_worktree_pr", { root, branch, title }),
  integratePrepare: (root: string, branches: string[], stamp: string) =>
    invoke<Integration>("task_integrate_prepare", { root, branches, stamp }),
  integrateLand: (root: string, branch: string, target: string, title: string) =>
    invoke<string>("task_integrate_land", { root, branch, target, title }),
  integratePrState: (root: string, branch: string) => invoke<string>("task_integrate_pr_state", { root, branch }),
  /** The cross-project dashboard numbers (computed in tcon-core; read-only). Projects on another
   *  tCon (T-44) aren't included: one call can't span machines. */
  dashboard: (projects: DashProject[], thresholds: Thresholds) =>
    invoke<Overview>("tasks_dashboard", {
      projects: projects.filter((p) => !isRemotePath(p.root)),
      thresholds,
    }),
  // ---- agent engine decisions (src-tauri/src/agent_engine.rs, crates/tcon-core/src/agent) ----
  /** What may start now. `running` = ids whose agent has a live terminal in this app. */
  schedule: (root: string, running: string[], oneShot: boolean) =>
    invoke<ScheduleResult>("agent_schedule", { root, running, oneShot }),
  queuePreview: (root: string, running: string[]) => invoke<QueuePreview>("agent_queue_preview", { root, running }),
  scheduleStreams: (
    root: string,
    streams: StreamSchedIn[],
    running: string[],
    maxAgents: number,
    paused: boolean,
    oneShot: boolean,
  ) =>
    invoke<{ start: string[]; waiting: Record<string, string> }>("agent_schedule_streams", {
      root,
      streams,
      running,
      maxAgents,
      paused,
      oneShot,
    }),
  /** The board's schedule window right now, and what a cut-off agent is told. */
  window: (root: string) =>
    invoke<{ open: boolean; waits: string | null; saveMessage: string }>("agent_window", { root }),
  /** What to do about scheduled agents whose window closed (`live` = ids with a terminal). */
  windowSteps: (root: string, live: string[]) => invoke<WindowStep[]>("agent_window_steps", { root, live }),
  windowPark: (root: string, id: string) => invoke<void>("agent_window_park", { root, id }),
  /** Plan triage lines of the given tasks, in the same order. */
  planMeta: (tasks: Pick<Task, "id" | "depends" | "sections">[]) =>
    invoke<PlanMeta[]>("agent_plan_meta", {
      tasks: tasks.map((t) => ({ id: t.id, depends: t.depends ?? [], sections: t.sections ?? "" })),
    }),
  insertQueue: (queue: string[], ids: string[], position: string, priorities: Record<string, string>) =>
    invoke<string[]>("agent_insert_queue", { queue, ids, position, priorities }),
};
