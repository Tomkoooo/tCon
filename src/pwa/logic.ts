// Pure helpers of the phone app (no DOM, no Tauri): task sections, "needs you", terminal text.
import type { Task } from "../tasks/types";

export interface PaneStatus { state: string; kind?: string | null; title?: string | null; msg?: string | null }

/** Text of one `## Section` of a task's agent sections ("" if missing). */
export function section(sections: string, name: string): string {
  const m = new RegExp(`(?:^|\\n)## ${name}[^\\n]*\\n([\\s\\S]*?)(?=\\n## |$)`, "i").exec(sections);
  return m ? m[1].trim() : "";
}

export interface LogLine { time: string; msg: string }
const LOG_LINE = /^- (\d{4}-\d{2}-\d{2}) (\d{2}:\d{2}) — (.*)$/;

/** Progress log lines, newest first. */
export function logLines(sections: string): LogLine[] {
  const out: LogLine[] = [];
  for (const line of section(sections, "Progress log").split("\n")) {
    const m = LOG_LINE.exec(line.trim());
    if (m) out.push({ time: `${m[1]} ${m[2]}`, msg: m[3] });
  }
  return out.reverse();
}

export type Attention = "blocked" | "failed" | "interrupted" | "review";

/** Why a task wants a person, or null. `live` is the pane's live status from `pane-status`. */
export function attention(task: Task, live?: PaneStatus | null): Attention | null {
  if (task.status === "done") return null;
  if (task.agent === "blocked" || (live?.state === "blocked" && task.paneId)) return "blocked";
  if (task.agent === "failed") return "failed";
  if (task.agent === "interrupted" || task.agent === "limited") return "interrupted";
  if (task.status === "review") return "review";
  return null;
}

export const ATTENTION_LABEL: Record<Attention, string> = {
  blocked: "Waiting for your answer",
  failed: "Agent failed",
  interrupted: "Agent stopped",
  review: "Ready for review",
};

const ATTENTION_ORDER: Attention[] = ["blocked", "failed", "interrupted", "review"];
export const attentionRank = (a: Attention) => ATTENTION_ORDER.indexOf(a);

/** One-word state for the status feed. */
export function agentWord(task: Task, live?: PaneStatus | null): string {
  if (live?.state === "blocked" && task.paneId) return "blocked";
  if (live?.state === "working" && task.paneId) return "working";
  return task.agent === "running" ? "working" : task.agent;
}

/** Agents worth showing in the status feed: anything not idle/done. */
export function isActiveAgent(task: Task, live?: PaneStatus | null): boolean {
  return agentWord(task, live) !== "idle" && agentWord(task, live) !== "done" && task.status !== "done";
}

export const PRIORITY_ORDER = ["urgent", "high", "medium", "low", "none"];
export const priorityRank = (p: string) => {
  const i = PRIORITY_ORDER.indexOf(p);
  return i < 0 ? PRIORITY_ORDER.length : i;
};

export function projectName(root: string): string {
  const parts = root.replace(/[\\/]+$/, "").split(/[\\/]/);
  return parts[parts.length - 1] || root;
}

/** Folders that hold agent worktrees are not projects of their own. */
export const isWorktreeRoot = (root: string) => /[\\/]\.tcon[\\/]worktrees[\\/]?$/.test(root);

/** What a task's can-do list is, given the agent state (matches what a `tasks` device may patch). */
export function canStart(task: Task): boolean {
  if (task.status === "done" || task.agent === "queued") return false;
  return !["running", "blocked", "planning"].includes(task.agent);
}
export const canStop = (task: Task) => task.agent === "queued";

// ───────── terminal text ─────────

/** Remove escape sequences and resolve carriage returns/backspaces: readable text of raw output. */
export function stripAnsi(raw: string): string {
  const s = raw
    .replace(/\r\n/g, "\n")
    .replace(/\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)/g, "") // OSC
    .replace(/\x1b\[[0-9;?<=>!]*[ -/]*[@-~]/g, "") // CSI
    .replace(/\x1b[()][A-Za-z0-9]/g, "")
    .replace(/\x1b[=>78MDEHc]/g, "");
  const lines: string[] = [];
  for (const rawLine of s.split("\n")) {
    let line = "";
    for (const ch of rawLine) {
      if (ch === "\r") line = "";
      else if (ch === "\b") line = line.slice(0, -1);
      else if (ch >= " " || ch === "\t") line += ch;
    }
    lines.push(line.replace(/\s+$/, ""));
  }
  return lines.join("\n");
}

/** The last `n` non-empty lines. */
export function lastLines(text: string, n: number): string[] {
  return text.split("\n").filter((l) => l.trim()).slice(-n);
}

/** Bytes for a key when the on-screen Ctrl is armed (`a` → 0x01, `[` → Esc, …). null = no mapping. */
export function ctrlChar(ch: string): string | null {
  if (ch.length !== 1) return null;
  const c = ch.toUpperCase().charCodeAt(0);
  if (c >= 64 && c <= 95) return String.fromCharCode(c - 64);
  if (ch === " ") return "\x00";
  if (ch === "?") return "\x7f";
  return null;
}

export const KEYS = {
  esc: "\x1b",
  tab: "\t",
  enter: "\r",
  up: "\x1b[A",
  down: "\x1b[B",
  right: "\x1b[C",
  left: "\x1b[D",
} as const;
