// Claude agents that work tasks: each runs in its own terminal pane (`claude '<prompt>'`) in the
// task's project, with the active account's env. The task file is the shared state: Claude
// updates status/agent/log per the tCon task protocol (.tcon/PROTOCOL.md = the tcon-tasks skill),
// and the app mirrors the pane's live OSC status (working / needs you / done) onto the card.
import { endGoalPatch } from "./goalLogic";
import { projectModel } from "../claudeModel";
import { agentWords, cardWords } from "./agentStatus";
import { api } from "../api";
import { findPane, useWorkspace } from "../store/workspace";
import { paneIds } from "../store/layout";
import { useAccounts } from "../store/accounts";
import { terminals } from "../terminal/registry";
import type { PaneStatus, Project } from "../types";
import { hasBackend, tasksApi, type StreamSchedIn } from "./api";
import { onBoardLoaded, taskById, useTasks } from "./store";
import type { AgentMode, BoardState, Task } from "./types";
import {
  allStreams,
  MAX_PARALLEL_STREAMS,
  MAX_TASKS_PER_STREAM,
  streamBranch,
  streamOfTask,
  type Plan,
  type StreamRef,
} from "./plan.ts";
import { approvedPlans, loadPlans, nextPlanId } from "./planStore";
import { notifyTask } from "../notify";
import { listen } from "../transport";
import { isSessionId, sessionsApi } from "../claudeSessions";
import { cardRole, roleAgent } from "./roles";
import { accountEnv } from "../store/accounts";
import { confirmLimit, handleLimit, installAutoSwitch } from "../autoSwitch";
import { useTheming } from "../theming/store";
import { create } from "zustand";
import { planPrompt, resumePrompt, SCHEDULED_NOTE, workPrompt } from "./prompts";
import { enforceWindow, scheduleOf } from "./scheduled";
import { pendingCount, taskStreamKey } from "./landingLogic";
import { isQueued, queueOrder } from "./queueOrder";
import { activeElsewhere, describeRunner, runnerOf, runsHere } from "./runnerLogic.ts";
import { loadMachine, myRunner } from "./machine";
import { boardSyncApi } from "../sync/api";
import { ask } from "@tauri-apps/plugin-dialog";
import { checkBudget, effectiveReserve, effectiveResume, resumeDelay, type UsageReserve } from "../usageBudget";
import { formatReset, type UsageWindow } from "../accountRotation";
import { STUCK, unblockStep, type UnblockMemo } from "./unblock";
import { lastInputAt } from "../terminal/promptAnswer";
import { checkOnline, installNetworkWatch, isOnline, onBackOnline } from "./network";
import { syncIntegrationOnStart, useIntegration } from "../integration/store";
import { installToolBridge } from "./toolBridge";
import { isRemotePath } from "../remote/paths";
import { remoteAgents } from "../remote/agents";
import { boardAccount, installQueueAccounts, queueAccountApi, type BoardAccount } from "./queueAccount";
import { pinHold } from "./queueAccountLogic";
import { AND, cdOrElse, group, isWindows, shq } from "../shellSyntax";

const trim = (p: string) => (p.length > 1 ? p.replace(/\/+$/, "") : p);

/** A project on another tCon (T-44): its host runs the agents. Hand the action over and reload. */
async function onHost(root: string, run: () => Promise<unknown>): Promise<boolean> {
  try {
    await run();
    return true;
  } catch (e) {
    useTasks.getState().setNotice(`The host refused: ${e instanceof Error ? e.message : String(e)}`, true);
    return false;
  } finally {
    void useTasks.getState().load(root);
  }
}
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

export type AgentViewKind =
  | "none"
  | "queued"
  | "planning"
  | "working"
  | "waiting"
  | "blocked"
  | "interrupted"
  | "limited"
  | "done"
  | "failed"
  | "detached";
export interface AgentView {
  kind: AgentViewKind;
  label: string;
  title: string;
}

/** What to show for a task's agent: the file's `agent:` state refined by the live pane status. */
export function agentView(task: Task, pane: PaneStatus | undefined, alive: boolean): AgentView {
  const a = task.agent;
  if (alive && pane?.state === "blocked")
    return {
      kind: "blocked",
      label: "Needs you",
      title: `Claude is waiting for you${pane.kind ? ` (${pane.kind})` : ""}${pane.msg ? ` — ${pane.msg}` : ""}`,
    };
  const w = (kind: AgentViewKind, agent = a, title?: string): AgentView => ({
    kind,
    label: agentWords(agent).label,
    title: title ?? agentWords(agent).title,
  });
  // The user answered and Claude carries on, but the file may still say blocked (T-92).
  if (a === "blocked" && alive && pane?.state === "working") return w("working", "running");
  if (a === "blocked") return w("blocked");
  if (a === "failed" || (alive && pane?.state === "error" && a === "running")) return w("failed", "failed");
  if (a === "queued") return w("queued");
  if (a === "interrupted") return w("interrupted");
  if (a === "limited") return w("limited");
  if (a === "planning") {
    if (task.paneId && !alive)
      return { kind: "detached", label: "Planner ended", title: "The planning agent's terminal is gone" };
    return w("planning");
  }
  if (a === "waiting") {
    const words = cardWords(task);
    return { kind: "queued", label: words.label, title: words.title };
  }
  if (a === "done") return w("done");
  if (a === "running") {
    if (!task.paneId) return w("working", "running", "A Claude session outside tCon is working on this");
    if (!alive) return { kind: "detached", label: "Session ended", title: "The agent's terminal is gone" };
    if (pane?.state === "idle" || pane?.state === "done")
      return { kind: "waiting", label: "Waiting", title: "Claude finished its turn — open the terminal to continue" };
    return w("working", "running", pane?.title || undefined);
  }
  return { kind: "none", label: "", title: "" };
}

export interface WorktreeInfo {
  path: string;
  branch: string;
  base: string;
  from?: string[];
}

export function buildPrompt(task: Task, root: string, mode: AgentMode = "work", wt?: WorktreeInfo): string {
  if (mode === "plan") return buildPlanPrompt([task], root);
  return workPrompt(task, root, wt);
}

/** Planner instructions when several tasks are planned together: the result is a plan file
 *  (phases → streams → tasks), not free text in each card. tCon validates it. */
function streamPlanInstructions(planId: string, others: Task[], existing: string[]): string {
  const context = others.length
    ? ` Other open tasks (for context; attach new work to them only if it really belongs together): ${others.map((t) => `${t.id} ("${oneLine(t.title)}", ${t.status})`).join(", ")}.`
    : "";
  const plans = existing.length
    ? ` Existing plans in .tcon/plans/: ${existing.join(", ")}; read them first, and don't change a plan whose status is "approved".`
    : "";
  return `You are planning these tasks as ONE batch: look at all of them and the code, then write the plan file .tcon/plans/${planId}.json (valid JSON, and nothing else in it).${context}${plans}
    Shape: {"version":1,"id":"${planId}","title":"…","status":"draft","created":"<ISO time>","phases":[{"id":1,"title":"…","land":"stream","streams":[{"id":"a","title":"…","tasks":["T-1","T-2"],"base":"","files":["src/x.ts","src/dir"],"land":"pr","reason":"why these belong in one branch"}]}],"mergeOrder":["a"],"notes":""}.
    Vocabulary: a phase is a set of streams that run in parallel; phase N+1 starts after phase N is done. A stream is ONE branch (tcon/${planId}-<stream id>) and ONE agent session that does its tasks in order, in one go.
    Rules: (1) tasks that touch the same component go into ONE stream, in the order they should be done. (2) Only put streams in the same phase when their "files" (files or folders) don't overlap; tCon rejects the plan otherwise. List files for every stream.
    (3) Prefer few, small branches: at most ${MAX_TASKS_PER_STREAM} tasks and ~15 commits per stream, at most ${MAX_PARALLEL_STREAMS} streams per phase; split bigger work into more phases. (4) Every stream lands on its own: "land":"pr" (own pull request), "merge", or "with:<stream id>"; set a phase's "land" to "phase" only when its streams are tiny and one pull request is enough. Never one giant pull request.
    (5) A task that needs another task's work goes into a later phase (or later in the same stream); a stream that builds on unmerged work of an earlier phase sets "base" to that stream's id, otherwise "" (the base branch). Also set depends: [T-x] in the frontmatter of tasks that need others.
    (6) "mergeOrder" lists all stream ids in the order they land; say in each stream's "reason" why it is grouped that way.
    Ids: plan "${planId}", streams and tasks as shown (lowercase letters/digits, max 12 chars). Also write a short readable overview to .tcon/plans/${planId}.md.
    For each task still write a short ## Plan (numbered steps, files, how to verify) in its card, set priority and labels if empty, then set status: todo and agent: idle and log "Triaged — plan ${planId}". Don't write Phase:/Depends:/Files: lines; the plan file replaces them.
    tCon shows the plan in the Plan view for the user to approve; don't start any task.`;
}

/** Triage prompt for one or more tasks: plan only, no code changes, no commits. With several
 *  tasks (`ctx`) the planner writes a plan file with phases and streams. */
export function buildPlanPrompt(
  tasks: Task[],
  root: string,
  ctx?: { planId: string; others: Task[]; existing: string[] },
): string {
  const base = planPrompt(tasks, root);
  return tasks.length > 1 && ctx
    ? oneLine(`${base} ${streamPlanInstructions(ctx.planId, ctx.others, ctx.existing)}`)
    : base;
}

/** Prompt for one agent session that works a whole stream: its tasks in order, one branch. */
export function buildStreamPrompt(ref: StreamRef, tasks: Task[], root: string, wt: WorktreeInfo): string {
  const list = tasks
    .map((t, i) => {
      const agent = roleAgent(cardRole(t));
      const role = agent ? `, role ${cardRole(t)}: subagent ${agent}` : "";
      return `${i + 1}. ${t.id} ("${oneLine(t.title)}", file ${root}/.tcon/tasks/${t.id}.md${role})`;
    })
    .join("; ");
  const first = tasks[0];
  const roles = tasks.some((t) => roleAgent(cardRole(t)))
    ? "Use the subagent named next to a task for that part of its work (I authorize spawning it); if it isn't available, do it yourself."
    : "";
  return oneLine(`
    Work on tCon stream ${ref.key} ("${oneLine(ref.stream.title)}") of plan ${ref.plan.id}, phase ${ref.phase.id}. Your tasks, in this order: ${list}.
    You are in a separate git worktree at ${wt.path} on branch ${wt.branch} (made from ${wt.base}${wt.from?.length ? ` + ${wt.from.join(", ")}` : ""}); all tasks of the stream go on this one branch: make and commit your changes there, and don't merge or push.
    The task files are NOT in this worktree: edit them at their absolute paths, and read the protocol at ${root}/.tcon/PROTOCOL.md.
    Follow the tCon task protocol (.tcon/PROTOCOL.md, the same as the tcon-tasks skill) for each task in turn: claim it, read it, inspect the code, write the plan under ## Plan, implement, verify (tests/typecheck/build)
    and record the results under ## Verification, commit with a message starting with the task id ("${first.id}: …"), then set status: review and agent: done and log "Done — ready for review".
    One commit series per task, so the history shows which commit belongs to which task. As soon as a task is committed, carry on with the next one in this same session (claim it: status: in-progress, agent: running, branch: ${wt.branch});
    don't wait for me between tasks, and don't touch the cards of other streams. When the last task is done, stop.
    If you need a decision from me, set agent: blocked on the current task, log the question, and ask me here. ${roles}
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
  return (
    !!state.board.settings.paused ||
    state.tasks.some(
      (t) => t.agent === "queued" || (["running", "blocked", "planning"].includes(t.agent) && !!livePane(t)),
    )
  );
}

/** An open task that can join the run queue: not queued, no live agent, and no interrupted
 *  session waiting to be resumed (queueing would start a fresh one). */
export function canQueue(task: Task): boolean {
  if (task.status === "done" || task.agent === "queued") return false;
  if ((task.agent === "interrupted" || task.agent === "limited") && isSessionId(task.session)) return false;
  return !(livePane(task) && ["running", "blocked", "planning"].includes(task.agent));
}

export { isQueued, queueOrder };

/** `<plan>-<stream>` of a card in an approved plan (frontmatter keys tCon wrote on approval), or "". */
export { taskStreamKey };

export interface QueuePreviewView {
  order: string[];
  waiting: Map<string, string>;
  groups: string[][];
  phases: Map<string, { phase: number; after: string[] }>;
}

/** What the queue panel shows: why each queued task waits, the start groups, plan phases.
 *  Decided by the agent engine (crates/tcon-core/src/agent/schedule.rs). */
export async function queuePreview(root: string, state: BoardState): Promise<QueuePreviewView> {
  // The host decides for a remote board; show the plain queue order.
  if (isRemotePath(root)) return { order: queueOrder(state), waiting: new Map(), groups: [], phases: new Map() };
  const p = await tasksApi.queuePreview(trim(root), runningIds(state));
  return {
    order: p.order,
    waiting: new Map(Object.entries(p.waiting)),
    groups: p.groups,
    phases: new Map(Object.entries(p.phases)),
  };
}

/** root::id of agents being launched or reaped right now (their task file is in flux). */
const busyKeys = new Set<string>();
const keyOf = (root: string, id: string) => `${trim(root)}::${id}`;

/** A card the schedule window cut off: its session can continue. */
const isPaused = (t: Task) => scheduleOf(t) === "paused" && isSessionId(t.session);

/** Continue a cut-off scheduled card; `schedule` is what the card keeps ("" = off the schedule). */
async function continuePaused(root: string, id: string, why: string, schedule: string): Promise<boolean> {
  const project = projectForRoot(root);
  if (!project) return false;
  const prompt = `${resumePrompt(id, project.rootPath)} ${SCHEDULED_NOTE}`;
  const ok = await resumeAgent(root, id, why, prompt);
  if (ok) await useTasks.getState().update(root, id, { schedule });
  return ok;
}

async function launch(root: string, task: Task): Promise<boolean> {
  if (isPaused(task)) return continuePaused(root, task.id, "The schedule window is open", "window");
  const key = keyOf(root, task.id);
  if (busyKeys.has(key)) return false;
  busyKeys.add(key);
  try {
    return await launchInner(root, task);
  } finally {
    busyKeys.delete(key);
  }
}

/** Shell steps that keep a worktree small: pnpm projects install from the store (hard links,
 *  works with workspaces), others symlink the main checkout's node_modules; Rust builds share one
 *  target folder per project in ~/.tcon/cache instead of a full target/ per worktree. */
export function sharedDepsPrep(rootPath: string, wtPath: string, win = isWindows): string[] {
  if (win) {
    // PowerShell: node_modules becomes a directory junction (no admin rights), no pnpm shortcut.
    const nm = `${trim(rootPath)}/node_modules`;
    const project =
      wtPath
        .replace(/[\\/]+$/, "")
        .split(/[\\/]/)
        .slice(-2, -1)[0] || "project";
    const target = `"$HOME\\.tcon\\cache\\${project.replace(/["`$]/g, "")}\\target"`;
    return [
      `if (-not (Test-Path node_modules) -and (Test-Path -LiteralPath ${shq(nm, true)})) { cmd /c mklink /J node_modules ${shq(nm.replace(/\//g, "\\"), true)} | Out-Null }`,
      `if (Get-ChildItem -Depth 1 -Filter Cargo.toml -ErrorAction SilentlyContinue) { $env:CARGO_TARGET_DIR = ${target} }`,
    ];
  }
  const nm = `${trim(rootPath)}/node_modules`;
  const link = `{ [ -d ${shq(nm)} ] && ln -s ${shq(nm)} node_modules; }`;
  const pnpm = `{ [ -f pnpm-lock.yaml ] && command -v pnpm >/dev/null 2>&1 && pnpm install --offline --frozen-lockfile >/dev/null 2>&1; }`;
  const project = wtPath.replace(/\/+$/, "").split("/").slice(-2, -1)[0] || "project";
  const target = `"$HOME"/.tcon/cache/${shq(project)}/target`;
  return [
    `{ [ -e node_modules ] || ${pnpm} || ${link}; true; }`,
    `{ find . -maxdepth 2 -name Cargo.toml -not -path './node_modules/*' 2>/dev/null | grep -q . && export CARGO_TARGET_DIR=${target}; true; }`,
  ];
}

/** The board's account for a new agent, or null (with a notice) when its pinned one can't be used. */
async function usableAccount(root: string, what: string): Promise<BoardAccount | null> {
  const account = await boardAccount(trim(root));
  if (!account.problem) return account;
  useTasks.getState().setNotice(`${what}: ${account.problem}. Not started.`, true);
  return null;
}

async function launchInner(root: string, task: Task, mode: AgentMode = "work"): Promise<boolean> {
  const project = projectForRoot(root);
  if (!project) {
    useTasks.getState().setNotice(`Open ${root} as a project to run an agent.`, true);
    return false;
  }
  // Make sure .tcon/protocol/ exists (the prompt points at it).
  if (hasBackend()) await tasksApi.init(root).catch(() => {});
  const account = await usableAccount(root, task.id);
  if (!account) return false;
  const ws = useWorkspace.getState();
  const model = projectModel(project);
  const modelFlag = model === "default" ? "" : ` --model ${shq(model)}`;
  // Isolation: a work agent gets its own branch and worktree (outside the repo).
  let wt: WorktreeInfo | undefined;
  const settings = useTasks.getState().boards[trim(root)]?.state?.board.settings;
  if (mode === "work" && settings?.isolation === "worktree" && hasBackend()) {
    try {
      // Unmerged dependency branches are the starting point, so their code is in the worktree.
      wt = await tasksApi.worktreeAdd(
        project.rootPath,
        task.id,
        (await tasksApi.planMeta([task]))[0].depends.map((d) => `tcon/${d}`),
      );
    } catch (e) {
      useTasks.getState().setNotice(`${task.id}: couldn't create a worktree (${e}). Not started.`, true);
      await useTasks.getState().update(root, task.id, { agent: "failed", log: `Couldn't create a git worktree: ${e}` });
      return false;
    }
  }
  const prep: string[] = [`cd ${shq(wt?.path ?? project.rootPath)}`];
  if (wt && settings?.linkNodeModules) prep.push(...sharedDepsPrep(project.rootPath, wt.path));
  if (wt && settings?.worktreeSetup.trim()) prep.push(group(settings.worktreeSetup.trim()));
  // A known session id lets tCon resume this exact conversation later (restart, usage limit).
  const session = mode === "work" ? crypto.randomUUID() : "";
  const sessionFlag = session ? ` --session-id ${session}` : "";
  const cmd = `${prep.join(AND)}${AND}${account.prefix}claude${modelFlag}${sessionFlag} ${shq(buildPrompt(task, project.rootPath, mode, wt))}`;
  const paneId = ws.addTerminal(project.id, {
    claude: true,
    command: cmd,
    env: account.env,
    title: `${task.id} · ${oneLine(task.title)}`.slice(0, 60),
    // Not restored after a restart: re-running the initial prompt would start the task over.
    ephemeral: true,
    ...AGENT_TAB,
  });
  if (!paneId) return false;
  if (mode === "plan") {
    await useTasks.getState().update(root, task.id, {
      agent: "planning",
      runner: myRunner(root),
      paneId,
      log: "Claude planner started in tCon",
    });
    return true;
  }
  const status = task.status === "inbox" || task.status === "todo" ? "in-progress" : undefined;
  const wtPatch = wt ? { worktree: wt.path, branch: wt.branch } : {};
  retries.delete(keyOf(root, task.id));
  await useTasks.getState().update(root, task.id, {
    agent: "running",
    runner: myRunner(root),
    paneId,
    status,
    session,
    ...wtPatch,
    log: wt
      ? `Claude agent started in tCon (worktree ${wt.branch}${wt.from?.length ? `, based on ${wt.from.join(" + ")}` : ""})`
      : "Claude agent started in tCon",
  });
  return true;
}

/** Start a Claude agent for a card with a custom prompt in `cwd` (the review agent). It gets
 *  its own session id, so it can be resumed like any task agent. */
export async function launchCustomAgent(
  root: string,
  task: Task,
  cwd: string,
  prompt: string,
  log: string,
): Promise<boolean> {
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
    const account = await usableAccount(root, task.id);
    if (!account) return false;
    const cmd = `cd ${shq(cwd)} ${AND}${account.prefix}claude${modelFlag} --session-id ${session} ${shq(prompt)}`;
    const paneId = useWorkspace.getState().addTerminal(project.id, {
      claude: true,
      command: cmd,
      env: account.env,
      title: `${task.id} · ${oneLine(task.title)}`.slice(0, 60),
      ephemeral: true,
      ...AGENT_TAB,
    });
    if (!paneId) return false;
    await useTasks.getState().update(root, task.id, { agent: "running", runner: myRunner(root), paneId, session, log });
    return true;
  } finally {
    busyKeys.delete(key);
  }
}

// ---------------- streams ----------------

export function streamScheds(root: string): { refs: Map<string, StreamRef>; scheds: StreamSchedIn[] } {
  const refs = new Map<string, StreamRef>();
  for (const plan of approvedPlans(root)) for (const r of allStreams(plan)) refs.set(r.key, r);
  const scheds = [...refs.values()].map((r) => ({
    key: r.key,
    phase: r.phase.id,
    tasks: r.stream.tasks,
    files: r.stream.files,
  }));
  return { refs, scheds };
}

/** Stream keys with a live agent (a running/blocked task of the stream with a terminal). */
function runningStreams(state: BoardState): string[] {
  return [
    ...new Set(
      state.tasks
        .filter((t) => (t.agent === "running" || t.agent === "blocked") && livePane(t))
        .map(taskStreamKey)
        .filter(Boolean),
    ),
  ];
}

/** Branches a stream starts from: its base stream and the streams its tasks depend on (the ones that haven't landed). */
async function streamStartBranches(plan: Plan, ref: StreamRef, tasks: Task[]): Promise<string[]> {
  const out: string[] = [];
  const add = (b: string) => b && b !== ref.branch && !out.includes(b) && out.push(b);
  const base = ref.stream.base
    ? ref.plan.phases.flatMap((p) => p.streams).find((x) => x.id === ref.stream.base)
    : undefined;
  if (base) add(streamBranch(plan, base));
  const metas = await tasksApi.planMeta(tasks);
  for (const m of metas) {
    for (const d of m.depends) {
      const owner = streamOfTask([plan], d);
      add(owner ? owner.branch : `tcon/${d}`);
    }
  }
  return out;
}

const startingStreams = new Set<string>();

/** Start the agent of a stream: one worktree on `tcon/<plan>-<stream>`, one Claude session that works the tasks in order. */
async function launchStream(root: string, ref: StreamRef): Promise<boolean> {
  const project = projectForRoot(root);
  const mk = `${trim(root)}::stream:${ref.key}`;
  if (!project || startingStreams.has(mk)) return false;
  startingStreams.add(mk);
  try {
    const state = useTasks.getState().boards[trim(root)]?.state;
    if (!state) return false;
    const tasks = ref.stream.tasks
      .map((id) => state.tasks.find((t) => t.id === id))
      .filter((t): t is Task => !!t && t.status !== "done");
    const open = tasks.filter((t) => !["review", "done"].includes(t.status));
    if (!open.length) return false;
    if (hasBackend()) await tasksApi.init(root).catch(() => {});
    const account = await usableAccount(root, `Stream ${ref.key}`);
    if (!account) return false;
    let wt: WorktreeInfo;
    try {
      wt = await tasksApi.worktreeAdd(project.rootPath, ref.key, await streamStartBranches(ref.plan, ref, open));
    } catch (e) {
      useTasks.getState().setNotice(`Stream ${ref.key}: couldn't create a worktree (${e}). Not started.`, true);
      await useTasks.getState().update(root, open[0].id, {
        agent: "failed",
        log: `Couldn't create the git worktree for stream ${ref.key}: ${e}`,
      });
      return false;
    }
    const settings = state.board.settings;
    const prep: string[] = [`cd ${shq(wt.path)}`];
    if (settings.linkNodeModules) prep.push(...sharedDepsPrep(project.rootPath, wt.path));
    if (settings.worktreeSetup.trim()) prep.push(group(settings.worktreeSetup.trim()));
    const model = projectModel(project);
    const modelFlag = model === "default" ? "" : ` --model ${shq(model)}`;
    const session = crypto.randomUUID();
    const cmd = `${prep.join(AND)}${AND}${account.prefix}claude${modelFlag} --session-id ${session} ${shq(buildStreamPrompt(ref, open, project.rootPath, wt))}`;
    const paneId = useWorkspace.getState().addTerminal(project.id, {
      claude: true,
      command: cmd,
      env: account.env,
      title: `${ref.key} · ${oneLine(ref.stream.title)}`.slice(0, 60),
      ephemeral: true,
      ...AGENT_TAB,
    });
    if (!paneId) return false;
    // Every card of the stream shows its branch; the current one owns the terminal and session.
    for (const t of open.slice(1))
      await useTasks.getState().update(root, t.id, { runner: myRunner(root), worktree: wt.path, branch: wt.branch });
    const cur = open[0];
    retries.delete(keyOf(root, cur.id));
    await useTasks.getState().update(root, cur.id, {
      agent: "running",
      runner: myRunner(root),
      paneId,
      session,
      status: cur.status === "inbox" || cur.status === "todo" ? "in-progress" : undefined,
      worktree: wt.path,
      branch: wt.branch,
      log: `Claude stream agent started in tCon (stream ${ref.key}, ${wt.branch}${wt.from?.length ? `, based on ${wt.from.join(" + ")}` : ""}; ${open.length} task${open.length === 1 ? "" : "s"} in this session)`,
    });
    return true;
  } finally {
    startingStreams.delete(mk);
  }
}

/** A task of a stream reached Review: the next card of the stream takes over the live terminal and session
 *  (the agent carries on in the same session), so slots, resume and the "done" terminal close stay right. */
async function advanceStreams(root: string, prev: BoardState, next: BoardState) {
  const was = new Map(prev.tasks.map((t) => [t.id, t.agent]));
  const { refs } = streamScheds(root);
  for (const t of next.tasks) {
    if (t.agent !== "done" || was.get(t.id) === "done" || !t.paneId || !livePane(t)) continue;
    const ref = refs.get(taskStreamKey(t));
    if (!ref) continue;
    const view = new Map(next.tasks.map((x) => [x.id, x]));
    const following = ref.stream.tasks
      .slice(ref.stream.tasks.indexOf(t.id) + 1)
      .map((id) => view.get(id))
      .find((x) => x && !["review", "done"].includes(x.status));
    if (
      !following ||
      livePane(following) ||
      !runsHere(following, myRunner(root)) ||
      (following.agent !== "queued" && following.agent !== "idle" && following.agent !== "")
    )
      continue;
    await useTasks.getState().update(root, following.id, {
      agent: "running",
      runner: myRunner(root),
      paneId: t.paneId,
      session: t.session,
      worktree: t.worktree,
      branch: t.branch,
      status: following.status === "inbox" || following.status === "todo" ? "in-progress" : undefined,
      log: `Continues in the session of ${t.id} (stream ${ref.key})`,
    });
  }
}

/** Start the stream a card belongs to now (the "Let Claude work on this" button on a stream card). */
async function startStreamOf(root: string, task: Task): Promise<boolean> {
  const { refs } = streamScheds(root);
  const ref = refs.get(taskStreamKey(task));
  if (!ref) return false;
  const state = useTasks.getState().boards[trim(root)]?.state;
  if (state && runningStreams(state).includes(ref.key)) return true;
  await launchStream(root, ref);
  return true;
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
  if (isRemotePath(root)) {
    let n = 0;
    for (const id of ids) if (await onHost(root, () => remoteAgents.start(root, id, "plan"))) n++;
    return n;
  }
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
    .filter(
      (t): t is Task =>
        !!t && t.status !== "done" && !(livePane(t) && ["running", "blocked", "planning"].includes(t.agent)),
    );
  if (!tasks.length) return 0;
  if (hasBackend()) await tasksApi.init(root).catch(() => {});
  const account = await usableAccount(root, "Planner");
  if (!account) return 0;
  const model = projectModel(project);
  const modelFlag = model === "default" ? "" : ` --model ${shq(model)}`;
  let started = 0;
  // Several tasks are planned together by ONE planner (it must see them all to group them into streams).
  const planCtx =
    tasks.length > 1
      ? await (async () => {
          const existing = await tasksApi.plansLoad(root).catch(() => []);
          const ids = new Set(tasks.map((t) => t.id));
          return {
            planId: nextPlanId(existing.map((p) => p.id)),
            existing: existing.map((p) => p.id),
            others: state.tasks
              .filter((t) => t.status !== "done" && !ids.has(t.id) && !t.labels.includes("review-agent"))
              .slice(0, 60),
          };
        })()
      : undefined;
  for (const group of planCtx ? [tasks] : chunk(tasks, 1)) {
    const keys = group.map((t) => keyOf(root, t.id));
    if (keys.some((k) => busyKeys.has(k))) continue;
    keys.forEach((k) => busyKeys.add(k));
    try {
      const cmd = `cd ${shq(project.rootPath)} ${AND}${account.prefix}claude${modelFlag} ${shq(buildPlanPrompt(group, project.rootPath, planCtx))}`;
      const title =
        group.length === 1
          ? `Plan ${group[0].id} · ${oneLine(group[0].title)}`
          : `Plan ${group.map((t) => t.id).join(", ")}`;
      const paneId = useWorkspace.getState().addTerminal(project.id, {
        claude: true,
        command: cmd,
        env: account.env,
        title: title.slice(0, 60),
        ephemeral: true,
        ...AGENT_TAB,
      });
      if (!paneId) continue;
      for (const t of group)
        await useTasks.getState().update(root, t.id, {
          agent: "planning",
          runner: myRunner(root),
          paneId,
          log: "Claude planner started in tCon",
        });
      started += group.length;
    } finally {
      keys.forEach((k) => busyKeys.delete(k));
    }
  }
  return started;
}

/** A card another machine holds is only touched after an explicit "Take over". Returns whether
 *  this machine may go on with it. `takeOver`: "ask" shows a dialog, true / false decide. */
async function claim(root: string, task: Task, takeOver: boolean | "ask"): Promise<boolean> {
  const me = myRunner(root);
  if (!me || !activeElsewhere(task, me)) return true;
  const where = describeRunner(runnerOf(task));
  const yes =
    takeOver === "ask"
      ? await ask(
          `${task.id} is ${task.agent} on ${where}. Take it over only if that machine can't finish it: nothing is stopped there, and its unpushed work stays there.`,
          { title: `Take over ${task.id}?`, kind: "warning", okLabel: "Take over" },
        )
      : takeOver;
  if (!yes) {
    if (takeOver === false) throw new Error(`${task.id} is ${task.agent} on ${where}`);
    return false;
  }
  await tasksApi.takeOver(root, task.id);
  await useTasks.getState().load(root);
  return true;
}

/** "Let Claude work on this": start now, or queue when the board's agent limit is reached. */
export async function startAgent(
  root: string,
  id: string,
  opts: { takeOver?: boolean | "ask"; runner?: string } = {},
): Promise<void> {
  root = trim(root);
  if (isRemotePath(root)) {
    await onHost(root, () => remoteAgents.start(root, id));
    return;
  }
  const store = useTasks.getState();
  await store.load(root);
  await loadMachine(root);
  if (opts.runner === "host" && myRunner(root) !== "host") {
    await boardSyncApi.start(root, id);
    await useTasks.getState().load(root);
    return;
  }
  let state = useTasks.getState().boards[root]?.state;
  let task = state?.tasks.find((t) => t.id === id);
  if (!state || !task) return;
  if (!(await claim(root, task, opts.takeOver ?? "ask"))) return;
  state = useTasks.getState().boards[root]?.state;
  task = state?.tasks.find((t) => t.id === id);
  if (!state || !task) return;
  if (livePane(task) && (task.agent === "running" || task.agent === "blocked" || task.agent === "planning")) {
    openAgentTerminal(root, id);
    return;
  }
  // Started by hand: the schedule window no longer applies to the card.
  if (isPaused(task)) {
    await continuePaused(root, id, "Resumed by user", "");
    return;
  }
  if (scheduleOf(task)) await store.update(root, id, { schedule: "" });
  if ((task.agent === "interrupted" || task.agent === "limited") && isSessionId(task.session)) {
    await resumeAgent(root, id, "Resumed by user");
    return;
  }
  if (taskStreamKey(task) && (await startStreamOf(root, task))) return;
  if (busyCount(state) >= Math.max(1, state.board.settings.maxAgents || 1)) {
    await enqueue(root, [id]);
    return;
  }
  await launch(root, task);
}

/** The open, not yet started cards that share a plan stream with `t`: a stream moves as a whole. */
function streamSiblings(state: BoardState, t: Task): Task[] {
  const key = taskStreamKey(t);
  if (!key) return [];
  return state.tasks.filter(
    (x) =>
      x.id !== t.id &&
      taskStreamKey(x) === key &&
      !["review", "done"].includes(x.status) &&
      ["", "idle", "queued", "failed"].includes(x.agent),
  );
}

/** Add tasks to the run queue (at the board's pickup position, or `position`) and pump it.
 *  `scheduled` cards only run inside the board's time window. `runner` = the machine that runs
 *  them (default: this one; then a card queued for another machine stays theirs). */
export async function enqueue(
  root: string,
  ids: string[],
  position?: string,
  scheduled = false,
  runner?: string,
): Promise<void> {
  root = trim(root);
  const store = useTasks.getState();
  await loadMachine(root);
  const state = useTasks.getState().boards[root]?.state;
  if (!state) return;
  const me = myRunner(root);
  const target = runner ?? me;
  const byId = new Map(state.tasks.map((t) => [t.id, t]));
  const fresh = ids.filter((id) => {
    const t = byId.get(id);
    if (scheduled && t && taskStreamKey(t)) {
      store.setNotice(`${id} belongs to a plan stream; streams can't be scheduled.`, true);
      return false;
    }
    if (t && me && activeElsewhere(t, me)) {
      if (t.agent !== "queued") {
        store.setNotice(`${id} is ${t.agent} on ${describeRunner(runnerOf(t))}; take it over there first.`, true);
        return false;
      }
      if (!runner) return false;
    }
    return t && t.status !== "done" && !(livePane(t) && ["running", "blocked", "planning"].includes(t.agent));
  });
  if (!fresh.length) return;
  for (const id of fresh) {
    const t = byId.get(id)!;
    const schedule = scheduled ? "window" : "";
    if (t.agent !== "queued")
      await store.update(root, id, {
        agent: "queued",
        runner: target,
        schedule,
        log: scheduled ? "Queued for the schedule window" : "Queued for a Claude agent",
      });
    else if (!!scheduleOf(t) !== scheduled || runnerOf(t) !== target)
      await store.update(root, id, { schedule, runner: target });
    for (const s of streamSiblings(state, t))
      if (runnerOf(s) !== target) await store.update(root, s.id, { runner: target });
  }
  const cur = useTasks.getState().boards[root]?.state ?? state;
  const order = await tasksApi.insertQueue(
    queueOrder(cur).filter((id) => !fresh.includes(id)),
    fresh,
    position ?? cur.board.settings.pickupPosition ?? "end",
    Object.fromEntries(state.tasks.map((t) => [t.id, t.priority ?? "none"])),
  );
  await store.setQueue(root, order);
  void pumpQueue(root);
  // Send it to the other machine at once.
  if (target !== me) void boardSyncApi.now(root).catch(() => {});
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

/** A stop by the user: pause the queue and end a goal run (with what it allowed). */
const stopPatch = (root: string) => ({
  paused: true,
  ...endGoalPatch(useTasks.getState().boards[root]?.state?.board.settings),
});

export async function stopAfterCurrent(root: string): Promise<void> {
  root = trim(root);
  await useTasks.getState().saveSettings(root, stopPatch(root));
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
  if (isRemotePath(root)) {
    await onHost(root, () => remoteAgents.pump(root, true));
    return;
  }
  oneShot.add(root);
  if (!useTasks.getState().boards[root]?.state?.board.settings.paused)
    await useTasks.getState().saveSettings(root, { paused: true });
  void pumpQueue(root);
}

/** Stop the queue and every running agent of the board now. */
export async function stopAllNow(root: string): Promise<void> {
  root = trim(root);
  await useTasks.getState().saveSettings(root, stopPatch(root));
  stopping.delete(root);
  const state = useTasks.getState().boards[root]?.state;
  for (const id of state ? runningIds(state) : []) await stopAgent(root, id, { pump: false });
  for (const t of state?.tasks ?? []) {
    if (t.agent === "planning" && livePane(t)) await stopAgent(root, t.id, { pump: false });
  }
}

/** Roots of loaded boards (for the global stop / resume). */
export const boardRoots = () =>
  Object.keys(useTasks.getState().boards).filter(
    (r) => useTasks.getState().boards[r]?.state && projectForRoot(r) && !isRemotePath(r),
  );

/** Notify once a stopped queue has drained, or when all queued work is finished. */
const hadWork = new Set<string>();
function checkDrained(root: string, state: BoardState) {
  const busy = busyCount(state);
  const waiting = pendingCount(state.tasks.filter((t) => runsHere(t, myRunner(root))));
  const name = projectForRoot(root)?.name ?? root;
  if (stopping.has(root) && busy === 0) {
    stopping.delete(root);
    const text = `Queue stopped — ${waiting} waiting`;
    useTasks.getState().setNotice(`${name}: ${text}. Resume it from the board header.`);
    void notifyTask("queueStopped", `${name} · ${text}`, "The running agents have finished.", { root });
  }
  // Only cards that had to wait make a queue: one agent on its own is not one.
  if (waiting > 0) hadWork.add(root);
  else if (busy === 0 && hadWork.delete(root) && !state.board.settings.paused) {
    void notifyTask("queueDrained", `${name} · run queue finished`, "Every queued task has been worked on.", { root });
  }
}

export async function stopAgent(root: string, id: string, opts: { pump?: boolean } = {}): Promise<void> {
  root = trim(root);
  if (isRemotePath(root)) {
    await onHost(root, () => remoteAgents.stop(root, id));
    return;
  }
  const task = taskById(root, id);
  if (!task) return;
  await loadMachine(root);
  // Leaving the shared queue is fine; another machine's agent can't be stopped from here.
  if (task.agent !== "queued" && activeElsewhere(task, myRunner(root))) {
    useTasks.getState().setNotice(`${id} runs on ${describeRunner(runnerOf(task))}: stop it there.`, true);
    return;
  }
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
  await useTasks.getState().update(root, id, {
    agent: "idle",
    paneId: "",
    log: task.agent === "queued" ? "Removed from the agent queue" : "Agent stopped by user",
  });
  const st = useTasks.getState().boards[root]?.state;
  if (st?.board.runQueue?.includes(id))
    await useTasks.getState().setQueue(
      root,
      st.board.runQueue.filter((x) => x !== id),
    );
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
  void resumeChat(root, id, task, project);
  return true;
}

async function resumeChat(root: string, id: string, task: Task, project: Project) {
  const account = await usableAccount(root, id);
  if (!account) return;
  const cwd = task.worktree || project.rootPath;
  await bringSession(account, project, cwd, task.session);
  // A merged task's worktree may be gone; Claude then looks for the session in the project root.
  const cd = task.worktree ? cdOrElse(cwd, project.rootPath) : `cd ${shq(cwd)}`;
  const model = projectModel(project);
  const modelFlag = model === "default" ? "" : ` --model ${shq(model)}`;
  const paneId = useWorkspace.getState().addTerminal(project.id, {
    claude: true,
    command: `${cd} ${AND}${account.prefix}claude${modelFlag} --resume ${task.session}`,
    env: account.env,
    title: `${id} · chat`,
    ephemeral: true,
  });
  if (paneId) useWorkspace.getState().setActive(project.id);
}

/** The session may live on the account it last ran on: copy it to the one it resumes on. */
async function bringSession(account: BoardAccount, project: Project, cwd: string, session: string) {
  if (!hasBackend()) return;
  const dir = account.pinned ? account.dir : (project.env?.CLAUDE_CONFIG_DIR ?? account.dir);
  await queueAccountApi.bring(dir, cwd, session).catch(() => {});
}

/** The task has a chat to open: a live agent terminal, or a recorded session that isn't
 *  waiting to be resumed as an agent (interrupted / limited agents resume instead). */
export function hasAgentChat(task: Task): boolean {
  if (livePane(task)) return true;
  if (task.agent === "interrupted" || task.agent === "limited" || task.agent === "running" || task.agent === "blocked")
    return false;
  return isSessionId(task.session);
}

// ---------------- closing finished agents' terminals ----------------

const closing = new Set<string>();
/** Close an agent's pane once Claude has finished its turn. Waits (up to ~3 min) while Claude
 *  is still working or while you're looking at the terminal (unless `evenWatched`: review and
 *  ship agents, and tasks a review moved to Done); never closes a project's last one. */
function closeWhenFinished(paneId: string, stillFinished: () => boolean, evenWatched = false) {
  if (closing.has(paneId)) return;
  closing.add(paneId);
  let tries = 0;
  const check = () => {
    const ws = useWorkspace.getState();
    const found = findPane(ws, paneId);
    if (!found || !closeAgentTerminals() || !stillFinished()) return void closing.delete(paneId);
    const [project, pane] = found;
    const tab = project.terminalTabs.find((t) => paneIds(t.layout).includes(paneId));
    const watching =
      ws.activeProjectId === project.id && project.activeTerminalTabId === tab?.id && !project.panelHidden;
    const working = !pane.exited && ws.statuses[paneId]?.state === "working";
    const others = Object.keys(project.panes).length > 1 || project.editorGroups.some((g) => g.tabs.length);
    if (others && (evenWatched || !watching) && !working) {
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
    const landed = was.status === "review" && t.status === "done";
    if (t.agent === "done" && (was.agent !== "done" || landed)) {
      // A stream's session carries on with its next card: keep the terminal then.
      closeWhenFinished(
        pane,
        () =>
          taskById(root, t.id)?.agent === "done" &&
          !useTasks
            .getState()
            .boards[root]?.state?.tasks.some(
              (x) => x.id !== t.id && x.paneId === pane && (x.agent === "running" || x.agent === "blocked"),
            ),
        landed || t.labels.includes("review-agent"),
      );
    } else if (was.agent === "planning" && t.agent !== "planning") {
      // One planner can plan several tasks: close it when none of them is still planning.
      const planning = () =>
        !!useTasks.getState().boards[root]?.state?.tasks.some((x) => x.paneId === pane && x.agent === "planning");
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
  const reserve = effectiveReserve(
    { session: settings.usageReserve5h ?? -1, weekly: settings.usageReserveWeekly ?? -1 },
    globalReserve(),
  );
  const resume = effectiveResume(
    settings.usageResume ?? "global",
    useTheming.getState().settings[USAGE_RESUME_SETTING] === true,
  );
  return { reserve, resume };
}

export interface UsageHold {
  reason: string;
  resetAt: number | null;
  resume: boolean;
}
/** Boards whose queue waits to protect the usage reserve (root → why). Shown in the Run queue panel. */
export const useUsageHolds = create<{ holds: Record<string, UsageHold> }>(() => ({ holds: {} }));
const setHold = (root: string, hold: UsageHold | null) =>
  useUsageHolds.setState((s) => {
    const cur = s.holds[root];
    if (!hold && !cur) return s;
    if (hold && cur && cur.reason === hold.reason && cur.resetAt === hold.resetAt && cur.resume === hold.resume)
      return s;
    const holds = { ...s.holds };
    if (hold) holds[root] = hold;
    else delete holds[root];
    return { holds };
  });
const holdTimers = new Map<string, number>();
const PIN_RECHECK_MS = 30_000;
const holdNotified = new Set<string>();

/** Is the queue held back by the usage reserve, or by the board's pinned account, right now?
 *  Also arms the auto-resume timer. */
function usageHold(root: string, state: BoardState, account: BoardAccount): UsageHold | null {
  const policy = boardUsagePolicy(state.board.settings);
  const { reserve } = policy;
  const acc = useAccounts.getState();
  const accountId = account.id ?? "";
  const pin = account.pinned ? pinHold(account.problem, acc.limits[accountId], Date.now()) : null;
  // A pin hold never stops the queue: it carries on by itself once the account is usable again.
  const resume = pin ? true : policy.resume;
  const check = pin
    ? { blocked: true, ...pin }
    : reserve.session || reserve.weekly
      ? checkBudget(reserve, acc.usage[accountId], Date.now())
      : null;
  const me = myRunner(root);
  if (!check?.blocked || !state.tasks.some((t) => isQueued(t) && runsHere(t, me))) {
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
    void notifyTask(
      "usageReserve",
      `${name} · ${pin ? "Claude account" : "usage reserve"}`,
      `${check.reason}. ${resume ? `The queue continues${when ? ` after the reset (${when})` : " once the limit resets"}.` : "The queue is stopped; resume it when you want."}`,
      { root },
    );
  }
  if (!resume) {
    // No automatic continuation: stop the queue like "Stop after current" so it stays stopped after the reset.
    if (!state.board.settings.paused) void useTasks.getState().saveSettings(root, { paused: true });
  } else if ((check.resetAt || pin) && !holdTimers.has(root)) {
    const delay = check.resetAt ? resumeDelay(check.resetAt, Date.now()) : Infinity;
    holdTimers.set(
      root,
      window.setTimeout(
        () => {
          holdTimers.delete(root);
          void pumpQueue(root);
        },
        // A pin can change outside the app (`tcon queue account`): look again soon.
        pin ? Math.min(delay, PIN_RECHECK_MS) : delay,
      ),
    );
  }
  return hold;
}

/** Start whatever the scheduler says may start now (run mode, free slots, dependencies,
 *  file conflicts, pause). */
const pumping = new Set<string>();
/** Boards whose queue waits while cards are on their way to the host (`handoff.ts`). */
const held = new Map<string, number>();
export function holdQueue(root: string): () => void {
  root = trim(root);
  held.set(root, (held.get(root) ?? 0) + 1);
  return () => {
    const n = (held.get(root) ?? 1) - 1;
    if (n > 0) held.set(root, n);
    else held.delete(root);
  };
}

export async function pumpQueue(root: string): Promise<void> {
  root = trim(root);
  // The host pumps its own queue whenever its board changes (T-44).
  if (isRemotePath(root)) return;
  if (pumping.has(root) || held.has(root)) return;
  pumping.add(root);
  try {
    for (let guard = 0; guard < 32; guard++) {
      const state = useTasks.getState().boards[root]?.state;
      if (!state || !projectForRoot(root)) return;
      // Offline: the queue waits (paused) and carries on when the connection is back.
      if (!isOnline()) return;
      await loadMachine(root);
      // Usage reserve: keep the rest of the 5h / weekly limit for the user. "Next only" is an explicit request and goes through.
      const account = await boardAccount(root);
      if (!oneShot.has(root) && usageHold(root, state, account)) {
        checkDrained(root, state);
        return;
      }
      // Approved plans: start streams first (one agent session per stream, phase by phase).
      const sched = streamScheds(root);
      if (sched.scheds.length) {
        const running = runningStreams(state);
        const legacyRunning = runningIds(state).length - running.length;
        const sr = await tasksApi.scheduleStreams(
          root,
          sched.scheds,
          running,
          Math.max(1, (state.board.settings.maxAgents || 1) - Math.max(0, legacyRunning)),
          !!state.board.settings.paused,
          oneShot.has(root),
        );
        if (sr.start.length) {
          if (oneShot.delete(root)) useTasks.getState().setNotice("Started the next stream; the queue stays stopped.");
          let started = 0;
          for (const key of sr.start) {
            const ref = sched.refs.get(key);
            if (ref && (await launchStream(root, ref))) started++;
          }
          if (started) continue;
        }
      }
      const r = await tasksApi.schedule(root, runningIds(state), oneShot.has(root));
      if (!r.start.length) {
        checkDrained(root, state);
        return;
      }
      if (oneShot.delete(root)) useTasks.getState().setNotice("Started the next task; the queue stays stopped.");
      // The whole queue: other machines' cards keep their place.
      const rest = queueOrder(state).filter((id) => !r.start.includes(id));
      await useTasks.getState().setQueue(root, rest, r.batch ?? undefined);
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
  if (isRemotePath(root)) return onHost(root, () => remoteAgents.resume(root, id, customPrompt));
  const key = keyOf(root, id);
  if (busyKeys.has(key)) return false;
  const task = taskById(root, id);
  const project = projectForRoot(root);
  if (!task || !project) return false;
  await loadMachine(root);
  if (!runsHere(task, myRunner(root))) {
    useTasks.getState().setNotice(`${id} runs on ${describeRunner(runnerOf(task))}: resume it there.`, true);
    return false;
  }
  if (!isSessionId(task.session)) {
    await useTasks
      .getState()
      .update(root, id, { agent: "idle", paneId: "", log: `${why} — no session to resume, start it again` });
    return false;
  }
  if (livePane(task)) return false;
  busyKeys.add(key);
  try {
    const account = await usableAccount(root, id);
    if (!account) return false;
    const model = projectModel(project);
    const modelFlag = model === "default" ? "" : ` --model ${shq(model)}`;
    const cwd = task.worktree || project.rootPath;
    await bringSession(account, project, cwd, task.session);
    const prompt = customPrompt ?? resumePrompt(id, project.rootPath);
    const cmd = `cd ${shq(cwd)} ${AND}${account.prefix}claude${modelFlag} --resume ${task.session} ${shq(prompt)}`;
    const paneId = useWorkspace.getState().addTerminal(project.id, {
      claude: true,
      command: cmd,
      env: account.env,
      title: `${id} · ${oneLine(task.title)}`.slice(0, 60),
      ephemeral: true,
      ...AGENT_TAB,
    });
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
  await useTasks.getState().update(root, id, {
    agent: "interrupted",
    paneId: "",
    ...(first ? { log: `${why} — offline, will resume when the connection is back` } : {}),
  });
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
    if (st && !isRemotePath(root)) offerResume(root, st);
    void pumpQueue(root);
  }
}

/** Mark agents whose tCon pane is gone (closed, exited, app restarted). Agents with a session
 *  become `interrupted` (resumable); an error exit is retried with backoff. */
async function reapDeadAgents(root: string) {
  if (!useWorkspace.getState().loaded || isRemotePath(root)) return;
  const state = useTasks.getState().boards[root]?.state;
  if (!state || !projectForRoot(root)) return;
  let changed = false;
  for (const stale of state.tasks) {
    const key = keyOf(root, stale.id);
    const t = taskById(root, stale.id);
    if (
      !t ||
      busyKeys.has(key) ||
      !t.paneId ||
      !runsHere(t, myRunner(root)) ||
      !(t.agent === "running" || t.agent === "blocked" || t.agent === "planning") ||
      livePane(t)
    )
      continue;
    busyKeys.add(key);
    changed = true;
    try {
      if (t.agent === "planning") {
        await useTasks.getState().update(root, t.id, {
          agent: "idle",
          paneId: "",
          log: "Planner terminal closed before the plan was finished",
        });
        continue;
      }
      if (!isSessionId(t.session)) {
        await useTasks
          .getState()
          .update(root, t.id, { agent: "idle", paneId: "", log: "Agent terminal closed — session ended" });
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
        await useTasks.getState().update(root, t.id, {
          agent: "interrupted",
          log: `Claude exited with an error — retrying in ${Math.round(delay / 1000)} s (${n + 1}/${MAX_RETRIES})`,
        });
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
        await useTasks.getState().update(root, t.id, {
          agent: "failed",
          paneId: "",
          log: `Claude kept exiting with an error (${MAX_RETRIES} retries) — giving up`,
        });
        void notifyTask(
          "agentFailed",
          `${projectForRoot(root)?.name ?? root} · ${t.id} failed`,
          "Claude kept exiting with an error.",
          { root, taskId: t.id },
        );
      } else {
        await useTasks.getState().update(root, t.id, {
          agent: "interrupted",
          paneId: "",
          log: "Interrupted — the agent's terminal is gone; its session can be resumed",
        });
      }
    } finally {
      busyKeys.delete(key);
    }
  }
  if (changed) void pumpQueue(root);
}

/** How often open projects are checked for agents that no process runs any more. */
const RECONCILE_MS = 60_000;

/** Ask the backend to mark dead agents `interrupted`, on every open project (also those whose
 *  board wasn't viewed yet). Loading a changed board then resumes or asks ([offerResume]). */
async function reconcileAgents() {
  const ws = useWorkspace.getState();
  if (!ws.loaded) return;
  for (const project of Object.values(ws.projects)) {
    const root = trim(project.rootPath);
    if (isRemotePath(root)) continue; // its host reconciles them
    const tasks = useTasks.getState().boards[root]?.state?.tasks ?? [];
    const live = tasks.filter((t) => livePane(t)).map((t) => t.id);
    const changed = await tasksApi.reconcile(root, live).catch(() => []);
    if (changed.length) await useTasks.getState().load(root);
  }
}

/** Interrupted agents found on a board: resume them, or ask (once per app run). */
const askedResume = new Set<string>();
function offerResume(root: string, state: BoardState) {
  for (const t of state.tasks) {
    if (t.agent !== "interrupted" || livePane(t) || !runsHere(t, myRunner(root))) continue;
    const key = keyOf(root, t.id);
    if (askedResume.has(key) || retries.has(key) || netWaiting.has(key)) continue;
    if (!isOnline()) {
      void waitForNetwork(root, t.id, "Interrupted");
      continue;
    }
    askedResume.add(key);
    // Scheduled cards run unattended: never wait for someone to say resume.
    if (state.board.settings.resumeInterrupted === "auto" || scheduleOf(t))
      void resumeAgent(root, t.id, "Resumed after an interruption");
    else useTasks.getState().pushPrompt({ root, taskId: t.id, title: t.title, kind: "resume" });
  }
}

/** Boards tCon paused because of a usage limit (resumed with the agents). */
const limitPaused = new Set<string>();
const limitTimers = new Map<string, number>();

/** Panes whose limit notice is being confirmed (the TUI redraws it; check once). */
const confirming = new Set<string>();

async function onLimit(paneId: string, message: string, resetAt: number | null, limitWin?: UsageWindow) {
  if (confirming.has(paneId)) return;
  confirming.add(paneId);
  let real: boolean;
  try {
    const owner = Object.values(useTasks.getState().boards)
      .flatMap((b) => b.state?.tasks ?? [])
      .find((x) => x.paneId === paneId);
    real = await confirmLimit(paneId, owner?.session);
  } finally {
    confirming.delete(paneId);
  }
  // Limit text the agent only printed (code, logs, notes): nothing to pause.
  if (!real) return;
  for (const root of Object.keys(useTasks.getState().boards)) {
    const st = useTasks.getState().boards[root]?.state;
    const t = st?.tasks.find((x) => x.paneId === paneId && (x.agent === "running" || x.agent === "blocked"));
    if (!st || !t) continue;
    const when = resetAt
      ? new Date(resetAt * 1000).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })
      : null;
    await useTasks
      .getState()
      .update(root, t.id, { agent: "limited", log: `Paused — usage limit${when ? `, resets ${when}` : ""}` });
    if (!st.board.settings.paused) {
      limitPaused.add(root);
      await useTasks.getState().saveSettings(root, { paused: true });
    }
    // Auto-switch: a switch moves limited agents via the account subscription below.
    const { pinned } = await boardAccount(root);
    const outcome = await handleLimit(paneId, message, resetAt, {
      boardOptIn: st.board.settings.autoSwitchAccount,
      pinned,
      window: limitWin,
    });
    if (outcome.kind === "move") void onAccountSwitch(outcome.prevConfig);
    const name = projectForRoot(root)?.name ?? root;
    if (outcome.kind !== "switched" && outcome.kind !== "move") {
      void notifyTask(
        "usageLimit",
        `${name} · usage limit`,
        `${t.id} paused${when ? ` until ${when}` : ""}.${pinned ? " Its board is pinned to this account, so it waits for the reset." : outcome.kind === "exhausted" ? "" : " Switch accounts to continue now."}`,
      );
    }
    if (resetAt) {
      window.clearTimeout(limitTimers.get(root));
      const ms = Math.max(30_000, resetAt * 1000 - Date.now() + 60_000);
      limitTimers.set(
        root,
        window.setTimeout(() => void resumeLimited(root, "Usage limit reset"), ms),
      );
    }
    return;
  }
  // Not a task agent: switch accounts (and resume it there) or tell the user about the session.
  const found = findPane(useWorkspace.getState(), paneId);
  // A pane opened with its own config dir (a pinned board's chat) stays on that account.
  const pinned = found?.[1].env?.CLAUDE_CONFIG_DIR !== undefined;
  const outcome = await handleLimit(paneId, message, resetAt, { restartPane: true, pinned, window: limitWin });
  if (found && (outcome.kind === "off" || outcome.kind === "foreign"))
    void notifyTask("usageLimit", `${found[0].name} · Claude usage limit`, message, {
      root: found[0].rootPath,
      paneId,
    });
}

/** Close an agent's terminal without touching its card (the schedule window closed). */
export function closeAgentPane(task: Task) {
  const pane = livePane(task);
  const ws = useWorkspace.getState();
  const found = pane ? findPane(ws, pane) : null;
  if (!pane || !found) return;
  const [project] = found;
  const others = Object.keys(project.panes).length > 1 || project.editorGroups.some((g) => g.tabs.length);
  // Closing a project's last terminal closes the project: make Claude exit instead.
  if (others) ws.closePane(project.id, pane);
  else void api.ptyWrite(pane, "\x1b\x03\x03").catch(() => {});
}

async function parkCard(root: string, id: string) {
  await tasksApi.windowPark(root, id);
  await useTasks.getState().load(root);
}

/** A scheduled card that may not run now is queued for its next window instead. */
async function parkIfOutsideWindow(root: string, task: Task): Promise<boolean> {
  if (!scheduleOf(task) || (await tasksApi.window(root)).open) return false;
  closeAgentPane(task);
  await parkCard(root, task.id);
  return true;
}

/** Tell scheduled agents to save when their window closes, then stop them after the grace time. */
const enforcing = new Set<string>();
async function enforceSchedule(root: string): Promise<void> {
  const state = useTasks.getState().boards[root]?.state;
  if (!state || !projectForRoot(root) || isRemotePath(root) || enforcing.has(root)) return;
  if (!useWorkspace.getState().loaded) return;
  enforcing.add(root);
  const held: string[] = [];
  try {
    const parked = await enforceWindow({
      tasks: state.tasks.filter((t) => runsHere(t, myRunner(root))),
      live: state.tasks.filter(livePane).map((t) => t.id),
      steps: (live) => tasksApi.windowSteps(root, live),
      warn: async (id) => {
        const t = taskById(root, id);
        const pane = t && livePane(t);
        if (!pane || useWorkspace.getState().statuses[pane]?.state === "blocked") return;
        const { saveMessage } = await tasksApi.window(root);
        // Enter goes separately: together with a long text Claude takes it as part of a paste.
        await api.ptyWrite(pane, saveMessage).catch(() => {});
        await new Promise((r) => window.setTimeout(r, 300));
        await api.ptyWrite(pane, "\r").catch(() => {});
      },
      close: (id) => {
        const t = taskById(root, id);
        if (!t) return;
        // Keep the reaper off the card until it is parked.
        held.push(keyOf(root, id));
        busyKeys.add(keyOf(root, id));
        closeAgentPane(t);
      },
      park: (id) => parkCard(root, id),
    });
    if (parked) void pumpQueue(root);
  } finally {
    for (const k of held) busyKeys.delete(k);
    enforcing.delete(root);
  }
}

/** Continue agents paused by a usage limit (after the reset, or on another account). */
export async function resumeLimited(root: string, why: string): Promise<void> {
  root = trim(root);
  limitTimers.delete(root);
  const st = useTasks.getState().boards[root]?.state;
  for (const t of st?.tasks ?? []) {
    if (t.agent !== "limited" || !runsHere(t, myRunner(root))) continue;
    if (await parkIfOutsideWindow(root, t)) continue;
    const pane = livePane(t);
    if (pane) {
      // A pane that is still working was never stopped: don't type into its prompt.
      const working = useWorkspace.getState().statuses[pane]?.state === "working";
      if (!working) void api.ptyWrite(pane, `Continue where you left off on task ${t.id}.\r`).catch(() => {});
      await useTasks.getState().update(root, t.id, {
        agent: "running",
        log: `${why} — ${working ? "the agent was still working" : "continuing"}`,
      });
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
    if (!st || !project || isRemotePath(root)) continue;
    // A pinned board's agents stay on their account.
    if ((await boardAccount(root)).pinned) continue;
    let moved = false;
    for (const t of st.tasks) {
      if (!runsHere(t, myRunner(root))) continue;
      const waiting = t.agent === "queued" && isPaused(t);
      if ((t.agent !== "limited" && t.agent !== "interrupted" && !waiting) || !isSessionId(t.session)) continue;
      await sessionsApi.copy(prevConfig, newConfig, t.worktree || project.rootPath, t.session).catch(() => false);
      // Cards waiting for their next window continue there then.
      if (waiting || (await parkIfOutsideWindow(root, t))) continue;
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

/** Install the tcon-tasks skill into ~/.claude and every configured account's config dir. */
export const installSkill = () => useIntegration.getState().updateAll(true);

// ---------------- runtime ----------------

/** Desktop notifications when an agent gets blocked, fails or finishes (written by Claude). */
function notifyTransitions(root: string, prev: BoardState, next: BoardState) {
  const before = new Map(prev.tasks.map((t) => [t.id, t.agent]));
  const name = projectForRoot(root)?.name ?? root;
  for (const t of next.tasks) {
    const was = before.get(t.id);
    if (was === undefined || was === t.agent) continue;
    const target = { root, taskId: t.id, paneId: t.paneId || undefined };
    if (t.agent === "blocked")
      void notifyTask("agentBlocked", `${name} · ${t.id} needs you`, t.title, target, t.paneId);
    else if (t.agent === "failed") void notifyTask("agentFailed", `${name} · ${t.id} failed`, t.title, target);
    else if (t.agent === "interrupted")
      void notifyTask(
        "agentInterrupted",
        `${name} · ${t.id} was interrupted`,
        `${t.title} — resume it from the board.`,
        target,
      );
    else if (t.agent === "done" && (was === "running" || was === "blocked"))
      void notifyTask("agentFinished", `${name} · ${t.id} is ready for review`, t.title, target);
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
const unblockMemo = new Map<string, UnblockMemo>();
const unblockTimers = new Map<string, number>();

/** Return stuck cards (blocked, failed, limited) to running once their agent continues (T-99). */
function checkUnblock() {
  const statuses = useWorkspace.getState().statuses;
  const live = new Set<string>();
  for (const [root, b] of Object.entries(useTasks.getState().boards)) {
    for (const t of b?.state?.tasks ?? []) {
      const key = `${root}|${t.id}`;
      const pane = livePane(t);
      const memo = unblockMemo.get(key);
      const step = unblockStep(
        t.agent,
        !!pane,
        pane ? statuses[pane]?.state : undefined,
        memo,
        pane ? lastInputAt(pane) : 0,
        pane ? !!statuses[pane]?.assumed : false,
      );
      if (step === "forget") continue;
      live.add(key);
      if (step === "seen") {
        if (!memo) unblockMemo.set(key, { seenAt: Date.now(), workedSince: false });
      } else if (step === "unblock" && memo) {
        memo.workedSince = true;
        if (unblockTimers.has(key)) continue;
        // A short wait lets the agent's own `agent: running` write win; after it, the card only
        // has to be stuck still (the turn may be over already), unchanged since (no new `blocked`
        // write) and its pane not waiting on a new question.
        const updatedAt = t.updated;
        unblockTimers.set(
          key,
          window.setTimeout(() => {
            unblockTimers.delete(key);
            const cur = taskById(root, t.id);
            const pane = cur ? livePane(cur) : null;
            if (!cur || !pane || !STUCK.has(cur.agent) || cur.updated !== updatedAt) return;
            if (useWorkspace.getState().statuses[pane]?.state === "blocked") return;
            unblockMemo.delete(key);
            // A limited card continued by hand leaves the queue paused until the reset: the
            // limit may still be in effect for the other agents.
            void useTasks.getState().update(root, t.id, {
              agent: "running",
              log:
                cur.agent === "blocked"
                  ? "Unblocked — continuing after your answer"
                  : "Resumed — you continued the agent by hand",
            });
          }, 1000),
        );
      }
    }
  }
  for (const key of [...unblockMemo.keys()]) if (!live.has(key)) unblockMemo.delete(key);
  for (const [key, timer] of unblockTimers)
    if (!live.has(key)) {
      window.clearTimeout(timer);
      unblockTimers.delete(key);
    }
}

let runtimeInstalled = false;
/** Auto-pickup prompts, queue pumping and pane-death reaping. Call once (TasksHost). */
export function installAgentRuntime(): () => void {
  if (runtimeInstalled) return () => {};
  runtimeInstalled = true;
  window.setTimeout(
    () => void syncIntegrationOnStart((text, error) => useTasks.getState().setNotice(text, error)),
    3000,
  );
  const offTools = installToolBridge();
  const offAutoSwitch = installAutoSwitch();
  const offAccounts = installQueueAccounts();
  const offNet = installNetworkWatch();
  const offBack = onBackOnline(() => void onNetworkBack());
  void checkOnline();
  const firstReconcile = window.setTimeout(() => void reconcileAgents(), 5000);
  const reconciler = window.setInterval(() => void reconcileAgents(), RECONCILE_MS);

  const offLoad = onBoardLoaded((root, prev, next) => {
    // A board on another tCon (T-44): its host runs the queue, reaping and notifications.
    if (isRemotePath(root)) return;
    // Never on the first load of a board.
    const automate = async () => {
      // Auto-pickup and inbox planning run on one machine only (`autoRunner`).
      if (!prev || !projectForRoot(root) || (await loadMachine(root))?.automation === false) return;
      const before = new Map(prev.tasks.map((t) => [t.id, t.status]));
      const idle = (t: Task) => t.agent === "idle" || !t.agent;
      const s = next.board.settings;
      // A task (newly) entered Todo: ask, or queue it right away.
      const entered = next.tasks.filter((t) => t.status === "todo" && before.get(t.id) !== "todo" && idle(t));
      if (entered.length && s.autoPickup === "ask") {
        for (const t of entered) useTasks.getState().pushPrompt({ root, taskId: t.id, title: t.title });
      } else if (entered.length && s.autoPickup === "auto") {
        void enqueue(
          root,
          entered.map((t) => t.id),
        );
      }
      // New Inbox cards get a planner.
      if (s.inboxAutoPlan && !s.paused) {
        const fresh = next.tasks.filter((t) => !before.has(t.id) && t.status === "inbox" && idle(t));
        if (fresh.length)
          schedulePlan(
            root,
            fresh.map((t) => t.id),
          );
      }
    };
    void automate();
    if (prev) {
      notifyTransitions(root, prev, next);
      closeFinishedAgents(root, prev, next);
    }
    void loadMachine(root)
      .then(() => loadPlans(root, next))
      .then(async () => {
        if (prev) await advanceStreams(root, prev, next);
        void pumpQueue(root);
      });
    // A task that left Todo / got an agent no longer needs its prompt.
    for (const p of useTasks.getState().prompts) {
      if (p.root !== root) continue;
      const t = next.tasks.find((x) => x.id === p.taskId);
      if (!t || t.status !== "todo" || (t.agent !== "idle" && t.agent !== "")) useTasks.getState().dismissPrompt(p.key);
    }
    void loadMachine(root).then(async () => {
      await reapDeadAgents(root);
      await enforceSchedule(root);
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

  const offLimit = listen<{ paneId: string; hit: { message: string; resetAt: number | null; window?: UsageWindow } }>(
    "pane-limit",
    ({ payload }) => void onLimit(payload.paneId, payload.hit.message, payload.hit.resetAt, payload.hit.window),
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

  // Time windows open and close without anything else happening on the board.
  const clock = window.setInterval(() => {
    for (const root of boardRoots()) void enforceSchedule(root).then(() => pumpQueue(root));
  }, 30_000);

  // New usage readings (or a reset) can lift or start a hold.
  const offUsage = useAccounts.subscribe((s, prev) => {
    if (s.usage === prev.usage && s.activeId === prev.activeId && s.status === prev.status) return;
    for (const root of Object.keys(useTasks.getState().boards)) void pumpQueue(root);
  });

  return () => {
    runtimeInstalled = false;
    window.clearInterval(clock);
    offUsage();
    offTools();
    offAutoSwitch();
    offAccounts();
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
    window.clearTimeout(firstReconcile);
    window.clearInterval(reconciler);
  };
}
