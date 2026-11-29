// Run-queue scheduling, as pure functions (no stores, no I/O) so they can be unit tested.
// The agent runtime (agent.ts) feeds in the board's queue, tasks and settings and launches
// whatever `schedule()` says should start now.
import { filesOverlap } from "./plan.ts";
import type { Task } from "./types";

export type RunMode = "rolling" | "batch" | "parallel-safe";

export interface PlanMeta {
  /** Files the plan expects to change; null = the plan doesn't say (treated as "conflicts with everything"). */
  files: string[] | null;
  /** `Parallel-safe:` line; null = not stated. */
  parallelSafe: boolean | null;
  /** Task ids from `Depends:` lines and the `depends:` frontmatter. */
  depends: string[];
  /** `Phase:` line (1 = independent work, 2 = builds on phase 1, …); null = not stated. */
  phase: number | null;
  /** `Conflicts-with:` ids: tasks touching the same component; they never run at the same time. */
  conflictsWith: string[];
}

const ID = /\bT-\d+\b/g;

/** Read the triage lines (`Files:`, `Parallel-safe:`, `Depends:`, `Phase:`, `Conflicts-with:`) from a task's `## Plan`. */
export function planMeta(task: Pick<Task, "sections" | "id"> & { depends?: string[] }): PlanMeta {
  const plan = /(?:^|\n)## Plan\s*\n([\s\S]*?)(?=\n## |$)/i.exec(task.sections ?? "")?.[1] ?? "";
  let files: string[] | null = null;
  let parallelSafe: boolean | null = null;
  let phase: number | null = null;
  const conflictsWith = new Set<string>();
  const depends = new Set<string>(task.depends ?? []);
  for (const raw of plan.split("\n")) {
    const line = raw
      .replace(/^\s*[-*]\s*/, "")
      .replace(/\*\*/g, "")
      .trim();
    const m = /^(files|parallel[- ]safe|depends(?: on)?|phase|conflicts?[- ]with)\s*:\s*(.*)$/i.exec(line);
    if (!m) continue;
    const key = m[1].toLowerCase();
    const val = m[2].trim();
    if (key === "files") {
      files = val
        .split(/[,\s]+/)
        .map((f) => f.replace(/[`'"]/g, "").replace(/^\.\//, "").trim())
        .filter((f) => f && f !== "-" && f.toLowerCase() !== "none");
    } else if (key.startsWith("parallel")) {
      parallelSafe = /^(yes|true|igen)\b/i.test(val) ? true : /^(no|false|nem)\b/i.test(val) ? false : null;
    } else if (key === "phase") {
      const n = /\d+/.exec(val);
      phase = n ? Number(n[0]) : null;
    } else if (key.startsWith("conflict")) {
      for (const id of val.match(ID) ?? []) if (id !== task.id) conflictsWith.add(id);
    } else {
      for (const id of val.match(ID) ?? []) if (id !== task.id) depends.add(id);
    }
  }
  return { files, parallelSafe, depends: [...depends], phase, conflictsWith: [...conflictsWith] };
}

export interface SchedTask {
  id: string;
  status: string;
  agent: string;
  priority: string;
  meta: PlanMeta;
}

export interface SchedInput {
  queue: string[];
  tasks: Map<string, SchedTask>;
  /** Ids with a live agent occupying a slot. */
  running: string[];
  maxAgents: number;
  runMode: RunMode;
  batchSize: number;
  batch: string[];
  paused: boolean;
  /** "Start next only": start at most one even while paused. */
  oneShot?: boolean;
}

export interface SchedResult {
  start: string[];
  /** New value of the board's `batch` (batch mode), when it changes. */
  batch?: string[];
  /** Why queued tasks aren't starting (for the queue panel). */
  waiting: Map<string, string>;
}

const DONEISH = new Set(["review", "done"]);

export function depsReady(t: SchedTask, tasks: Map<string, SchedTask>): string[] {
  return t.meta.depends.filter((d) => {
    const dep = tasks.get(d);
    return dep !== undefined && !DONEISH.has(dep.status);
  });
}

/** A task that must run alone: no Files line, or Parallel-safe: no. */
const exclusive = (t: SchedTask) => t.meta.files === null || t.meta.parallelSafe === false;

/** Two tasks must not run together when either names the other in `Conflicts-with:`. */
export function conflicts(a: SchedTask, b: SchedTask): boolean {
  return a.meta.conflictsWith.includes(b.id) || b.meta.conflictsWith.includes(a.id);
}

/** Stable sort by plan phase (tasks without a `Phase:` count as phase 1), so phase 1 starts before phase 2. */
function byPhase(list: SchedTask[]): SchedTask[] {
  return list
    .map((t, i) => ({ t, i }))
    .sort((a, b) => (a.t.meta.phase ?? 1) - (b.t.meta.phase ?? 1) || a.i - b.i)
    .map((x) => x.t);
}

function overlaps(a: string[], b: Set<string>): boolean {
  return a.some((f) => b.has(f));
}

export function schedule(input: SchedInput): SchedResult {
  const waiting = new Map<string, string>();
  const eligible: SchedTask[] = [];
  for (const id of input.queue) {
    const t = input.tasks.get(id);
    if (!t || t.agent !== "queued" || t.status === "done") continue;
    const blockedBy = depsReady(t, input.tasks);
    if (blockedBy.length) {
      waiting.set(id, `Waits for ${blockedBy.join(", ")}`);
      continue;
    }
    eligible.push(t);
  }
  eligible.splice(0, eligible.length, ...byPhase(eligible));
  const reason = (msg: string, from = 0) =>
    eligible.slice(from).forEach((t) => !waiting.has(t.id) && waiting.set(t.id, msg));

  if (input.paused && !input.oneShot) {
    reason("Queue stopped");
    return { start: [], waiting };
  }
  const cap = input.oneShot ? 1 : Infinity;
  const max = Math.max(1, input.maxAgents);

  if (input.runMode === "batch") {
    const active = input.batch.filter((id) => input.running.includes(id));
    if (active.length) {
      reason(`Waits for the current batch (${active.join(", ")})`);
      return { start: [], waiting };
    }
    if (input.running.length && !input.oneShot) {
      reason("Waits for running agents to finish");
      return { start: [], waiting };
    }
    const size = Math.min(Math.max(1, input.batchSize), cap);
    const start = eligible.slice(0, size).map((t) => t.id);
    reason("Next batch", size);
    return { start, batch: start, waiting };
  }

  const free = Math.min(max - input.running.length, cap);
  if (free <= 0) {
    reason("Waits for a free agent slot");
    return { start: [], waiting };
  }

  if (input.runMode === "rolling") {
    const start = eligible.slice(0, free).map((t) => t.id);
    reason("Waits for a free agent slot", start.length);
    return { start, waiting };
  }

  // parallel-safe: greedy, in queue order, skipping tasks whose files overlap.
  const busyFiles = new Set<string>();
  const busy: SchedTask[] = [];
  let anyExclusiveRunning = false;
  for (const id of input.running) {
    const t = input.tasks.get(id);
    if (!t || exclusive(t)) anyExclusiveRunning = true;
    else {
      t.meta.files!.forEach((f) => busyFiles.add(f));
      busy.push(t);
    }
  }
  if (anyExclusiveRunning) {
    reason("Waits for an agent that must run alone");
    return { start: [], waiting };
  }
  const start: string[] = [];
  for (let i = 0; i < eligible.length && start.length < free; i++) {
    const t = eligible[i];
    if (exclusive(t)) {
      if (start.length === 0 && input.running.length === 0) {
        start.push(t.id);
        reason("Waits: the task before it runs alone", i + 1);
        return { start, waiting };
      }
      waiting.set(
        t.id,
        t.meta.files === null ? "Runs alone (no Files line in its plan)" : "Runs alone (not parallel-safe)",
      );
      // Don't let later tasks overtake a task that needs the whole tree.
      reason("Waits for a task that runs alone", i + 1);
      return { start, waiting };
    }
    if (overlaps(t.meta.files!, busyFiles)) {
      waiting.set(t.id, "Touches the same files as a running task");
      continue;
    }
    const clash = busy.find((b) => conflicts(t, b));
    if (clash) {
      waiting.set(t.id, `Same component as ${clash.id}`);
      continue;
    }
    start.push(t.id);
    busy.push(t);
    t.meta.files!.forEach((f) => busyFiles.add(f));
  }
  reason("Waits for a free agent slot");
  return { start, waiting };
}

/** Preview of the start order as groups: what starts now, then next, … (assumes each group
 *  finishes before the next one starts). */
export function previewGroups(input: SchedInput, limit = 6): string[][] {
  const groups: string[][] = [];
  const tasks = new Map(input.tasks);
  let queue = [...input.queue];
  let running = [...input.running];
  let batch = [...input.batch];
  for (let g = 0; g < limit && queue.length; g++) {
    const r = schedule({ ...input, queue, tasks, running, batch, paused: false, oneShot: false });
    if (!r.start.length) {
      if (!running.length) break;
      running = [];
      batch = [];
      continue;
    }
    groups.push(r.start);
    for (const id of r.start) {
      const t = tasks.get(id);
      if (t) tasks.set(id, { ...t, agent: "running", status: "review" });
    }
    queue = queue.filter((id) => !r.start.includes(id));
    running = [];
    batch = [];
  }
  return groups;
}

const PRIO_RANK: Record<string, number> = { urgent: 0, high: 1, medium: 2, low: 3, none: 4 };
export const prioRank = (p: string) => PRIO_RANK[p] ?? 4;

/** Insert ids into a queue: at the end, the front, or by priority (after equal priority). */
export function insertIntoQueue(
  queue: string[],
  ids: string[],
  position: string,
  priorityOf: (id: string) => string,
): string[] {
  const rest = queue.filter((id) => !ids.includes(id));
  if (position === "front") return [...ids, ...rest];
  if (position !== "priority") return [...rest, ...ids];
  const out = [...rest];
  for (const id of ids) {
    const r = prioRank(priorityOf(id));
    const at = out.findIndex((x) => prioRank(priorityOf(x)) > r);
    out.splice(at < 0 ? out.length : at, 0, id);
  }
  return out;
}

// ---------------- streams (plans) ----------------
// With an approved plan the unit of work is a stream: one branch, one worktree, one agent
// session that does the stream's tasks in order. Cards outside any stream keep using `schedule`
// above (a card without a stream counts as a one-task stream).

export interface StreamSched {
  /** `<plan>-<stream>`: also the branch suffix and the worktree folder. */
  key: string;
  phase: number;
  tasks: string[];
  files: string[];
}

export interface StreamInput {
  /** Streams of the approved plans, in plan order. */
  streams: StreamSched[];
  tasks: Map<string, Pick<SchedTask, "status" | "agent">>;
  /** Stream keys that have a live agent occupying a slot. */
  running: string[];
  maxAgents: number;
  paused: boolean;
  oneShot?: boolean;
}

export interface StreamResult {
  start: string[];
  /** Why streams aren't starting (key → text). */
  waiting: Map<string, string>;
}

const OWNED_AGENTS = new Set(["running", "blocked", "interrupted", "limited", "waiting", "planning"]);

export const streamDone = (s: StreamSched, tasks: StreamInput["tasks"]) =>
  s.tasks.every((id) => {
    const t = tasks.get(id);
    return !t || DONEISH.has(t.status);
  });

/** A stream whose session exists but isn't running (interrupted, waiting for a usage limit, blocked on the user): resumed elsewhere, never started fresh. */
export const streamOwned = (s: StreamSched, tasks: StreamInput["tasks"]) =>
  s.tasks.some((id) => OWNED_AGENTS.has(tasks.get(id)?.agent ?? ""));

export function scheduleStreams(input: StreamInput): StreamResult {
  const waiting = new Map<string, string>();
  const open = input.streams.filter((s) => !streamDone(s, input.tasks));
  if (!open.length) return { start: [], waiting };
  const phase = Math.min(...open.map((s) => s.phase));
  const hold = (msg: string) =>
    open.forEach((s) => !waiting.has(s.key) && !input.running.includes(s.key) && waiting.set(s.key, msg));
  for (const s of open) if (s.phase > phase) waiting.set(s.key, `Waits for phase ${phase}`);
  if (input.paused && !input.oneShot) {
    hold("Queue stopped");
    return { start: [], waiting };
  }
  const free = Math.min(Math.max(1, input.maxAgents) - input.running.length, input.oneShot ? 1 : Infinity);
  const busy = input.streams.filter((s) => input.running.includes(s.key));
  const start: string[] = [];
  for (const s of open.filter((x) => x.phase === phase)) {
    if (input.running.includes(s.key)) continue;
    if (streamOwned(s, input.tasks)) {
      waiting.set(s.key, "Has an agent session to resume");
      continue;
    }
    if (s.tasks.some((id) => input.tasks.get(id)?.agent === "failed")) {
      waiting.set(s.key, "A task of this stream failed");
      continue;
    }
    const next = nextStreamTask(s, input.tasks);
    if (!next || input.tasks.get(next)?.agent !== "queued") {
      waiting.set(s.key, "Not queued");
      continue;
    }
    if (start.length >= free) {
      waiting.set(s.key, "Waits for a free agent slot");
      continue;
    }
    const clash = [...busy, ...input.streams.filter((x) => start.includes(x.key))].find(
      (b) => filesOverlap(s.files, b.files) !== null,
    );
    if (clash) {
      waiting.set(s.key, `Touches the same files as stream ${clash.key}`);
      continue;
    }
    start.push(s.key);
  }
  return { start, waiting };
}

/** The next task of a stream to work on: the first one that isn't in Review/Done. */
export function nextStreamTask(s: Pick<StreamSched, "tasks">, tasks: StreamInput["tasks"]): string | null {
  return (
    s.tasks.find((id) => {
      const t = tasks.get(id);
      return t && !DONEISH.has(t.status);
    }) ?? null
  );
}
