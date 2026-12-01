// Agents of a project that lives on another tCon (T-44) run there: these are tcon-host's agent
// commands (docs/host-api.md). `root` is a virtual path, so the desktop transport sends each call
// to that host. No React or store imports: src/tasks/agent.ts uses it.
import { invoke } from "../transport";

/** tcon-host's agent commands, sent to the host because `root` is a virtual path. */
export const remoteAgents = {
  start: (root: string, id: string, mode: "work" | "plan" = "work") =>
    invoke<unknown>("agent_start", { root, id, mode }),
  stop: (root: string, id: string) => invoke<unknown>("agent_stop", { root, id }),
  resume: (root: string, id: string, prompt?: string) =>
    invoke<unknown>("agent_resume", { root, id, prompt: prompt ?? null }),
  pump: (root: string, oneShot = false) => invoke<unknown>("queue_pump", { root, oneShot }),
  /** The last lines of an agent's terminal (needs the Terminal access level). */
  tail: (root: string, id: string, lines = 200) => invoke<{ text: string }>("agent_tail", { root, id, lines }),
  status: (root: string) => invoke<{ id: string; alive: boolean; agent: string }[]>("agent_status", { root }),
};
