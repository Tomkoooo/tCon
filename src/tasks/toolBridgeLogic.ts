// Pure part of the live `tcon` tools (T-71), free of Tauri and store imports so it can be unit
// tested (tests/toolBridge.test.ts). toolBridge.ts wires it to the real stores.
import { runnerOf } from "./runnerLogic.ts";
import type { Task } from "./types";

export interface ToolRequest {
  id: string;
  tool: string;
  args: Record<string, unknown>;
}

/** What the live tools need; tests pass fakes. */
export interface ToolDeps {
  load(root: string): Promise<void>;
  tasks(root: string): Task[] | undefined;
  queue(root: string): string[];
  hasProject(root: string): boolean;
  enqueue(root: string, ids: string[], position?: string, scheduled?: boolean, runner?: string): Promise<void>;
  /** A tool's `runner` argument as a runner id; "" = not given. */
  runner(root: string, arg: string): Promise<string | undefined>;
  reorder(root: string, order: string[]): Promise<void>;
  stopAfterCurrent(root: string): Promise<void>;
  resumeQueue(root: string): Promise<void>;
  stopAgent(root: string, id: string, opts?: { pump?: boolean }): Promise<void>;
  startAgent(root: string, id: string, opts?: { takeOver?: boolean; runner?: string }): Promise<void>;
  resumeAgent(root: string, id: string, why: string, prompt?: string): Promise<boolean>;
  plan(root: string, ids: string[]): Promise<number>;
  sendToHost(root: string, ids: string[]): Promise<string>;
  approvePlan(root: string, id: string): Promise<boolean>;
  skillStatus(): Promise<unknown>;
  skillUpdate(): Promise<string>;
  /** A desktop notification, to check that they arrive. */
  notifyTest(): Promise<void>;
}

const trim = (p: string) => (p.length > 1 ? p.replace(/\/+$/, "") : p);
const strs = (v: unknown): string[] => (Array.isArray(v) ? v.filter((x): x is string => typeof x === "string") : []);
const str = (v: unknown): string => (typeof v === "string" ? v : "");

const brief = (t: Task | undefined) =>
  t ? { id: t.id, title: t.title, status: t.status, agent: t.agent, branch: t.branch, runner: runnerOf(t) } : null;

export async function runLiveTool(tool: string, args: Record<string, unknown>, d: ToolDeps): Promise<unknown> {
  const root = trim(str(args.root));
  if (tool === "skill_status") return d.skillStatus();
  if (tool === "skill_update") return { result: await d.skillUpdate() };
  if (tool === "notify_test") {
    await d.notifyTest();
    return { sent: true };
  }
  if (!d.hasProject(root)) throw new Error(`${root} isn't open as a project in tCon: open it, then retry`);
  await d.load(root);
  const known = new Map((d.tasks(root) ?? []).map((t) => [t.id, t]));
  const ids = strs(args.ids);
  const id = str(args.id);
  const missing = [...ids, ...(id ? [id] : [])].filter((x) => !known.has(x));
  if (missing.length && tool !== "plan_approve") throw new Error(`no such task: ${missing.join(", ")}`);
  switch (tool) {
    case "queue_add": {
      const runner = await d.runner(root, str(args.runner));
      await d.enqueue(root, ids, str(args.position) || undefined, args.scheduled === true, runner);
      return { queue: d.queue(root), tasks: ids.map((x) => brief(d.tasks(root)?.find((t) => t.id === x))) };
    }
    case "queue_remove": {
      const waiting = new Set(d.queue(root));
      const notQueued = ids.filter((x) => !waiting.has(x) && known.get(x)?.agent !== "queued");
      if (notQueued.length) throw new Error(`not in the queue: ${notQueued.join(", ")}`);
      for (const x of ids) await d.stopAgent(root, x, { pump: false });
      return { queue: d.queue(root) };
    }
    case "queue_reorder": {
      const rest = d.queue(root).filter((x) => !ids.includes(x));
      await d.reorder(root, [...ids, ...rest]);
      return { queue: d.queue(root) };
    }
    case "queue_pause":
    case "queue_stop_after_current":
      await d.stopAfterCurrent(root);
      return { paused: true, queue: d.queue(root) };
    case "queue_resume":
      await d.resumeQueue(root);
      return { paused: false, queue: d.queue(root) };
    case "plan_create":
      return { started: await d.plan(root, ids) };
    case "plan_approve": {
      if (!(await d.approvePlan(root, id)))
        throw new Error(`plan ${id} can't be approved (missing, invalid or not a draft)`);
      return { approved: id };
    }
    case "agent_start":
      await d.startAgent(root, id, {
        takeOver: args.takeOver === true,
        runner: await d.runner(root, str(args.runner)),
      });
      return brief(d.tasks(root)?.find((t) => t.id === id));
    case "agent_handoff":
      return { message: await d.sendToHost(root, ids) };
    case "agent_stop":
      await d.stopAgent(root, id);
      return brief(d.tasks(root)?.find((t) => t.id === id));
    case "agent_resume": {
      const ok = await d.resumeAgent(root, id, "Resumed by an agent via tcon", str(args.prompt) || undefined);
      if (!ok) throw new Error(`${id} has no agent to resume`);
      return brief(d.tasks(root)?.find((t) => t.id === id));
    }
    default:
      throw new Error(`unknown live tool: ${tool}`);
  }
}
