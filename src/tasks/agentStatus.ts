// One vocabulary for "what is this card's agent doing": the words, hover texts and tones used by the
// desktop board, run queue, notifications and the phone app. Pure (no stores, no Tauri), so the phone
// app can import it. The glossary is docs/guide/glossary.md.

export type AgentTone = "none" | "work" | "warn" | "bad" | "ok";

export interface AgentWords {
  label: string;
  title: string;
  tone: AgentTone;
  busy: boolean;
}

/** Words for each `agent:` value of a task file. The desktop refines some of them with live terminal
 *  state (see `agentView` in agent.ts); the phone only has the file. */
export const AGENT_WORDS: Record<string, AgentWords> = {
  queued: { label: "Queued", title: "Waiting for a free agent slot", tone: "none", busy: false },
  planning: { label: "Planning", title: "Claude is planning this task (no code changes)", tone: "work", busy: true },
  running: { label: "Working", title: "Claude is working on this task", tone: "work", busy: true },
  blocked: {
    label: "Needs you",
    title: "The agent asked a question and waits for your answer (see the progress log)",
    tone: "warn",
    busy: false,
  },
  interrupted: {
    label: "Interrupted",
    title: "The agent's session ended unexpectedly (app closed, restart, crash); it can resume where it left off",
    tone: "warn",
    busy: false,
  },
  limited: {
    label: "Usage limit",
    title:
      "Paused by a Claude usage limit; resumes after the reset or when the account switches (by hand or with auto-switch)",
    tone: "warn",
    busy: false,
  },
  waiting: {
    label: "Waiting for fixes",
    title: "The review agent created fix tasks and continues when they reach Review",
    tone: "none",
    busy: false,
  },
  failed: { label: "Failed", title: "The agent failed — see the progress log", tone: "bad", busy: false },
  done: { label: "Agent done", title: "Claude finished this task", tone: "ok", busy: false },
};

const NONE: AgentWords = { label: "", title: "", tone: "none", busy: false };

export const agentWords = (agent: string): AgentWords => AGENT_WORDS[agent] ?? NONE;

/** A review card with `agent: waiting` and a `pr:` waits for the merge, not for fixes. */
export const MERGE_WORDS: AgentWords = {
  label: "Waiting for merge",
  title: "The pull request is open; tCon closes the cards when it merges",
  tone: "none",
  busy: false,
};

export function cardWords(task: { agent: string; extra?: [string, string][] }): AgentWords {
  const pr = task.extra
    ?.find(([k]) => k === "pr")?.[1]
    .replace(/"/g, "")
    .trim();
  return task.agent === "waiting" && pr ? MERGE_WORDS : agentWords(task.agent);
}

/** Button wording for starting an agent on a card, by what it did before. */
export function startActionLabel(agent: string): string {
  if (agent === "interrupted" || agent === "limited") return "Resume agent";
  if (agent === "done" || agent === "failed") return "Run agent again";
  return "Start agent";
}
