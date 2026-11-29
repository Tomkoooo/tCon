// Agent prompts (pure, no Tauri): the desktop app (agent.ts) and the headless host
// (crates/tcon-core/src/agent/prompt.rs) must send the same text. Both are checked against
// crates/tcon-core/src/agent/prompt_fixture.json (tests/agentPrompt.test.ts, cargo test).
import type { AgentMode, Task } from "./types";

const oneLine = (s: string) => s.replace(/\s+/g, " ").trim();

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

/** Prompt for `claude --resume <session>`: carry on with a task after an interruption. */
export function buildResumePrompt(id: string, root: string): string {
  return oneLine(`Continue tCon task ${id} where you left off: check the ## Progress log in
    ${root}/.tcon/tasks/${id}.md and the git state, then carry on with the protocol.`);
}
