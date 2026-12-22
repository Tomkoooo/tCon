// Pure helpers of the mobile board: grouping, sorting, counts and agent labels.
// No React, no Tauri: unit-tested in tests/pwa-board.test.ts.
import { cardWords, type AgentTone } from "../tasks/agentStatus.ts";
import type { BoardState, Task } from "../tasks/types";

export const PRIORITY_RANK: Record<string, number> = { urgent: 0, high: 1, medium: 2, low: 3, none: 4 };

/** Short names for the segmented control. */
export const SHORT_TITLE: Record<string, string> = {
  inbox: "Inbox",
  todo: "Todo",
  "in-progress": "Doing",
  review: "Review",
  done: "Done",
};

const idNum = (id: string) => Number(/(\d+)$/.exec(id)?.[1] ?? Number.MAX_SAFE_INTEGER);

/** Priority first, then the oldest card: the order for cards that have no saved position. */
export function byPriority(a: Task, b: Task): number {
  return (PRIORITY_RANK[a.priority] ?? 4) - (PRIORITY_RANK[b.priority] ?? 4) || idNum(a.id) - idNum(b.id);
}

export interface Lane {
  id: string;
  title: string;
  short: string;
  tasks: Task[];
}

/** The board as lanes in column order; each lane in the board's saved order. Cards missing from
 *  the saved order (new files) are appended by priority; unknown ids are skipped. */
export function groupBoard(state: BoardState): Lane[] {
  const byId = new Map(state.tasks.map((t) => [t.id, t] as const));
  return state.board.columns.map((c) => {
    const seen = new Set<string>();
    const tasks: Task[] = [];
    for (const id of state.columns[c.id] ?? []) {
      const t = byId.get(id);
      if (t && t.status === c.id && !seen.has(id)) {
        seen.add(id);
        tasks.push(t);
      }
    }
    const rest = state.tasks.filter((t) => t.status === c.id && !seen.has(t.id)).sort(byPriority);
    return { id: c.id, title: c.title, short: SHORT_TITLE[c.id] ?? c.title, tasks: [...tasks, ...rest] };
  });
}

/** Agents that can't continue without the user. */
export const isBlocked = (t: Task) => t.status !== "done" && (t.agent === "blocked" || t.agent === "failed");

/** What waits for the user: stuck agents (`blocked`) and, apart from them, cards in Review. */
export function needsYou(tasks: Task[]): { blocked: Task[]; review: Task[] } {
  return {
    blocked: tasks.filter(isBlocked).sort(byPriority),
    review: tasks.filter((t) => t.status === "review" && !isBlocked(t)).sort(byPriority),
  };
}

/** Only the stuck agents: a card in Review is a backlog, not an alarm. */
export const needsYouCount = (tasks: Task[]) => tasks.filter(isBlocked).length;

export function columnCounts(state: BoardState): Record<string, number> {
  const out: Record<string, number> = {};
  for (const c of state.board.columns) out[c.id] = 0;
  for (const t of state.tasks) out[t.status] = (out[t.status] ?? 0) + 1;
  return out;
}

export type Tone = AgentTone;
export interface AgentLabel {
  label: string;
  tone: Tone;
  busy: boolean;
  title: string;
}

/** Badge for a card's `agent:` field (the host has no terminal status, only the file). Same words as
 *  the desktop board: src/tasks/agentStatus.ts. */
export const agentLabel = (task: Pick<Task, "agent" | "extra">): AgentLabel => cardWords(task);

/** An agent process may be alive: Stop makes sense. */
export const canStop = (t: Task) => ["running", "planning", "blocked", "queued"].includes(t.agent);
export const canResume = (t: Task) => ["interrupted", "limited", "failed"].includes(t.agent) && !!t.session;
export const canStart = (t: Task) => t.status !== "done" && !["running", "planning", "blocked"].includes(t.agent);

/** The text of one `## <name>` section out of a task's agent sections ("" if missing). */
export function sectionText(sections: string, name: string): string {
  const m = new RegExp(`(?:^|\\n)## ${name}[^\\n]*\\n([\\s\\S]*?)(?=\\n## |$)`, "i").exec(sections);
  return m ? m[1].trim() : "";
}

/** The last non-empty lines of a terminal capture, for the "needs you" preview. */
export function lastLines(text: string, n = 8): string[] {
  return text
    .split("\n")
    .map((l) => l.trimEnd())
    .filter((l) => l.trim())
    .slice(-n);
}

/** Where a card can go from its column: the other columns, in board order. */
export const moveTargets = (state: BoardState, task: Task) => state.board.columns.filter((c) => c.id !== task.status);

/** The last "Blocked — <question>" line of the progress log, if any. */
export function blockedQuestion(sections: string): string {
  const lines = sectionText(sections, "Progress log").split("\n");
  for (let i = lines.length - 1; i >= 0; i--) {
    const m = /^- \d{4}-\d{2}-\d{2} \d{2}:\d{2} — Blocked\s*[—:-]?\s*(.*)$/i.exec(lines[i].trim());
    if (m) return m[1] || "The agent is blocked.";
  }
  return "";
}

/** `tmux:<session>` pane ids (set by tcon-host) → the session name for the terminal link. */
export const tmuxSession = (paneId: string) => (paneId.startsWith("tmux:") ? paneId.slice(5) : "");

// ---------- Optimistic updates ----------
// The phone applies a change locally first and the host's answer (or the next board reload)
// replaces it. These reducers never mutate their input.

/** Cards created on this device that the host hasn't confirmed yet have ids starting with "~". */
export const isPending = (t: Task) => t.id.startsWith("~");

/** `id` to `column` at `index` (clamped), like the host's `task_move`. */
export function applyMove(state: BoardState, id: string, column: string, index: number): BoardState {
  const task = state.tasks.find((t) => t.id === id);
  if (!task) return state;
  const lanes = groupBoard(state);
  const columns: Record<string, string[]> = {};
  for (const l of lanes) columns[l.id] = l.tasks.map((t) => t.id).filter((x) => x !== id);
  const target = columns[column] ?? (columns[column] = []);
  target.splice(Math.max(0, Math.min(index, target.length)), 0, id);
  return {
    ...state,
    columns,
    tasks: state.tasks.map((t) => (t.id === id ? { ...t, status: column } : t)),
  };
}

/** The fields of a card the phone edits (title, description, priority, agent …). */
export type CardPatch = Partial<Pick<Task, "title" | "description" | "priority" | "agent" | "labels" | "status">>;

export function applyPatch(state: BoardState, id: string, patch: CardPatch): BoardState {
  if (!state.tasks.some((t) => t.id === id)) return state;
  if (patch.status) {
    const t = state.tasks.find((x) => x.id === id)!;
    if (t.status !== patch.status) state = applyMove(state, id, patch.status, Number.MAX_SAFE_INTEGER);
  }
  return { ...state, tasks: state.tasks.map((t) => (t.id === id ? { ...t, ...patch } : t)) };
}

/** A placeholder card for an unconfirmed create, at the end of its column. */
export function pendingTask(n: number, title: string, description: string, status: string): Task {
  const now = new Date().toISOString();
  return {
    id: `~${n}`,
    title,
    status,
    priority: "none",
    labels: [],
    created: now,
    updated: now,
    agent: "idle",
    branch: "",
    commits: [],
    paneId: "",
    depends: [],
    worktree: "",
    session: "",
    extra: [],
    description,
    sections: "",
  };
}

export function addTask(state: BoardState, task: Task): BoardState {
  return {
    ...state,
    tasks: [...state.tasks, task],
    columns: { ...state.columns, [task.status]: [...(state.columns[task.status] ?? []), task.id] },
  };
}

// ---------- Agent activity ----------

/** When the agent's current run started: the last "started" / "resumed" / "continue" progress-log
 *  line (local time), or null. */
export function agentSince(sections: string): Date | null {
  const lines = sectionText(sections, "Progress log").split("\n");
  for (let i = lines.length - 1; i >= 0; i--) {
    const m = /^- (\d{4})-(\d{2})-(\d{2}) (\d{2}):(\d{2}) — (.*)$/.exec(lines[i].trim());
    if (m && /\b(started|resumed|continued)\b/i.test(m[6])) {
      return new Date(+m[1], +m[2] - 1, +m[3], +m[4], +m[5]);
    }
  }
  return null;
}

/** "45 s", "12 min", "2 h 5 min" */
export function elapsed(ms: number): string {
  const s = Math.max(0, Math.floor(ms / 1000));
  if (s < 60) return `${s} s`;
  const m = Math.floor(s / 60);
  if (m < 60) return `${m} min`;
  const h = Math.floor(m / 60);
  return m % 60 ? `${h} h ${m % 60} min` : `${h} h`;
}

/** The value of a frontmatter key tCon doesn't model (`phase`, `stream` …), or "". */
export const extraKey = (t: Task, key: string) => t.extra.find(([k]) => k === key)?.[1] ?? "";
