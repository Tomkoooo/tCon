// Claude agents that work tasks: each runs in its own terminal pane (`claude '<prompt>'`) in the
// task's project, with the active account's env. The task file is the shared state: Claude
// updates status/agent/log per the tCon task protocol (.tcon/PROTOCOL.md = the tcon-tasks skill),
// and the app mirrors the pane's live OSC status (working / needs you / done) onto the card.
import { projectModel } from "../claudeModel";
import { api } from "../api";
import { findPane, useWorkspace } from "../store/workspace";
import { paneIds } from "../store/layout";
import { useAccounts } from "../store/accounts";
import { terminals } from "../terminal/registry";
import type { PaneStatus, Project } from "../types";
import { hasBackend, tasksApi } from "./api";
import { onBoardLoaded, taskById, useTasks } from "./store";
import type { AgentMode, BoardState, Task } from "./types";
import { insertIntoQueue, planMeta, previewGroups, schedule, type SchedInput, type SchedTask } from "./scheduler";
import { notifyTask } from "../notify";
import { listen } from "@tauri-apps/api/event";
import { isSessionId, sessionsApi } from "../claudeSessions";
import { accountEnv } from "../store/accounts";
import { handleLimit, installAutoSwitch } from "../autoSwitch";
import { useTheming } from "../theming/store";
import { create } from "zustand";
import { checkBudget, effectiveReserve, effectiveResume, resumeDelay, type UsageReserve } from "../usageBudget";
import { formatReset } from "../accountRotation";
import { unblockStep } from "./unblock";
import { checkOnline, installNetworkWatch, isOnline, onBackOnline } from "./network";

const trim = (p: string) => (p.length > 1 ? p.replace(/\/+$/, "") : p);
const shq = (s: string) => `'${s.replace(/'/g, `'\\''`)}'`;
const oneLine = (s: string) => s.replace(/\s+/g, " ").trim();

/** Agents work behind the scenes: their terminals open in the background, grouped under "Agents". */
const AGENT_TAB = { background: true, group: "agents" } as const;

/** Setting: close an agent's terminal once its task is done (or its planner finished). */
export const CLOSE_AGENT_TERMINALS_SETTING = "tasks.closeAgentTerminals";
export const closeAgentTerminals = () => useTheming.getState().settings[CLOSE_AGENT_TERMINALS_SETTING] !== false;

export function projectForRoot(root: string): Project | undefined {
  const r = trim(root);
  return Object.values(useWorkspace.getState().projects).find((p) => trim(p.rootPath) === r);
}

/** The task's agent pane, if it is still open and running. */
export function livePane(task: Task): string | null {
  if (!task.paneId) return null;
  const found = findPane(useWorkspace.getState(), task.paneId);
  return found && !found[1].exited ? task.paneId : null;
}

export type AgentViewKind = "none" | "queued" | "planning" | "working" | "waiting" | "blocked" | "interrupted" | "limited" | "done" | "failed" | "detached";
export interface AgentView { kind: AgentViewKind; label: string; title: string }

/** What to show for a task's agent: the file's `agent:` state refined by the live pane status. */
export function agentView(task: Task, pane: PaneStatus | undefined, alive: boolean): AgentView {
  const a = task.agent;
  if (alive && pane?.state === "blocked") return { kind: "blocked", label: "Needs you", title: `Claude is waiting for you${pane.kind ? ` (${pane.kind})` : ""}${pane.msg ? ` — ${pane.msg}` : ""}` };
  // The user answered and Claude carries on, but the file may still say blocked (T-92).
  if (a === "blocked" && alive && pane?.state === "working") return { kind: "working", label: "Working", title: pane.title || "Claude is working on this task" };
  if (a === "blocked") return { kind: "blocked", label: "Blocked", title: "The agent is blocked and asked a question (see the progress log)" };
  if (a === "failed" || (alive && pane?.state === "error" && a === "running")) return { kind: "failed", label: "Failed", title: "The agent failed — see the progress log" };
  if (a === "queued") return { kind: "queued", label: "Queued", title: "Waiting for a free agent slot" };
  if (a === "interrupted") return { kind: "interrupted", label: "Interrupted", title: "The agent's session ended unexpectedly (app closed, restart, crash); it can resume where it left off" };
  if (a === "limited") return { kind: "limited", label: "Usage limit", title: "Paused by a Claude usage limit; resumes after the reset or when the account switches (by hand or with auto-switch)" };
  if (a === "planning") {
    if (task.paneId && !alive) return { kind: "detached", label: "Planner ended", title: "The planning agent's terminal is gone" };
    return { kind: "planning", label: "Planning", title: "Claude is planning this task (no code changes)" };
  }
  if (a === "waiting") return { kind: "queued", label: "Waiting for fixes", title: "The review agent created fix tasks and continues when they reach Review" };
  if (a === "done") return { kind: "done", label: "Agent done", title: "Claude finished this task" };
  if (a === "running") {
    if (!task.paneId) return { kind: "working", label: "Working", title: "A Claude session outside tCon is working on this" };
    if (!alive) return { kind: "detached", label: "Session ended", title: "The agent's terminal is gone" };
    if (pane?.state === "idle" || pane?.state === "done") return { kind: "waiting", label: "Waiting", title: "Claude finished its turn — open the terminal to continue" };
    return { kind: "working", label: "Working", title: pane?.title || "Claude is working on this task" };
  }
  return { kind: "none", label: "", title: "" };
}

export interface WorktreeInfo { path: string; branch: string; base: string; from?: string[] }

export function buildPrompt(task: Task, root: string, mode: AgentMode = "work", wt?: WorktreeInfo): string {
  if (mode === "plan") return buildPlanPrompt([task], root);
  const id = task.id;
  const where = wt
    ? `You are in a separate git worktree at ${wt.path} on branch ${wt.branch} (made from ${wt.base}); make and commit your changes there, and don't merge or push.
       The task file is NOT in this worktree: edit it at its absolute path ${root}/.tcon/tasks/${id}.md, and read the protocol at ${root}/.tcon/PROTOCOL.md.`
    : `The task file is .tcon/tasks/${id}.md in ${root}.`;
  return oneLine(`
    Work on tCon task ${id} ("${oneLine(task.title)}"). ${where}
    Follow the tCon task protocol in .tcon/PROTOCOL.md (the same protocol as the tcon-tasks skill):
    claim the task, read it and inspect the relevant code, write a plan under ## Plan, implement it,
    verify with the project's tests/typecheck/build and record the results under ## Verification,
    then commit with a message starting with "${id}:".
    Keep the task file's frontmatter (status, agent, updated, branch, commits) and its ## Progress log
    updated at every stage, and finish with status: review and agent: done.
    If you need a decision from me, set agent: blocked, log the question, and ask me here.
  `);
}

/** Extra triage instructions when several tasks are planned together: they will be worked by
 *  several agents at once, so the plan is phased and tells them how to stay out of each other's way. */
const MULTI_AGENT_PLAN = `These tasks will be worked by several agents at the same time, so plan them as one batch.
    Group them into phases: Phase 1 = tasks that need nothing from the others, Phase 2 = tasks that build on phase 1, and so on.
    End every plan with a "Phase: N" line (plus "Depends: T-x" for the earlier-phase tasks it needs) and a
    "Conflicts-with: T-x, T-y" line naming tasks that change the same component or file, even if their Files lines differ
    (leave it out if there are none): tCon never runs those together. Prefer splitting work so two agents rarely touch the same file.
    Branching strategy to follow: independent tasks branch from the base branch, a dependent task branches from the branch of
    the task it depends on, and tasks in the same component run one after the other. Write one line per task about this under its ## Plan too.
    Also write the batch overview to .tcon/plans/<yyyy-mm-dd-hhmm>.md: a table of phase, task, depends, conflicts and branch base,
    and mark which tasks can run in parallel.`;

/** Triage prompt for one or more tasks: plan only, no code changes, no commits. */
export function buildPlanPrompt(tasks: Task[], root: string): string {
  const list = tasks.map((t) => `${t.id} ("${oneLine(t.title)}")`).join(", ");
  const files = tasks.map((t) => `.tcon/tasks/${t.id}.md`).join(", ");
  return oneLine(`
    Triage and plan these tCon tasks in ${root}: ${list}. Task files: ${files}.
    Follow the "Triage (plan only)" section of the tCon task protocol in .tcon/PROTOCOL.md.
    Do not change any code and do not commit. For each task: read it and inspect the relevant code,
    write a concrete ## Plan (numbered steps, files to touch, how to verify) ending with a
    "Files: …" line, a "Parallel-safe: yes|no — reason" line and, if it needs other tasks first,
    a "Depends: T-x" line (and depends: [T-x] in the frontmatter). Set priority and labels if empty,
    then set status: todo and agent: idle and log "Triaged — plan written".
    If a task is too unclear to plan, leave it in inbox with agent: idle and log the question.
    ${tasks.length > 1 ? MULTI_AGENT_PLAN : "Other agents may work next to this one: keep the Files line exact so tCon can keep it apart from them."}
    Finish with a short summary of the plans and any dependencies between the tasks.
  `);
}

/** Agents occupying a slot on this board (running/blocked with a live pane). Planners don't
 *  take a slot: they only edit task files. */
function runningIds(state: BoardState): string[] {
  return state.tasks.filter((t) => (t.agent === "running" || t.agent === "blocked") && livePane(t)).map((t) => t.id);
}
function busyCount(state: BoardState): number {
  return runningIds(state).length;
}

/** The board's agents are at work: agents running or planning, tasks queued, or the queue stopped.
 *  Then "Add to queue" is offered next to "start now". */
export function queueActive(state: BoardState | null | undefined): boolean {
  if (!state) return false;
  return !!state.board.settings.paused || state.tasks.some((t) => t.agent === "queued" || (["running", "blocked", "planning"].includes(t.agent) && !!livePane(t)));
}

/** An open task that can join the run queue: not queued, no live agent, and no interrupted
 *  session waiting to be resumed (queueing would start a fresh one). */
export function canQueue(task: Task): boolean {
  if (task.status === "done" || task.agent === "queued") return false;
  if ((task.agent === "interrupted" || task.agent === "limited") && isSessionId(task.session)) return false;
  return !(livePane(task) && ["running", "blocked", "planning"].includes(task.agent));
}

/** The run queue in start order: the board's `runQueue` (queued tasks only), then queued
 *  tasks it doesn't list yet (oldest first). */
export function queueOrder(state: BoardState): string[] {
  const queued = new Map(state.tasks.filter((t) => t.agent === "queued").map((t) => [t.id, t]));
  const out = (state.board.runQueue ?? []).filter((id) => queued.has(id));
  const rest = [...queued.values()].filter((t) => !out.includes(t.id)).sort((a, b) => a.updated.localeCompare(b.updated));
  return [...out, ...rest.map((t) => t.id)];
}

function schedTasks(state: BoardState): Map<string, SchedTask> {
  return new Map(state.tasks.map((t) => [t.id, { id: t.id, status: t.status, agent: t.agent, priority: t.priority, meta: planMeta(t) }]));
}

export function schedInput(state: BoardState, oneShotRun = false): SchedInput {
  const s = state.board.settings;
  return {
    queue: queueOrder(state),
    tasks: schedTasks(state),
    running: runningIds(state),
    maxAgents: s.maxAgents || 1,
    runMode: s.runMode ?? "rolling",
    batchSize: s.batchSize || 2,
    batch: state.board.batch ?? [],
    paused: !!s.paused,
    oneShot: oneShotRun,
  };
}

/** What the queue panel shows: why each queued task waits, and the start groups. */
export function queuePreview(state: BoardState) {
  const input = schedInput(state);
  const phases = new Map<string, { phase: number; after: string[] }>();
  for (const id of input.queue) {
    const m = input.tasks.get(id)?.meta;
    if (m?.phase != null) phases.set(id, { phase: m.phase, after: m.depends });
  }
  return { order: input.queue, waiting: schedule(input).waiting, groups: previewGroups(input), phases };
}

/** root::id of agents being launched or reaped right now (their task file is in flux). */
const busyKeys = new Set<string>();
const keyOf = (root: string, id: string) => `${trim(root)}::${id}`;

async function launch(root: string, task: Task): Promise<boolean> {
  const key = keyOf(root, task.id);
  if (busyKeys.has(key)) return false;
  busyKeys.add(key);
  try {
    return await launchInner(root, task);
  } finally {
    busyKeys.delete(key);
  }
}

async function launchInner(root: string, task: Task, mode: AgentMode = "work"): Promise<boolean> {
  const project = projectForRoot(root);
  if (!project) {
    useTasks.getState().setNotice(`Open ${root} as a project to run an agent.`, true);
    return false;
  }
  // Make sure .tcon/PROTOCOL.md exists (the prompt points at it).
  if (hasBackend()) await tasksApi.init(root).catch(() => {});
  const ws = useWorkspace.getState();
  const model = projectModel(project);
  const modelFlag = model === "default" ? "" : ` --model ${shq(model)}`;
  // Isolation: a work agent gets its own branch and worktree (outside the repo).
  let wt: WorktreeInfo | undefined;
  const settings = useTasks.getState().boards[trim(root)]?.state?.board.settings;
  if (mode === "work" && settings?.isolation === "worktree" && hasBackend()) {
    try {
      // Unmerged dependency branches are the starting point, so their code is in the worktree.
      wt = await tasksApi.worktreeAdd(project.rootPath, task.id, planMeta(task).depends.map((d) => `tcon/${d}`));
    } catch (e) {
      useTasks.getState().setNotice(`${task.id}: couldn't create a worktree (${e}). Not started.`, true);
      await useTasks.getState().update(root, task.id, { agent: "failed", log: `Couldn't create a git worktree: ${e}` });
      return false;
    }
  }
  const prep: string[] = [`cd ${shq(wt?.path ?? project.rootPath)}`];
  if (wt && settings?.linkNodeModules) {
    const nm = `${trim(project.rootPath)}/node_modules`;
    prep.push(`{ [ -d ${shq(nm)} ] && [ ! -e node_modules ] && ln -s ${shq(nm)} node_modules; true; }`);
  }
  if (wt && settings?.worktreeSetup.trim()) prep.push(`{ ${settings.worktreeSetup.trim()} ; }`);
  // A known session id lets tCon resume this exact conversation later (restart, usage limit).
  const session = mode === "work" ? crypto.randomUUID() : "";
  const sessionFlag = session ? ` --session-id ${session}` : "";
  const cmd = `${prep.join(" && ")} && claude${modelFlag}${sessionFlag} ${shq(buildPrompt(task, project.rootPath, mode, wt))}`;
  const paneId = ws.addTerminal(project.id, {
    claude: true,
    command: cmd,
    title: `${task.id} · ${oneLine(task.title)}`.slice(0, 60),
    // Not restored after a restart: re-running the initial prompt would start the task over.
    ephemeral: true,
    ...AGENT_TAB,
  });
  if (!paneId) return false;
  if (mode === "plan") {
    await useTasks.getState().update(root, task.id, { agent: "planning", paneId, log: "Claude planner started in tCon" });
    return true;
  }
  const status = task.status === "inbox" || task.status === "todo" ? "in-progress" : undefined;
  const wtPatch = wt ? { worktree: wt.path, branch: wt.branch } : {};
  retries.delete(keyOf(root, task.id));
  await useTasks.getState().update(root, task.id, { agent: "running", paneId, status, session, ...wtPatch, log: wt ? `Claude agent started in tCon (worktree ${wt.branch}${wt.from?.length ? `, based on ${wt.from.join(" + ")}` : ""})` : "Claude agent started in tCon" });
  return true;
}

/** Start a Claude agent for a card with a custom prompt in `cwd` (the review agent). It gets
 *  its own session id, so it can be resumed like any task agent. */
export async function launchCustomAgent(root: string, task: Task, cwd: string, prompt: string, log: string): Promise<boolean> {
  const project = projectForRoot(root);
  if (!project) return false;
  const key = keyOf(root, task.id);
  if (busyKeys.has(key)) return false;
  busyKeys.add(key);
  try {
    if (hasBackend()) await tasksApi.init(root).catch(() => {});
    const model = projectModel(project);
    const modelFlag = model === "default" ? "" : ` --model ${shq(model)}`;
    const session = crypto.randomUUID();
    const cmd = `cd ${shq(cwd)} && claude${modelFlag} --session-id ${session} ${shq(prompt)}`;
    const paneId = useWorkspace.getState().addTerminal(project.id, { claude: true, command: cmd, title: `${task.id} · ${oneLine(task.title)}`.slice(0, 60), ephemeral: true, ...AGENT_TAB });
    if (!paneId) return false;
    await useTasks.getState().update(root, task.id, { agent: "running", paneId, session, log });
    return true;
  } finally {
    busyKeys.delete(key);
  }
}

/** Split `items` into at most `n` chunks of near-equal size, keeping order. */
export function chunk<T>(items: T[], n: number): T[][] {
  const k = Math.max(1, Math.min(n, items.length));
  const size = Math.ceil(items.length / k);
  const out: T[][] = [];
  for (let i = 0; i < items.length; i += size) out.push(items.slice(i, i + size));
  return out;
}

/** "Plan with Claude": triage agents that write a plan for each task and move it to Todo,
 *  without touching code. Tasks are split over up to `maxAgents` planner sessions; planning
 *  doesn't wait for a free slot (planners only edit the task files). */
export async function planTasks(root: string, ids: string[]): Promise<number> {
  root = trim(root);
  const store = useTasks.getState();
  await store.load(root);
  const state = useTasks.getState().boards[root]?.state;
  const project = projectForRoot(root);
  if (!state) return 0;
  if (!project) {
    store.setNotice(`Open ${root} as a project to run an agent.`, true);
    return 0;
  }
  const tasks = ids
    .map((id) => state.tasks.find((t) => t.id === id))
    .filter((t): t is Task => !!t && t.status !== "done" && !(livePane(t) && ["running", "blocked", "planning"].includes(t.agent)));
  if (!tasks.length) return 0;
  if (hasBackend()) await tasksApi.init(root).catch(() => {});
  const model = projectModel(project);
  const modelFlag = model === "default" ? "" : ` --model ${shq(model)}`;
  let started = 0;
  for (const group of chunk(tasks, Math.max(1, state.board.settings.maxAgents || 1))) {
    const keys = group.map((t) => keyOf(root, t.id));
    if (keys.some((k) => busyKeys.has(k))) continue;
    keys.forEach((k) => busyKeys.add(k));
    try {
      const cmd = `cd ${shq(project.rootPath)} && claude${modelFlag} ${shq(buildPlanPrompt(group, project.rootPath))}`;
      const title = group.length === 1 ? `Plan ${group[0].id} · ${oneLine(group[0].title)}` : `Plan ${group.map((t) => t.id).join(", ")}`;
      const paneId = useWorkspace.getState().addTerminal(project.id, { claude: true, command: cmd, title: title.slice(0, 60), ephemeral: true, ...AGENT_TAB });
      if (!paneId) continue;
      for (const t of group) await useTasks.getState().update(root, t.id, { agent: "planning", paneId, log: "Claude planner started in tCon" });
      started += group.length;
    } finally {
      keys.forEach((k) => busyKeys.delete(k));
    }
  }
  return started;
}

/** "Let Claude work on this": start now, or queue when the board's agent limit is reached. */
export async function startAgent(root: string, id: string): Promise<void> {
  root = trim(root);
  const store = useTasks.getState();
  await store.load(root);
  const state = useTasks.getState().boards[root]?.state;
  const task = state?.tasks.find((t) => t.id === id);
  if (!state || !task) return;
  if (livePane(task) && (task.agent === "running" || task.agent === "blocked" || task.agent === "planning")) {
    openAgentTerminal(root, id);
    return;
  }
  if ((task.agent === "interrupted" || task.agent === "limited") && isSessionId(task.session)) {
    await resumeAgent(root, id, "Resumed by user");
    return;
  }
  if (busyCount(state) >= Math.max(1, state.board.settings.maxAgents || 1)) {
    await enqueue(root, [id]);
    return;
  }
  await launch(root, task);
}

/** Add tasks to the run queue (at the board's pickup position, or `position`) and pump it. */
export async function enqueue(root: string, ids: string[], position?: string): Promise<void> {
  root = trim(root);
  const store = useTasks.getState();
  const state = store.boards[root]?.state;
  if (!state) return;
  const byId = new Map(state.tasks.map((t) => [t.id, t]));
  const fresh = ids.filter((id) => {
    const t = byId.get(id);
    return t && t.status !== "done" && !(livePane(t) && ["running", "blocked", "planning"].includes(t.agent));
  });
  if (!fresh.length) return;
  for (const id of fresh) {
    if (byId.get(id)?.agent !== "queued") await store.update(root, id, { agent: "queued", log: "Queued for a Claude agent" });
  }
  const cur = useTasks.getState().boards[root]?.state ?? state;
  const order = insertIntoQueue(queueOrder(cur).filter((id) => !fresh.includes(id)), fresh, position ?? cur.board.settings.pickupPosition ?? "end", (id) => byId.get(id)?.priority ?? "none");
  await store.setQueue(root, order);
  void pumpQueue(root);
}

/** Drag-and-drop reorder of the run queue. */
export async function reorderQueue(root: string, order: string[]): Promise<void> {
  await useTasks.getState().setQueue(trim(root), order);
  void pumpQueue(root);
}

// ---------------- stop / resume (queue pause) ----------------

/** Roots where "Stop after current" waits for running agents (notify when they're done). */
const stopping = new Set<string>();
/** Roots where "Start next only" may start exactly one agent despite the pause. */
const oneShot = new Set<string>();

export async function stopAfterCurrent(root: string): Promise<void> {
  root = trim(root);
  await useTasks.getState().saveSettings(root, { paused: true });
  const state = useTasks.getState().boards[root]?.state;
  if (state && busyCount(state) > 0) stopping.add(root);
  else useTasks.getState().setNotice(`Queue stopped${state ? ` — ${queueOrder(state).length} waiting` : ""}.`);
}

export async function resumeQueue(root: string): Promise<void> {
  root = trim(root);
  stopping.delete(root);
  oneShot.delete(root);
  await useTasks.getState().saveSettings(root, { paused: false });
  void pumpQueue(root);
}

/** Start exactly one queued task, then stay stopped. */
export async function startNextOnly(root: string): Promise<void> {
  root = trim(root);
  oneShot.add(root);
  if (!useTasks.getState().boards[root]?.state?.board.settings.paused) await useTasks.getState().saveSettings(root, { paused: true });
  void pumpQueue(root);
}

/** Stop the queue and every running agent of the board now. */
export async function stopAllNow(root: string): Promise<void> {
  root = trim(root);
  await useTasks.getState().saveSettings(root, { paused: true });
  stopping.delete(root);
  const state = useTasks.getState().boards[root]?.state;
  for (const id of state ? runningIds(state) : []) await stopAgent(root, id, { pump: false });
  for (const t of state?.tasks ?? []) {
    if (t.agent === "planning" && livePane(t)) await stopAgent(root, t.id, { pump: false });
  }
}

/** Roots of loaded boards (for the global stop / resume). */
export const boardRoots = () => Object.keys(useTasks.getState().boards).filter((r) => useTasks.getState().boards[r]?.state && projectForRoot(r));

/** Notify once a stopped queue has drained, or when all queued work is finished. */
const hadWork = new Set<string>();
function checkDrained(root: string, state: BoardState) {
  const busy = busyCount(state);
  const waiting = queueOrder(state).length;
  const name = projectForRoot(root)?.name ?? root;
  if (stopping.has(root) && busy === 0) {
    stopping.delete(root);
    const text = `Queue stopped — ${waiting} waiting`;
    useTasks.getState().setNotice(`${name}: ${text}. Resume it from the board header.`);
    void notifyTask(`${name} · ${text}`, "The running agents have finished.");
  }
  if (busy > 0 || waiting > 0) hadWork.add(root);
  else if (hadWork.delete(root) && !state.board.settings.paused) {
    void notifyTask(`${name} · run queue finished`, "Every queued task has been worked on.");
  }
}

export async function stopAgent(root: string, id: string, opts: { pump?: boolean } = {}): Promise<void> {
  root = trim(root);
  const task = taskById(root, id);
  if (!task) return;
  const pane = livePane(task);
  if (pane) {
    const ws = useWorkspace.getState();
    const found = findPane(ws, pane);
    if (found) {
      const [project] = found;
      // Closing the last terminal of a project closes the project, so only interrupt then.
      const others = Object.keys(project.panes).length > 1 || project.editorGroups.some((g) => g.tabs.length);
      if (others) ws.closePane(project.id, pane);
      else void api.ptyWrite(pane, "\x1b\x03").catch(() => {});
    }
  }
  await useTasks.getState().update(root, id, { agent: "idle", paneId: "", log: task.agent === "queued" ? "Removed from the agent queue" : "Agent stopped by user" });
  const st = useTasks.getState().boards[root]?.state;
  if (st?.board.runQueue?.includes(id)) await useTasks.getState().setQueue(root, st.board.runQueue.filter((x) => x !== id));
  if (opts.pump !== false) void pumpQueue(root);
}

export function openAgentTerminal(root: string, id: string): boolean {
  const task = taskById(root, id);
  const pane = task && livePane(task);
  const found = pane ? findPane(useWorkspace.getState(), pane) : null;
  if (!found || !pane) return false;
  const ws = useWorkspace.getState();
  ws.setActive(found[0].id);
  ws.focusPane(found[0].id, pane);
  requestAnimationFrame(() => terminals.focus(pane));
  return true;
}

/** Open the Claude chat that worked on a task: its live agent terminal, or else its session
 *  resumed (`claude --resume`) in a new terminal, to read what it did or ask follow-ups. */
export function openAgentChat(root: string, id: string): boolean {
  if (openAgentTerminal(root, id)) return true;
  const task = taskById(root, id);
  const project = projectForRoot(root);
  if (!task || !project || !hasAgentChat(task)) return false;
  const cwd = task.worktree || project.rootPath;
  // A merged task's worktree may be gone; Claude then looks for the session in the project root.
  const cd = task.worktree ? `{ cd ${shq(cwd)} 2>/dev/null || cd ${shq(project.rootPath)}; }` : `cd ${shq(cwd)}`;
  const model = projectModel(project);
  const modelFlag = model === "default" ? "" : ` --model ${shq(model)}`;
  const paneId = useWorkspace.getState().addTerminal(project.id, {
    claude: true,
    command: `${cd} && claude${modelFlag} --resume ${task.session}`,
    title: `${id} · chat`,
    ephemeral: true,
  });
  if (!paneId) return false;
  useWorkspace.getState().setActive(project.id);
  return true;
}

/** The task has a chat to open: a live agent terminal, or a recorded session that isn't
 *  waiting to be resumed as an agent (interrupted / limited agents resume instead). */
export function hasAgentChat(task: Task): boolean {
  if (livePane(task)) return true;
  if (task.agent === "interrupted" || task.agent === "limited" || task.agent === "running" || task.agent === "blocked") return false;
  return isSessionId(task.session);
}

// ---------------- closing finished agents' terminals ----------------

const closing = new Set<string>();
/** Close an agent's pane once Claude has finished its turn. Waits (up to ~3 min) while Claude
 *  is still working or while you're looking at the terminal; never closes a project's last one. */
function closeWhenFinished(paneId: string, stillFinished: () => boolean) {
  if (closing.has(paneId)) return;
  closing.add(paneId);
  let tries = 0;
  const check = () => {
    const ws = useWorkspace.getState();
    const found = findPane(ws, paneId);
    if (!found || !closeAgentTerminals() || !stillFinished()) return void closing.delete(paneId);
    const [project, pane] = found;
    const tab = project.terminalTabs.find((t) => paneIds(t.layout).includes(paneId));
    const watching = ws.activeProjectId === project.id && project.activeTerminalTabId === tab?.id && !project.panelHidden;
    const working = !pane.exited && ws.statuses[paneId]?.state === "working";
    const others = Object.keys(project.panes).length > 1 || project.editorGroups.some((g) => g.tabs.length);
    if (others && !watching && !working) {
      closing.delete(paneId);
      ws.closePane(project.id, paneId);
      return;
    }
    if (++tries >= 36) return void closing.delete(paneId);
    window.setTimeout(check, 5000);
  };
  window.setTimeout(check, 4000);
}

/** Agents that finished between two loads of a board: close their terminals. */
function closeFinishedAgents(root: string, prev: BoardState, next: BoardState) {
  if (!closeAgentTerminals()) return;
  const before = new Map(prev.tasks.map((t) => [t.id, t]));
  for (const t of next.tasks) {
    const was = before.get(t.id);
    if (!was || !t.paneId) continue;
    const pane = t.paneId;
    if (t.agent === "done" && was.agent !== "done") {
      closeWhenFinished(pane, () => taskById(root, t.id)?.agent === "done");
    } else if (was.agent === "planning" && t.agent !== "planning") {
      // One planner can plan several tasks: close it when none of them is still planning.
      const planning = () => !!useTasks.getState().boards[root]?.state?.tasks.some((x) => x.paneId === pane && x.agent === "planning");
      if (!planning()) closeWhenFinished(pane, () => !planning());
    }
  }
}

// ---------------- usage reserve ----------------

/** Global settings (settings.json): how much of the 5h / weekly limit automation leaves unused. */
export const USAGE_RESERVE_5H_SETTING = "agents.usageReserve5h";
export const USAGE_RESERVE_WEEKLY_SETTING = "agents.usageReserveWeekly";
export const USAGE_RESUME_SETTING = "agents.usageResumeAfterReset";

const globalReserve = (): UsageReserve => {
  const s = useTheming.getState().settings;
  const n = (v: unknown) => (typeof v === "number" && v > 0 ? Math.min(95, Math.round(v)) : 0);
  return { session: n(s[USAGE_RESERVE_5H_SETTING]), weekly: n(s[USAGE_RESERVE_WEEKLY_SETTING]) };
};

/** The reserve and resume choice that apply to a board (its own override, else the global one). */
export function boardUsagePolicy(settings: BoardState["board"]["settings"]) {
  const reserve = effectiveReserve({ session: settings.usageReserve5h ?? -1, weekly: settings.usageReserveWeekly ?? -1 }, globalReserve());
  const resume = effectiveResume(settings.usageResume ?? "global", useTheming.getState().settings[USAGE_RESUME_SETTING] === true);
  return { reserve, resume };
}

export interface UsageHold { reason: string; resetAt: number | null; resume: boolean }
/** Boards whose queue waits to protect the usage reserve (root → why). Shown in the Run queue panel. */
export const useUsageHolds = create<{ holds: Record<string, UsageHold> }>(() => ({ holds: {} }));
const setHold = (root: string, hold: UsageHold | null) =>
  useUsageHolds.setState((s) => {
    const cur = s.holds[root];
    if (!hold && !cur) return s;
    if (hold && cur && cur.reason === hold.reason && cur.resetAt === hold.resetAt && cur.resume === hold.resume) return s;
    const holds = { ...s.holds };
    if (hold) holds[root] = hold;
    else delete holds[root];
    return { holds };
  });
const holdTimers = new Map<string, number>();
const holdNotified = new Set<string>();

/** Is the queue held back by the usage reserve right now? Also arms the auto-resume timer. */
function usageHold(root: string, state: BoardState): UsageHold | null {
  const { reserve, resume } = boardUsagePolicy(state.board.settings);
  const acc = useAccounts.getState();
  const check = reserve.session || reserve.weekly ? checkBudget(reserve, acc.usage[acc.activeId], Date.now()) : null;
  if (!check?.blocked || queueOrder(state).length === 0) {
    setHold(root, null);
    holdNotified.delete(root);
    window.clearTimeout(holdTimers.get(root));
    holdTimers.delete(root);
    return null;
  }
  const hold: UsageHold = { reason: check.reason, resetAt: check.resetAt, resume };
  setHold(root, hold);
  const name = projectForRoot(root)?.name ?? root;
  if (!holdNotified.has(root)) {
    holdNotified.add(root);
    const when = check.resetAt ? formatReset(check.resetAt) : null;
    void notifyTask(`${name} · usage reserve`, `${check.reason}. ${resume ? `The queue continues${when ? ` after the reset (${when})` : " once the limit resets"}.` : "The queue is stopped; resume it when you want."}`);
  }
  if (!resume) {
    // No automatic continuation: stop the queue like "Stop after current" so it stays stopped after the reset.
    if (!state.board.settings.paused) void useTasks.getState().saveSettings(root, { paused: true });
  } else if (check.resetAt && !holdTimers.has(root)) {
    holdTimers.set(root, window.setTimeout(() => {
      holdTimers.delete(root);
      void pumpQueue(root);
    }, resumeDelay(check.resetAt, Date.now())));
  }
  return hold;
}

/** Start whatever the scheduler says may start now (run mode, free slots, dependencies,
 *  file conflicts, pause). */
const pumping = new Set<string>();
export async function pumpQueue(root: string): Promise<void> {
  root = trim(root);
  if (pumping.has(root)) return;
  pumping.add(root);
  try {
    for (let guard = 0; guard < 32; guard++) {
      const state = useTasks.getState().boards[root]?.state;
      if (!state || !projectForRoot(root)) return;
      // Offline: the queue waits (paused) and carries on when the connection is back.
      if (!isOnline()) return;
      // Usage reserve: keep the rest of the 5h / weekly limit for the user. "Next only" is an explicit request and goes through.
      if (!oneShot.has(root) && usageHold(root, state)) {
        checkDrained(root, state);
        return;
      }
      const input = schedInput(state, oneShot.has(root));
      const r = schedule(input);
      if (!r.start.length) {
        checkDrained(root, state);
        return;
      }
      if (oneShot.delete(root)) useTasks.getState().setNotice("Started the next task; the queue stays stopped.");
      const rest = input.queue.filter((id) => !r.start.includes(id));
      await useTasks.getState().setQueue(root, rest, r.batch);
      let launched = 0;
      for (const id of r.start) {
        const t = state.tasks.find((x) => x.id === id);
        if (t && (await launch(root, t))) launched++;
      }
      if (!launched) return;
    }
  } finally {
    pumping.delete(root);
  }
}

// ---------------- interrupted / limited agents ----------------

/** root::id → automatic resume attempts after an error exit. */
const retries = new Map<string, number>();
const MAX_RETRIES = 3;

/** Continue an agent's own Claude session in a new pane (`claude --resume <session>`). */
export async function resumeAgent(root: string, id: string, why = "Resumed", customPrompt?: string): Promise<boolean> {
  root = trim(root);
  const key = keyOf(root, id);
  if (busyKeys.has(key)) return false;
  const task = taskById(root, id);
  const project = projectForRoot(root);
  if (!task || !project) return false;
  if (!isSessionId(task.session)) {
    await useTasks.getState().update(root, id, { agent: "idle", paneId: "", log: `${why} — no session to resume, start it again` });
    return false;
  }
  if (livePane(task)) return false;
  busyKeys.add(key);
  try {
    const model = projectModel(project);
    const modelFlag = model === "default" ? "" : ` --model ${shq(model)}`;
    const cwd = task.worktree || project.rootPath;
    const prompt = customPrompt ?? oneLine(`Continue tCon task ${id} where you left off: check the ## Progress log in
      ${trim(project.rootPath)}/.tcon/tasks/${id}.md and the git state, then carry on with the protocol.`);
    const cmd = `cd ${shq(cwd)} && claude${modelFlag} --resume ${task.session} ${shq(prompt)}`;
    const paneId = useWorkspace.getState().addTerminal(project.id, { claude: true, command: cmd, title: `${id} · ${oneLine(task.title)}`.slice(0, 60), ephemeral: true, ...AGENT_TAB });
    if (!paneId) return false;
    await useTasks.getState().update(root, id, { agent: "running", paneId, log: `${why} — Claude session resumed` });
    return true;
  } finally {
    busyKeys.delete(key);
  }
}

/** root::id → agents parked until the connection is back. */
const netWaiting = new Set<string>();

/** Park an interrupted agent until the network returns (logged once). */
async function waitForNetwork(root: string, id: string, why: string) {
  const key = keyOf(root, id);
  const first = !netWaiting.has(key);
  netWaiting.add(key);
  await useTasks.getState().update(root, id, { agent: "interrupted", paneId: "", ...(first ? { log: `${why} — offline, will resume when the connection is back` } : {}) });
}

/** The connection is back: continue the parked agents and let the queues start more. */
async function onNetworkBack() {
  const parked = [...netWaiting];
  netWaiting.clear();
  for (const key of parked) {
    const at = key.lastIndexOf("::");
    const root = key.slice(0, at);
    const id = key.slice(at + 2);
    const t = taskById(root, id);
    if (t?.agent === "interrupted" && !livePane(t)) await resumeAgent(root, id, "Network is back");
  }
  for (const root of Object.keys(useTasks.getState().boards)) {
    const st = useTasks.getState().boards[root]?.state;
    if (st) offerResume(root, st);
    void pumpQueue(root);
  }
}

/** Mark agents whose tCon pane is gone (closed, exited, app restarted). Agents with a session
 *  become `interrupted` (resumable); an error exit is retried with backoff. */
async function reapDeadAgents(root: string) {
  if (!useWorkspace.getState().loaded) return;
  const state = useTasks.getState().boards[root]?.state;
  if (!state || !projectForRoot(root)) return;
  let changed = false;
  for (const stale of state.tasks) {
    const key = keyOf(root, stale.id);
    const t = taskById(root, stale.id);
    if (!t || busyKeys.has(key) || !t.paneId || !(t.agent === "running" || t.agent === "blocked" || t.agent === "planning") || livePane(t)) continue;
    busyKeys.add(key);
    changed = true;
    try {
      if (t.agent === "planning") {
        await useTasks.getState().update(root, t.id, { agent: "idle", paneId: "", log: "Planner terminal closed before the plan was finished" });
        continue;
      }
      if (!isSessionId(t.session)) {
        await useTasks.getState().update(root, t.id, { agent: "idle", paneId: "", log: "Agent terminal closed — session ended" });
        continue;
      }
      const found = findPane(useWorkspace.getState(), t.paneId);
      const errored = !!found && found[1].exited && (found[1].exitCode ?? 0) !== 0;
      const n = retries.get(key) ?? 0;
      // An error exit with no network is not the agent's fault: wait, don't count a retry.
      if (errored && !(await checkOnline())) {
        await waitForNetwork(root, t.id, "Claude exited and the network is down");
        continue;
      }
      if (errored && n < MAX_RETRIES) {
        retries.set(key, n + 1);
        const delay = 5000 * 4 ** n;
        await useTasks.getState().update(root, t.id, { agent: "interrupted", log: `Claude exited with an error — retrying in ${Math.round(delay / 1000)} s (${n + 1}/${MAX_RETRIES})` });
        window.setTimeout(() => {
          const cur = taskById(root, t.id);
          if (cur?.agent !== "interrupted") return;
          void checkOnline().then((up) => {
            if (up) return void resumeAgent(root, t.id, `Retry ${n + 1}`);
            retries.set(key, n); // the outage doesn't use up a retry
            void waitForNetwork(root, t.id, "Network is down");
          });
        }, delay);
      } else if (errored) {
        retries.delete(key);
        await useTasks.getState().update(root, t.id, { agent: "failed", paneId: "", log: `Claude kept exiting with an error (${MAX_RETRIES} retries) — giving up` });
        void notifyTask(`${projectForRoot(root)?.name ?? root} · ${t.id} failed`, "Claude kept exiting with an error.");
      } else {
        await useTasks.getState().update(root, t.id, { agent: "interrupted", paneId: "", log: "Interrupted — the agent's terminal is gone; its session can be resumed" });
      }
    } finally {
      busyKeys.delete(key);
    }
  }
  if (changed) void pumpQueue(root);
}

/** Interrupted agents found on a board: resume them, or ask (once per app run). */
const askedResume = new Set<string>();
function offerResume(root: string, state: BoardState) {
  for (const t of state.tasks) {
    if (t.agent !== "interrupted" || livePane(t)) continue;
    const key = keyOf(root, t.id);
    if (askedResume.has(key) || retries.has(key) || netWaiting.has(key)) continue;
    if (!isOnline()) {
      void waitForNetwork(root, t.id, "Interrupted");
      continue;
    }
    askedResume.add(key);
    if (state.board.settings.resumeInterrupted === "auto") void resumeAgent(root, t.id, "Resumed after an interruption");
    else useTasks.getState().pushPrompt({ root, taskId: t.id, title: t.title, kind: "resume" });
  }
}

/** Boards tCon paused because of a usage limit (resumed with the agents). */
const limitPaused = new Set<string>();
const limitTimers = new Map<string, number>();

async function onLimit(paneId: string, message: string, resetAt: number | null) {
  for (const root of Object.keys(useTasks.getState().boards)) {
    const st = useTasks.getState().boards[root]?.state;
    const t = st?.tasks.find((x) => x.paneId === paneId && (x.agent === "running" || x.agent === "blocked"));
    if (!st || !t) continue;
    const when = resetAt ? new Date(resetAt * 1000).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" }) : null;
    await useTasks.getState().update(root, t.id, { agent: "limited", log: `Paused — usage limit${when ? `, resets ${when}` : ""}` });
    if (!st.board.settings.paused) {
      limitPaused.add(root);
      await useTasks.getState().saveSettings(root, { paused: true });
    }
    // Auto-switch: a switch moves limited agents via the account subscription below.
    const outcome = await handleLimit(paneId, message, resetAt, { boardOptIn: st.board.settings.autoSwitchAccount });
    if (outcome.kind === "move") void onAccountSwitch(outcome.prevConfig);
    const name = projectForRoot(root)?.name ?? root;
    if (outcome.kind !== "switched" && outcome.kind !== "move") {
      void notifyTask(`${name} · usage limit`, `${t.id} paused${when ? ` until ${when}` : ""}.${outcome.kind === "exhausted" ? "" : " Switch accounts to continue now."}`);
    }
    if (resetAt) {
      window.clearTimeout(limitTimers.get(root));
      const ms = Math.max(30_000, resetAt * 1000 - Date.now() + 60_000);
      limitTimers.set(root, window.setTimeout(() => void resumeLimited(root, "Usage limit reset"), ms));
    }
    return;
  }
  // Not a task agent: switch accounts (and resume it there) or tell the user about the session.
  const found = findPane(useWorkspace.getState(), paneId);
  const outcome = await handleLimit(paneId, message, resetAt, { restartPane: true });
  if (found && (outcome.kind === "off" || outcome.kind === "foreign")) void notifyTask(`${found[0].name} · Claude usage limit`, message);
}

/** Continue agents paused by a usage limit (after the reset, or on another account). */
export async function resumeLimited(root: string, why: string): Promise<void> {
  root = trim(root);
  limitTimers.delete(root);
  const st = useTasks.getState().boards[root]?.state;
  for (const t of st?.tasks ?? []) {
    if (t.agent !== "limited") continue;
    const pane = livePane(t);
    if (pane) {
      void api.ptyWrite(pane, `Continue where you left off on task ${t.id}.\r`).catch(() => {});
      await useTasks.getState().update(root, t.id, { agent: "running", log: `${why} — continuing` });
    } else {
      await resumeAgent(root, t.id, why);
    }
  }
  if (limitPaused.delete(root)) await resumeQueue(root);
}

/** Account switched: move limited / interrupted agents to the new account and continue. */
async function onAccountSwitch(prevConfig: string | null) {
  const newConfig = accountEnv().CLAUDE_CONFIG_DIR ?? null;
  for (const root of Object.keys(useTasks.getState().boards)) {
    const st = useTasks.getState().boards[root]?.state;
    const project = projectForRoot(root);
    if (!st || !project) continue;
    let moved = false;
    for (const t of st.tasks) {
      if ((t.agent !== "limited" && t.agent !== "interrupted") || !isSessionId(t.session)) continue;
      await sessionsApi.copy(prevConfig, newConfig, t.worktree || project.rootPath, t.session).catch(() => false);
      const pane = livePane(t);
      if (pane) {
        const ws = useWorkspace.getState();
        if (Object.keys(project.panes).length > 1) ws.closePane(project.id, pane);
      }
      await useTasks.getState().update(root, t.id, { paneId: "" });
      await resumeAgent(root, t.id, "Switched account");
      moved = true;
    }
    if (moved && limitPaused.delete(root)) await resumeQueue(root);
  }
}

async function skillDirs(): Promise<string[]> {
  const home = await api.homeDir();
  return [`${home}/.claude`, ...useAccounts.getState().accounts.map((a) => a.configDir).filter((d): d is string => !!d)];
}

/** Install the tcon-tasks skill into ~/.claude and every configured account's config dir. */
export async function installSkill(): Promise<string[]> {
  return tasksApi.installSkill(await skillDirs());
}

/** Bring installed copies of the skill up to date with this tCon version. */
async function refreshInstalledSkill() {
  if (!hasBackend()) return;
  try {
    const updated = await tasksApi.refreshSkill(await skillDirs());
    if (updated.length) useTasks.getState().setNotice(`Updated the tcon-tasks skill to this tCon version (${updated.length} location${updated.length === 1 ? "" : "s"}).`);
  } catch {
    /* best effort */
  }
}

// ---------------- runtime ----------------

/** Desktop notifications when an agent gets blocked, fails or finishes (written by Claude). */
function notifyTransitions(root: string, prev: BoardState, next: BoardState) {
  const before = new Map(prev.tasks.map((t) => [t.id, t.agent]));
  const name = projectForRoot(root)?.name ?? root;
  for (const t of next.tasks) {
    const was = before.get(t.id);
    if (was === undefined || was === t.agent) continue;
    if (t.agent === "blocked") void notifyTask(`${name} · ${t.id} needs you`, t.title, t.paneId);
    else if (t.agent === "failed") void notifyTask(`${name} · ${t.id} failed`, t.title);
    else if (t.agent === "done" && (was === "running" || was === "blocked")) void notifyTask(`${name} · ${t.id} is ready for review`, t.title);
  }
}

/** Collect new Inbox cards for a moment so a burst of captures shares one planner. */
const planBuffer = new Map<string, { ids: Set<string>; timer: number }>();
function schedulePlan(root: string, ids: string[]) {
  const cur = planBuffer.get(root) ?? { ids: new Set<string>(), timer: 0 };
  ids.forEach((id) => cur.ids.add(id));
  window.clearTimeout(cur.timer);
  cur.timer = window.setTimeout(() => {
    planBuffer.delete(root);
    void planTasks(root, [...cur.ids]);
  }, 2500);
  planBuffer.set(root, cur);
}

/** Blocked agents whose pane was seen waiting for the user, keyed `root|id`, and pending unblocks. */
const seenWaiting = new Set<string>();
const unblockTimers = new Map<string, number>();

/** Set `agent: running` again once a blocked agent's pane works on after the user answered. */
function checkUnblock() {
  const statuses = useWorkspace.getState().statuses;
  const live = new Set<string>();
  for (const [root, b] of Object.entries(useTasks.getState().boards)) {
    for (const t of b?.state?.tasks ?? []) {
      const key = `${root}|${t.id}`;
      const pane = livePane(t);
      const step = unblockStep(t.agent, !!pane, pane ? statuses[pane]?.state : undefined, seenWaiting.has(key));
      if (step === "forget") continue;
      live.add(key);
      if (step === "seen") {
        seenWaiting.add(key);
        window.clearTimeout(unblockTimers.get(key));
        unblockTimers.delete(key);
      } else if (step === "unblock" && !unblockTimers.has(key)) {
        unblockTimers.set(key, window.setTimeout(() => {
          unblockTimers.delete(key);
          const cur = taskById(root, t.id);
          const p = cur && livePane(cur);
          if (!cur || cur.agent !== "blocked" || !p || useWorkspace.getState().statuses[p]?.state !== "working") return;
          seenWaiting.delete(key);
          void useTasks.getState().update(root, t.id, { agent: "running", log: "Unblocked — continuing after your answer" });
        }, 1500));
      }
    }
  }
  for (const key of [...seenWaiting]) if (!live.has(key)) seenWaiting.delete(key);
  for (const [key, timer] of unblockTimers) if (!live.has(key)) { window.clearTimeout(timer); unblockTimers.delete(key); }
}

let runtimeInstalled = false;
/** Auto-pickup prompts, queue pumping and pane-death reaping. Call once (TasksHost). */
export function installAgentRuntime(): () => void {
  if (runtimeInstalled) return () => {};
  runtimeInstalled = true;
  window.setTimeout(() => void refreshInstalledSkill(), 3000);
  const offAutoSwitch = installAutoSwitch();
  const offNet = installNetworkWatch();
  const offBack = onBackOnline(() => void onNetworkBack());
  void checkOnline();

  const offLoad = onBoardLoaded((root, prev, next) => {
    // Never on the first load of a board.
    if (prev && projectForRoot(root)) {
      const before = new Map(prev.tasks.map((t) => [t.id, t.status]));
      const idle = (t: Task) => t.agent === "idle" || !t.agent;
      const s = next.board.settings;
      // A task (newly) entered Todo: ask, or queue it right away.
      const entered = next.tasks.filter((t) => t.status === "todo" && before.get(t.id) !== "todo" && idle(t));
      if (entered.length && s.autoPickup === "ask") {
        for (const t of entered) useTasks.getState().pushPrompt({ root, taskId: t.id, title: t.title });
      } else if (entered.length && s.autoPickup === "auto") {
        void enqueue(root, entered.map((t) => t.id));
      }
      // New Inbox cards get a planner.
      if (s.inboxAutoPlan && !s.paused) {
        const fresh = next.tasks.filter((t) => !before.has(t.id) && t.status === "inbox" && idle(t));
        if (fresh.length) schedulePlan(root, fresh.map((t) => t.id));
      }
    }
    if (prev) {
      notifyTransitions(root, prev, next);
      closeFinishedAgents(root, prev, next);
    }
    // A task that left Todo / got an agent no longer needs its prompt.
    for (const p of useTasks.getState().prompts) {
      if (p.root !== root) continue;
      const t = next.tasks.find((x) => x.id === p.taskId);
      if (!t || t.status !== "todo" || (t.agent !== "idle" && t.agent !== "")) useTasks.getState().dismissPrompt(p.key);
    }
    void reapDeadAgents(root).then(() => {
      const st = useTasks.getState().boards[root]?.state;
      if (st) offerResume(root, st);
      return pumpQueue(root);
    });
  });

  // Panes closing / exiting frees agent slots.
  let timer: number | undefined;
  const offWs = useWorkspace.subscribe((s, prev) => {
    if (s.projects === prev.projects && s.loaded === prev.loaded) return;
    window.clearTimeout(timer);
    timer = window.setTimeout(() => {
      for (const root of Object.keys(useTasks.getState().boards)) void reapDeadAgents(root);
    }, 800);
  });

  const offLimit = listen<{ paneId: string; hit: { message: string; resetAt: number | null } }>("pane-limit", ({ payload }) =>
    void onLimit(payload.paneId, payload.hit.message, payload.hit.resetAt),
  );
  let lastConfig = accountEnv().CLAUDE_CONFIG_DIR ?? null;
  const offAcct = useAccounts.subscribe((s, prev) => {
    if (s.activeId === prev.activeId) return;
    const was = lastConfig;
    lastConfig = accountEnv().CLAUDE_CONFIG_DIR ?? null;
    void onAccountSwitch(was);
  });

  // A blocked agent working again after the user's answer gets unblocked.
  const offUnblockWs = useWorkspace.subscribe((s, prev) => {
    if (s.statuses !== prev.statuses) checkUnblock();
  });
  const offUnblockTasks = useTasks.subscribe((s, prev) => {
    if (s.boards !== prev.boards) checkUnblock();
  });

  // New usage readings (or a reset) can lift or start a hold.
  const offUsage = useAccounts.subscribe((s, prev) => {
    if (s.usage === prev.usage && s.activeId === prev.activeId) return;
    for (const root of Object.keys(useTasks.getState().boards)) void pumpQueue(root);
  });

  return () => {
    runtimeInstalled = false;
    offUsage();
    offAutoSwitch();
    offNet();
    offBack();
    offLoad();
    offWs();
    offAcct();
    offUnblockWs();
    offUnblockTasks();
    for (const t of unblockTimers.values()) window.clearTimeout(t);
    unblockTimers.clear();
    void offLimit.then((f) => f());
    window.clearTimeout(timer);
  };
}
