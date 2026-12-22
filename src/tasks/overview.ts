// Cross-project dashboard data. The numbers are computed in Rust (`tcon_core::tasks::dashboard`,
// returned by the desktop's `tasks_dashboard` command and the host's `dashboard_get`), so the
// desktop and the web app show the same figures. This file holds the shared types and formatting.

/** A project as the dashboard knows it (open or only in the recent list). */
export interface DashProject {
  root: string;
  name: string;
  color: string | null;
  open: boolean;
}

export interface Thresholds {
  staleDays: number;
  reviewDays: number;
  inboxDays: number;
}
export const DEFAULT_THRESHOLDS: Thresholds = { staleDays: 3, reviewDays: 3, inboxDays: 7 };

export type Severity = "high" | "medium" | "low";
export type AttentionKind = "stuck" | "stale" | "review" | "inbox";

export interface Attention {
  kind: AttentionKind;
  severity: Severity;
  root: string;
  project: string;
  taskId: string;
  title: string;
  /** what is wrong, e.g. "blocked" or "no activity for 5 days" */
  reason: string;
  /** how long it has been like that (ms) */
  age: number;
  /** machine that runs the card, "" = not set */
  runner?: string;
}

export interface ProjectStats {
  root: string;
  name: string;
  color: string | null;
  open: boolean;
  /** column id → count, in board order */
  columns: { id: string; title: string; count: number }[];
  total: number;
  openTasks: number;
  active: number;
  maxAgents: number;
  paused: boolean;
  pauseReason: "usage limit" | "stopped" | null;
  queued: number;
  attention: number;
  /** agents that can't continue without you (blocked, failed) */
  needsYou: number;
  /** cards waiting in Review */
  toReview: number;
}

/** A card the dashboard points at. */
export interface TaskRef {
  root: string;
  project: string;
  taskId: string;
  title: string;
  status: string;
  agent: string;
  runner?: string;
}

export interface Recent extends TaskRef {
  /** `YYYY-MM-DD HH:MM`, local time as in the progress log */
  at: string;
  msg: string;
  ts: number;
}

export interface Overview {
  projects: ProjectStats[];
  attention: Attention[];
  /** Review and inbox cards past their threshold */
  old: Attention[];
  totals: { open: number; inProgress: number; review: number; inbox: number; done: number };
  /** agents working now vs. the sum of every board's maxAgents */
  wip: { active: number; capacity: number };
  /** tasks that reached Review/Done per week, oldest first, last entry = the current week */
  throughput: number[];
  /** median hours from created to "ready for review" (null = no data) */
  cycleHours: number | null;
  paused: { name: string; root: string; reason: "usage limit" | "stopped" }[];
  /** blocked and failed agents */
  needsYou: TaskRef[];
  /** cards waiting in Review */
  review: TaskRef[];
  /** cards whose agent works now */
  running: TaskRef[];
  /** newest progress-log lines across all projects */
  recent: Recent[];
}

export const WEEKS = 8;

/** "3.5 h", "2.1 days" */
export function fmtHours(h: number | null): string {
  if (h === null) return "–";
  if (h < 1) return `${Math.max(1, Math.round(h * 60))} min`;
  if (h < 48) return `${h < 10 ? h.toFixed(1) : Math.round(h)} h`;
  return `${(h / 24).toFixed(1)} days`;
}
