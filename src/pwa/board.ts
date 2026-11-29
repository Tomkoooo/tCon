// Pure helpers of the mobile board: grouping, sorting, counts and agent labels.
// No React, no Tauri: unit-tested in tests/pwa-board.test.ts.
import type { BoardState, Task } from "../tasks/types";

export const PRIORITY_RANK: Record<string, number> = { urgent: 0, high: 1, medium: 2, low: 3, none: 4 };

/** Short names for the segmented control. */
export const SHORT_TITLE: Record<string, string> = { inbox: "Inbox", todo: "Todo", "in-progress": "Doing", review: "Review", done: "Done" };

const idNum = (id: string) => Number(/(\d+)$/.exec(id)?.[1] ?? Number.MAX_SAFE_INTEGER);

/** Priority first, then the oldest card: the order for cards that have no saved position. */
export function byPriority(a: Task, b: Task): number {
  return (PRIORITY_RANK[a.priority] ?? 4) - (PRIORITY_RANK[b.priority] ?? 4) || idNum(a.id) - idNum(b.id);
}

export interface Lane { id: string; title: string; short: string; tasks: Task[] }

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

/** Agents that wait for the user. */
export const isBlocked = (t: Task) => t.agent === "blocked";

/** Cards that need the user: blocked agents and cards waiting in Review. */
export function needsYou(tasks: Task[]): { blocked: Task[]; review: Task[] } {
  return {
    blocked: tasks.filter(isBlocked).sort(byPriority),
    review: tasks.filter((t) => t.status === "review" && !isBlocked(t)).sort(byPriority),
  };
}

export const needsYouCount = (tasks: Task[]) => {
  const n = needsYou(tasks);
  return n.blocked.length + n.review.length;
};

export function columnCounts(state: BoardState): Record<string, number> {
  const out: Record<string, number> = {};
  for (const c of state.board.columns) out[c.id] = 0;
  for (const t of state.tasks) out[t.status] = (out[t.status] ?? 0) + 1;
  return out;
}

export type Tone = "none" | "work" | "warn" | "bad" | "ok";
export interface AgentLabel { label: string; tone: Tone; busy: boolean }

/** Badge for a card's `agent:` field (the host has no terminal status, only the file). */
export function agentLabel(agent: string): AgentLabel {
  switch (agent) {
    case "running": return { label: "Working", tone: "work", busy: true };
    case "planning": return { label: "Planning", tone: "work", busy: true };
    case "queued": return { label: "Queued", tone: "none", busy: false };
    case "blocked": return { label: "Needs you", tone: "warn", busy: false };
    case "interrupted": return { label: "Interrupted", tone: "warn", busy: false };
    case "limited": return { label: "Usage limit", tone: "warn", busy: false };
    case "waiting": return { label: "Waiting for fixes", tone: "none", busy: false };
    case "failed": return { label: "Failed", tone: "bad", busy: false };
    case "done": return { label: "Agent done", tone: "ok", busy: false };
    default: return { label: "", tone: "none", busy: false };
  }
}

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
  return text.split("\n").map((l) => l.trimEnd()).filter((l) => l.trim()).slice(-n);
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
