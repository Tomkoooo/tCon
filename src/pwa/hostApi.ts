// Host-only commands (docs/host-api.md "Agents") next to the shared board wrappers in src/tasks/api.ts.
import { invoke } from "../transport";
import type { Overview } from "../tasks/overview";
import type { Task } from "../tasks/types";

export interface AgentInfo {
  id: string;
  tmux: string;
  alive: boolean;
  agent: string;
  session: string;
}
/** A terminal of a project (`term_list`): its tmux session, or a card's agent session. */
export interface TermInfo {
  id: string;
  kind: "shell" | "claude" | "agent";
  /** the card id for `agent` */
  task: string;
  attached: number;
  created: number;
  activity: number;
}
/** The numbered prompt an agent waits on (`agent_prompt`). */
export interface AgentPrompt {
  question: string;
  options: string[];
}
export interface QueuePreview {
  order: string[];
  waiting: Record<string, string>;
}
export interface HostProject {
  name: string;
  root: string;
  /** projects registered by git remote only */
  remote?: string;
  checkout?: "none" | "present" | "busy";
  /** How the host's last code update went. */
  code?: { state: string; reason: string; message: string };
}

export const hostApi = {
  /** The cross-project dashboard (same numbers as the desktop's Dashboard tab). */
  dashboard: () => invoke<Overview>("dashboard_get", {}),
  start: (root: string, id: string, mode: "work" | "plan" = "work") =>
    invoke<AgentInfo>("agent_start", { root, id, mode }),
  stop: (root: string, id: string) => invoke<Task>("agent_stop", { root, id }),
  resume: (root: string, id: string, prompt?: string) => invoke<AgentInfo>("agent_resume", { root, id, prompt }),
  status: (root: string) => invoke<AgentInfo[]>("agent_status", { root }),
  tail: (root: string, id: string, lines = 40) => invoke<{ text: string }>("agent_tail", { root, id, lines }),
  /** `agent.output` events for this card for 20 s (renew every 10 s); returns the current tail. */
  watch: (root: string, id: string) => invoke<{ text: string }>("agent_watch", { root, id }),
  /** The permission / choice prompt on the agent's screen right now, or null. */
  prompt: (root: string, id: string) => invoke<AgentPrompt | null>("agent_prompt", { root, id }),
  /** "allow" / "deny" the prompt on screen, or any other text (typed + Enter). */
  answer: (root: string, id: string, answer: string) => invoke<null>("agent_answer", { root, id, answer }),
  /** The queue's start order and why tasks wait; starts nothing. */
  queuePreview: (root: string) => invoke<QueuePreview>("agent_queue_preview", { root }),
  /** Start what the queue allows; `oneShot`: one task although the queue is stopped. */
  pump: (root: string, oneShot: boolean) =>
    invoke<{ started: string[]; failed: [string, string][] }>("queue_pump", { root, oneShot }),
  termList: (root: string) => invoke<{ terminals: TermInfo[]; accounts: string[] }>("term_list", { root }),
  termOpen: (root: string, o: { kind: "shell" | "claude"; resume?: string; model?: string; account?: string }) =>
    invoke<TermInfo>("term_open", { root, ...o }),
  termClose: (root: string, id: string) => invoke<null>("term_close", { root, id }),
  termSend: (root: string, id: string, text: string, keys: string[] = []) =>
    invoke<null>("term_send", { root, id, text, keys }),
};
