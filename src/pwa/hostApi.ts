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
export interface HostProject {
  name: string;
  root: string;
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
};
