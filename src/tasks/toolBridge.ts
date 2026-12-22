// The live half of the `tcon` CLI / MCP tools (T-71). The Rust socket forwards queue, plan and
// agent calls here as `tcon-tool` events; they run through the same functions as the board's
// buttons, so the UI stays the only owner of the run queue and the agent terminals.
import { invoke, listen } from "../transport";
import { useIntegration } from "../integration/store";
import { desktopNotify } from "../notify";
import {
  enqueue,
  projectForRoot,
  reorderQueue,
  resumeAgent,
  resumeQueue,
  planTasks,
  startAgent,
  stopAfterCurrent,
  stopAgent,
} from "./agent";
import { approvePlan, loadPlans } from "./planStore";
import { sendToHost } from "./handoff";
import { loadMachine } from "./machine";
import { useTasks } from "./store";
import { runLiveTool, type ToolDeps, type ToolRequest } from "./toolBridgeLogic";

function realDeps(): ToolDeps {
  const board = (root: string) => useTasks.getState().boards[root]?.state ?? undefined;
  return {
    load: (root) => useTasks.getState().load(root),
    tasks: (root) => board(root)?.tasks,
    queue: (root) => board(root)?.board.runQueue ?? [],
    hasProject: (root) => !!projectForRoot(root),
    enqueue,
    runner: async (root, arg) => {
      if (!arg) return undefined;
      return arg === "this" ? (await loadMachine(root))?.id : arg;
    },
    reorder: reorderQueue,
    stopAfterCurrent,
    resumeQueue,
    stopAgent,
    startAgent,
    resumeAgent,
    plan: planTasks,
    sendToHost,
    approvePlan: async (root, id) => {
      const state = board(root);
      if (state) await loadPlans(root, state);
      return approvePlan(root, id);
    },
    skillStatus: async () => {
      await useIntegration.getState().check();
      const { skills, router, roster } = useIntegration.getState();
      return { skills, router, roster };
    },
    skillUpdate: async () => (await useIntegration.getState().updateAll(true)) || "Everything is up to date.",
    notifyTest: () => desktopNotify("tCon test notification", "Notifications from this app work."),
  };
}

let installed = false;
/** Answer `tcon-tool` events from the CLI / MCP socket. Call once (installAgentRuntime). */
export function installToolBridge(): () => void {
  if (installed) return () => {};
  installed = true;
  const off = listen<ToolRequest>("tcon-tool", ({ payload }) => {
    runLiveTool(payload.tool, payload.args ?? {}, realDeps()).then(
      (result) => void invoke("tool_reply", { id: payload.id, result: result ?? null, error: null }),
      (e) =>
        void invoke("tool_reply", { id: payload.id, result: null, error: e instanceof Error ? e.message : String(e) }),
    );
  });
  return () => {
    installed = false;
    void off.then((f) => f());
  };
}
