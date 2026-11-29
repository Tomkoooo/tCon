// Typed wrappers for the task board commands (src-tauri/src/tasks.rs).
import { invoke } from "../transport";
import type { ProjectOverview } from "./overview";
import type { Board, BoardSettings, BoardState, BulkOp, Task, TaskPatch } from "./types";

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
  plansLoad: (root: string) => invoke<PlanFile[]>("plans_load", { root }),
  planDelete: (root: string, id: string) => invoke<void>("plan_delete", { root, id }),
  planSave: (root: string, id: string, json: string, markdown?: string) =>
    invoke<void>("plan_save", { root, id, json, markdown: markdown ?? null }),
  load: (root: string) => invoke<BoardState>("tasks_load", { root }),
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
  /** Read-only overview of every given project root (the dashboard). */
  overview: (roots: string[]) => invoke<ProjectOverview[]>("tasks_overview", { roots }),
};
