// Cross-project dashboard logic: KPIs and the "needs attention" list. Pure (no store, no IPC),
// so it can be unit tested (tests/overview.test.ts). The data comes from `tasks_overview`.

export interface OverviewLog {
  at: string;
  msg: string;
}

export interface OverviewTask {
  id: string;
  title: string;
  status: string;
  priority: string;
  labels: string[];
  created: string;
  updated: string;
  agent: string;
  depends: string[];
  log: OverviewLog[];
}

export interface ProjectOverview {
  root: string;
  initialized: boolean;
  tasks: OverviewTask[];
  maxAgents: number;
  paused: boolean;
  queued: number;
  columns: [string, string][];
}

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
}

export interface Overview {
  projects: ProjectStats[];
  attention: Attention[];
  totals: { open: number; inProgress: number; review: number; inbox: number; done: number };
  /** agents working now vs. the sum of every board's maxAgents */
  wip: { active: number; capacity: number };
  /** tasks that reached Review/Done per week, oldest first, last entry = the current week */
  throughput: number[];
  /** median hours from created to "ready for review" (null = no data) */
  cycleHours: number | null;
  paused: { name: string; root: string; reason: "usage limit" | "stopped" }[];
}

const DAY = 86_400_000;
export const WEEKS = 8;

/** `YYYY-MM-DD HH:MM` (local time, as the progress log writes it) → epoch ms, or NaN. */
export function parseLogTime(at: string): number {
  const m = /^(\d{4})-(\d{2})-(\d{2}) (\d{2}):(\d{2})$/.exec(at);
  return m ? new Date(+m[1], +m[2] - 1, +m[3], +m[4], +m[5]).getTime() : NaN;
}

const iso = (s: string) => {
  const t = Date.parse(s);
  return Number.isNaN(t) ? NaN : t;
};

/** Last sign of life: newest progress-log line, else the `updated` stamp, else `created`. */
export function lastActivity(t: OverviewTask): number {
  let best = NaN;
  for (const l of t.log) {
    const ts = parseLogTime(l.at);
    if (!Number.isNaN(ts) && (Number.isNaN(best) || ts > best)) best = ts;
  }
  if (!Number.isNaN(best)) return best;
  const u = iso(t.updated);
  return Number.isNaN(u) ? iso(t.created) : u;
}

const READY = /ready for review/i;

/** When the task reached Review: its (last) "ready for review" log line, else `updated` if it sits in Review/Done. */
export function reviewTime(t: OverviewTask): number {
  let best = NaN;
  for (const l of t.log) {
    if (!READY.test(l.msg)) continue;
    const ts = parseLogTime(l.at);
    if (!Number.isNaN(ts) && (Number.isNaN(best) || ts > best)) best = ts;
  }
  if (!Number.isNaN(best)) return best;
  return t.status === "review" || t.status === "done" ? iso(t.updated) : NaN;
}

function days(ms: number) {
  const d = Math.floor(ms / DAY);
  if (d >= 1) return `${d} day${d === 1 ? "" : "s"}`;
  const h = Math.floor(ms / 3_600_000);
  return h >= 1 ? `${h} h` : "under an hour";
}

const STUCK: Record<string, { severity: Severity; label: string }> = {
  failed: { severity: "high", label: "agent failed" },
  blocked: { severity: "high", label: "agent blocked, waiting for an answer" },
  limited: { severity: "medium", label: "agent paused by a usage limit" },
  interrupted: { severity: "medium", label: "agent interrupted" },
};
const SEVERITY_RANK: Record<Severity, number> = { high: 0, medium: 1, low: 2 };
const ACTIVE_AGENT = new Set(["running", "planning", "blocked"]);

/** The one thing wrong with a task (most severe first), or null. */
export function attentionOf(
  t: OverviewTask,
  th: Thresholds,
  now: number,
): Omit<Attention, "root" | "project" | "taskId" | "title"> | null {
  if (t.status === "done") return null;
  const stuck = STUCK[t.agent];
  if (stuck)
    return { kind: "stuck", severity: stuck.severity, reason: stuck.label, age: Math.max(0, now - lastActivity(t)) };
  if (t.status === "in-progress") {
    const age = now - lastActivity(t);
    if (age > th.staleDays * DAY)
      return { kind: "stale", severity: "medium", reason: `in progress, no activity for ${days(age)}`, age };
  }
  if (t.status === "review") {
    const at = reviewTime(t);
    const age = now - (Number.isNaN(at) ? lastActivity(t) : at);
    if (age > th.reviewDays * DAY)
      return { kind: "review", severity: "low", reason: `waiting for review for ${days(age)}`, age };
  }
  if (t.status === "inbox") {
    const c = iso(t.created);
    const age = now - (Number.isNaN(c) ? lastActivity(t) : c);
    if (age > th.inboxDays * DAY) return { kind: "inbox", severity: "low", reason: `untriaged for ${days(age)}`, age };
  }
  return null;
}

function median(xs: number[]): number | null {
  if (!xs.length) return null;
  const s = [...xs].sort((a, b) => a - b);
  const m = s.length >> 1;
  return s.length % 2 ? s[m] : (s[m - 1] + s[m]) / 2;
}

export function buildOverview(data: ProjectOverview[], projects: DashProject[], th: Thresholds, now: number): Overview {
  const info = new Map(projects.map((p) => [p.root, p]));
  const stats: ProjectStats[] = [];
  const attention: Attention[] = [];
  const throughput = new Array<number>(WEEKS).fill(0);
  const cycles: number[] = [];
  const totals = { open: 0, inProgress: 0, review: 0, inbox: 0, done: 0 };
  const paused: Overview["paused"] = [];
  let active = 0;
  let capacity = 0;

  for (const d of data) {
    if (!d.initialized) continue;
    const p = info.get(d.root);
    const name = p?.name ?? d.root.split("/").filter(Boolean).pop() ?? d.root;
    const counts = new Map<string, number>();
    let act = 0;
    let flagged = 0;
    for (const t of d.tasks) {
      counts.set(t.status, (counts.get(t.status) ?? 0) + 1);
      if (ACTIVE_AGENT.has(t.agent) && t.status !== "done") act++;
      const a = attentionOf(t, th, now);
      if (a) {
        flagged++;
        attention.push({ ...a, root: d.root, project: name, taskId: t.id, title: t.title });
      }
      const rt = reviewTime(t);
      if (!Number.isNaN(rt)) {
        const week = WEEKS - 1 - Math.floor((now - rt) / (7 * DAY));
        if (week >= 0 && week < WEEKS) throughput[week]++;
        const c = iso(t.created);
        // Only an explicit "ready for review" line gives a trustworthy cycle time.
        if (!Number.isNaN(c) && t.log.some((l) => READY.test(l.msg)) && rt >= c && now - rt <= WEEKS * 7 * DAY)
          cycles.push(rt - c);
      }
    }
    const cols = d.columns.length
      ? d.columns
      : ([
          ["inbox", "Inbox"],
          ["todo", "Todo"],
          ["in-progress", "In progress"],
          ["review", "Review"],
          ["done", "Done"],
        ] as [string, string][]);
    totals.open += d.tasks.filter((t) => t.status !== "done").length;
    totals.inProgress += counts.get("in-progress") ?? 0;
    totals.review += counts.get("review") ?? 0;
    totals.inbox += counts.get("inbox") ?? 0;
    totals.done += counts.get("done") ?? 0;
    const limited = d.tasks.some((t) => t.agent === "limited");
    const pauseReason = d.paused ? (limited ? "usage limit" : "stopped") : null;
    if (pauseReason) paused.push({ name, root: d.root, reason: pauseReason });
    active += act;
    capacity += d.maxAgents;
    stats.push({
      root: d.root,
      name,
      color: p?.color ?? null,
      open: p?.open ?? false,
      columns: cols.map(([id, title]) => ({ id, title, count: counts.get(id) ?? 0 })),
      total: d.tasks.length,
      openTasks: d.tasks.filter((t) => t.status !== "done").length,
      active: act,
      maxAgents: d.maxAgents,
      paused: d.paused,
      pauseReason,
      queued: d.queued,
      attention: flagged,
    });
  }

  attention.sort(
    (a, b) =>
      SEVERITY_RANK[a.severity] - SEVERITY_RANK[b.severity] ||
      b.age - a.age ||
      a.taskId.localeCompare(b.taskId, undefined, { numeric: true }),
  );
  // Projects with the most to look at first, then by open work.
  stats.sort((a, b) => b.attention - a.attention || b.openTasks - a.openTasks || a.name.localeCompare(b.name));
  const med = median(cycles);
  return {
    projects: stats,
    attention,
    totals,
    wip: { active, capacity },
    throughput,
    cycleHours: med === null ? null : med / 3_600_000,
    paused,
  };
}

/** "3.5 h", "2.1 days" */
export function fmtHours(h: number | null): string {
  if (h === null) return "–";
  if (h < 1) return `${Math.max(1, Math.round(h * 60))} min`;
  if (h < 48) return `${h < 10 ? h.toFixed(1) : Math.round(h)} h`;
  return `${(h / 24).toFixed(1)} days`;
}
