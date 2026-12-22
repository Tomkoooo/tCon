// Plans: phases → streams (one branch each) → tasks. Pure data + validation, no stores or I/O,
// so it can be unit tested (tests/plan.test.ts). A plan is stored as `.tcon/plans/<id>.json`.
//
//   phase   a set of streams that can run side by side; phase N+1 starts after phase N is done
//   stream  one branch + one worktree + one agent session; its tasks are done in order, in one go
//   task    a board card (`T-12`); belongs to exactly one stream of the plan

export type StreamLand = "pr" | "merge" | string; // "with:<stream id>" lands together with another stream
export type PlanStatus = "draft" | "approved" | "done";

export interface Stream {
  id: string;
  title: string;
  /** Task ids in the order the agent works them. */
  tasks: string[];
  /** "" = the base branch; otherwise the id of a stream in an earlier phase this one builds on (while it hasn't landed). */
  base: string;
  /** Files / components the stream touches; parallel streams must not overlap. */
  files: string[];
  land: StreamLand;
  /** Why these tasks belong together. */
  reason: string;
}

export interface Phase {
  id: number;
  title: string;
  /** One pull request per stream, or one for the whole phase (tiny streams). */
  land: "stream" | "phase";
  streams: Stream[];
}

export interface Plan {
  version: number;
  id: string;
  title: string;
  status: PlanStatus;
  created: string;
  phases: Phase[];
  /** Stream ids in the order they land; the planner writes it, tCon shows it as a timeline. */
  mergeOrder: string[];
  notes: string;
}

export const MAX_TASKS_PER_STREAM = 5;
export const MAX_PARALLEL_STREAMS = 4;

const PLAN_ID = /^[a-z0-9]{1,12}$/;
const TASK_ID = /^T-\d+$/;

export interface PlanCheck {
  plan: Plan | null;
  /** Problems that make the plan unusable. */
  errors: string[];
  /** Things that are allowed but probably wrong (big streams, unknown files). */
  warnings: string[];
}

const isObj = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null && !Array.isArray(v);
const str = (v: unknown, d = "") => (typeof v === "string" ? v.trim() : d);
const strList = (v: unknown) =>
  Array.isArray(v)
    ? v
        .filter((x): x is string => typeof x === "string")
        .map((x) => x.trim())
        .filter(Boolean)
    : [];
const normFile = (f: string) => f.replace(/^\.\//, "").replace(/\/+$/, "");

/** Do two path lists touch the same file or one inside the other's folder? */
export function filesOverlap(a: string[], b: string[]): string | null {
  for (const x of a.map(normFile)) {
    for (const y of b.map(normFile)) {
      if (x === y || x.startsWith(`${y}/`) || y.startsWith(`${x}/`)) return x.length <= y.length ? x : y;
    }
  }
  return null;
}

/** Parse and validate a plan's JSON. `known` = ids of the board's tasks (unknown ids are errors);
 *  `depends` = task id → ids it needs first (from the cards' `depends:` frontmatter). */
export function parsePlan(json: string, known?: Set<string>, depends: Record<string, string[]> = {}): PlanCheck {
  const errors: string[] = [];
  const warnings: string[] = [];
  let raw: unknown;
  try {
    raw = JSON.parse(json);
  } catch (e) {
    return { plan: null, errors: [`Not valid JSON: ${e instanceof Error ? e.message : e}`], warnings };
  }
  if (!isObj(raw)) return { plan: null, errors: ["The plan must be a JSON object."], warnings };
  const id = str(raw.id);
  if (!PLAN_ID.test(id))
    errors.push(`Plan id "${id}" must be 1–12 lowercase letters or digits (it becomes part of the branch names).`);
  const status = (["draft", "approved", "done"].includes(str(raw.status)) ? str(raw.status) : "draft") as PlanStatus;
  if (!Array.isArray(raw.phases) || !raw.phases.length) errors.push("The plan needs at least one phase.");

  const phases: Phase[] = [];
  const streamPhase = new Map<string, number>(); // stream id → index in phases
  const taskStream = new Map<string, string>();
  const streams = new Map<string, Stream>();
  let lastPhase = -Infinity;

  (Array.isArray(raw.phases) ? raw.phases : []).forEach((rp, pi) => {
    if (!isObj(rp)) return void errors.push(`Phase ${pi + 1} is not an object.`);
    const pid = typeof rp.id === "number" && Number.isInteger(rp.id) ? rp.id : pi + 1;
    if (pid <= lastPhase) errors.push(`Phase ids must increase (phase ${pid} after ${lastPhase}).`);
    lastPhase = pid;
    const phase: Phase = {
      id: pid,
      title: str(rp.title),
      land: str(rp.land) === "phase" ? "phase" : "stream",
      streams: [],
    };
    if (!Array.isArray(rp.streams) || !rp.streams.length) errors.push(`Phase ${pid} has no streams.`);
    for (const rs of Array.isArray(rp.streams) ? rp.streams : []) {
      if (!isObj(rs)) {
        errors.push(`A stream in phase ${pid} is not an object.`);
        continue;
      }
      const sid = str(rs.id);
      if (!PLAN_ID.test(sid)) errors.push(`Stream id "${sid}" must be 1–12 lowercase letters or digits.`);
      if (streams.has(sid)) errors.push(`Stream id "${sid}" is used twice.`);
      const tasks = strList(rs.tasks);
      if (!tasks.length) errors.push(`Stream ${sid} has no tasks.`);
      for (const t of tasks) {
        if (!TASK_ID.test(t)) errors.push(`Stream ${sid}: "${t}" is not a task id (T-12).`);
        else if (known && !known.has(t)) errors.push(`Stream ${sid}: task ${t} doesn't exist on the board.`);
        const other = taskStream.get(t);
        if (other) errors.push(`Task ${t} is in two streams (${other} and ${sid}).`);
        taskStream.set(t, sid);
      }
      const s: Stream = {
        id: sid,
        title: str(rs.title) || sid,
        tasks,
        base: str(rs.base),
        files: strList(rs.files).map(normFile),
        land: str(rs.land) || "pr",
        reason: str(rs.reason),
      };
      streamPhase.set(sid, phases.length);
      streams.set(sid, s);
      phase.streams.push(s);
    }
    phases.push(phase);
  });

  // Bases, landing targets and the merge order refer to real streams.
  for (const [pi, phase] of phases.entries()) {
    for (const s of phase.streams) {
      if (s.base) {
        const bp = streamPhase.get(s.base);
        if (bp === undefined) errors.push(`Stream ${s.id}: base "${s.base}" is not a stream of this plan.`);
        else if (bp >= pi) errors.push(`Stream ${s.id}: base ${s.base} must be in an earlier phase.`);
      }
      if (s.land !== "pr" && s.land !== "merge") {
        const m = /^with:(.+)$/.exec(s.land);
        if (!m || !streams.has(m[1]) || m[1] === s.id)
          errors.push(`Stream ${s.id}: land must be "pr", "merge" or "with:<other stream>" (got "${s.land}").`);
      }
      if (s.tasks.length > MAX_TASKS_PER_STREAM)
        warnings.push(
          `Stream ${s.id} has ${s.tasks.length} tasks (more than ${MAX_TASKS_PER_STREAM}): consider splitting it into phases.`,
        );
    }
    if (phase.streams.length > MAX_PARALLEL_STREAMS)
      warnings.push(`Phase ${phase.id} runs ${phase.streams.length} streams at once.`);
    // Parallel streams must stay out of each other's files.
    for (let i = 0; i < phase.streams.length; i++) {
      for (let j = i + 1; j < phase.streams.length; j++) {
        const a = phase.streams[i];
        const b = phase.streams[j];
        const hit = filesOverlap(a.files, b.files);
        if (hit) errors.push(`Streams ${a.id} and ${b.id} run in parallel (phase ${phase.id}) but both touch ${hit}.`);
      }
      if (!phase.streams[i].files.length && phase.streams.length > 1)
        warnings.push(
          `Stream ${phase.streams[i].id} lists no files, so tCon can't tell whether it clashes with the streams next to it.`,
        );
    }
  }
  const order = strList(raw.mergeOrder);
  for (const sid of order) if (!streams.has(sid)) errors.push(`mergeOrder names unknown stream "${sid}".`);
  if (new Set(order).size !== order.length) errors.push("mergeOrder lists a stream twice.");
  for (const s of streams.values()) {
    if (s.base && order.includes(s.id) && order.includes(s.base) && order.indexOf(s.base) > order.indexOf(s.id)) {
      errors.push(`mergeOrder lands ${s.id} before ${s.base}, which it builds on.`);
    }
  }

  // Task dependencies: needed work must come first (an earlier phase, or earlier in the same stream); no cycles.
  const edges = new Map<string, Set<string>>(); // task → tasks that must finish first
  const need = (t: string, d: string) => (edges.get(t) ?? edges.set(t, new Set()).get(t)!).add(d);
  for (const s of streams.values()) {
    s.tasks.forEach((t, i) => i > 0 && need(t, s.tasks[i - 1]));
    const baseStream = s.base ? streams.get(s.base) : undefined;
    if (baseStream && s.tasks[0] && baseStream.tasks.length)
      need(s.tasks[0], baseStream.tasks[baseStream.tasks.length - 1]);
  }
  for (const [t, deps] of Object.entries(depends)) {
    const ts = taskStream.get(t);
    if (!ts) continue;
    for (const d of deps) {
      const ds = taskStream.get(d);
      if (!ds) continue; // done earlier or outside the plan
      need(t, d);
      if (ds !== ts && (streamPhase.get(ds) ?? 0) >= (streamPhase.get(ts) ?? 0)) {
        errors.push(`${t} (stream ${ts}) needs ${d} (stream ${ds}), which isn't in an earlier phase.`);
      }
    }
  }
  const cycle = findCycle(edges);
  if (cycle) errors.push(`Dependency cycle: ${cycle.join(" → ")}.`);

  if (errors.length) return { plan: null, errors, warnings };
  return {
    plan: {
      version: 1,
      id,
      title: str(raw.title) || id,
      status,
      created: str(raw.created),
      phases,
      mergeOrder: order,
      notes: str(raw.notes),
    },
    errors,
    warnings,
  };
}

/** First dependency cycle in a "needs" graph, as a closed path, or null. */
export function findCycle(edges: Map<string, Set<string>>): string[] | null {
  const state = new Map<string, 1 | 2>();
  const stack: string[] = [];
  const visit = (n: string): string[] | null => {
    state.set(n, 1);
    stack.push(n);
    for (const m of edges.get(n) ?? []) {
      if (state.get(m) === 1) return [...stack.slice(stack.indexOf(m)), m];
      if (!state.has(m)) {
        const c = visit(m);
        if (c) return c;
      }
    }
    stack.pop();
    state.set(n, 2);
    return null;
  };
  for (const n of edges.keys()) {
    if (!state.has(n)) {
      const c = visit(n);
      if (c) return c;
    }
  }
  return null;
}

// ---------------- names ----------------

export const streamKey = (plan: Pick<Plan, "id">, stream: Pick<Stream, "id">) => `${plan.id}-${stream.id}`;
export const streamBranch = (plan: Pick<Plan, "id">, stream: Pick<Stream, "id">) => `tcon/${streamKey(plan, stream)}`;

export interface StreamRef {
  plan: Plan;
  phase: Phase;
  stream: Stream;
  key: string;
  branch: string;
}

export function allStreams(plan: Plan): StreamRef[] {
  return plan.phases.flatMap((phase) =>
    phase.streams.map((stream) => ({
      plan,
      phase,
      stream,
      key: streamKey(plan, stream),
      branch: streamBranch(plan, stream),
    })),
  );
}

/** Which stream of which plan owns a task (approved plans only). */
export function streamOfTask(plans: Plan[], taskId: string): StreamRef | null {
  for (const p of plans) {
    if (p.status !== "approved") continue;
    const hit = allStreams(p).find((r) => r.stream.tasks.includes(taskId));
    if (hit) return hit;
  }
  return null;
}

// ---------------- finished plans ----------------

/** `finished`: nothing left to do, i.e. every task is in Review or Done, or no longer on the board.
 *  `statuses` = task id → status of the board's cards. */
export function planState(plan: Plan, statuses: Map<string, string>): "open" | "finished" {
  const over = (id: string) => ["review", "done", undefined].includes(statuses.get(id));
  return plan.status === "done" || allStreams(plan).every((r) => r.stream.tasks.every(over)) ? "finished" : "open";
}

// ---------------- stats ----------------

export interface PlanStats {
  tasks: number;
  phases: number;
  branches: number;
  /** Most streams that run at once. */
  parallel: number;
  prs: number;
  biggest: number;
}

export function planStats(plan: Plan): PlanStats {
  const refs = allStreams(plan);
  const prs = plan.phases.reduce(
    (n, p) => n + (p.land === "phase" ? 1 : p.streams.filter((s) => s.land === "pr").length),
    0,
  );
  return {
    tasks: refs.reduce((n, r) => n + r.stream.tasks.length, 0),
    phases: plan.phases.length,
    branches: refs.length,
    parallel: Math.max(0, ...plan.phases.map((p) => p.streams.length)),
    prs,
    biggest: Math.max(0, ...refs.map((r) => r.stream.tasks.length)),
  };
}

export function serializePlan(plan: Plan): string {
  return `${JSON.stringify(plan, null, 2)}\n`;
}

/** The readable overview next to the JSON (`.tcon/plans/<id>.md`). */
export function planMarkdown(plan: Plan): string {
  const st = planStats(plan);
  const lines = [
    `# Plan ${plan.id}: ${plan.title}`,
    "",
    `${st.tasks} tasks · ${st.phases} phases · ${st.branches} branches · up to ${st.parallel} agents at once · ${st.prs} pull requests`,
    "",
    "| Phase | Stream | Branch | Tasks | Base | Lands |",
    "|---|---|---|---|---|---|",
  ];
  for (const r of allStreams(plan)) {
    lines.push(
      `| ${r.phase.id} | ${r.stream.id} ${r.stream.title} | \`${r.branch}\` | ${r.stream.tasks.join(", ")} | ${r.stream.base || "base branch"} | ${r.stream.land} |`,
    );
  }
  if (plan.mergeOrder.length) lines.push("", `Merge order: ${plan.mergeOrder.join(" → ")}`);
  for (const r of allStreams(plan)) if (r.stream.reason) lines.push("", `- **${r.stream.id}**: ${r.stream.reason}`);
  if (plan.notes) lines.push("", plan.notes);
  return `${lines.join("\n")}\n`;
}
