// Launch prompts for task agents. Pure (no store / Tauri imports) so they can be unit-tested.
//
// The prompts carry only the facts that change (ids, paths, worktree, flags). The rules live in
// the tcon-tasks skill; its files are also written to `<root>/.tcon/protocol/` on every board
// init, so an agent without the skill installed (or in another account) reads the same files
// by absolute path. Keep them short: reference tasks by id and path, never paste their text.

import { cardRole, roleAgent } from "./roles.ts";

export interface PromptTask {
  id: string;
  title: string;
  /** frontmatter keys; `schedule` marks a scheduled card, `role` names a roster agent */
  extra?: [string, string][];
}

/** Added to the work and resume prompts of a scheduled card. */
export const SCHEDULED_NOTE =
  "This is a scheduled run: it only works inside a time window, so you may be stopped when it closes and continued later. Commit in small steps and keep the Progress log current.";
export interface PromptWorktree {
  path: string;
  branch: string;
  base: string;
}

const oneLine = (s: string) => s.replace(/\s+/g, " ").trim();
const trimRoot = (p: string) => (p.length > 1 ? p.replace(/\/+$/, "") : p);
const proto = (root: string, file: string) => `${trimRoot(root)}/.tcon/protocol/${file}`;

export function workPrompt(task: PromptTask, root: string, wt?: PromptWorktree): string {
  root = trimRoot(root);
  const id = task.id;
  const where = wt
    ? `You are in a separate git worktree at ${wt.path} on branch ${wt.branch} (from ${wt.base}); commit there, don't merge or push, and delete your test builds (target/, dist/, .next/) when the checks have run. The task file is NOT in this worktree: edit it at ${root}/.tcon/tasks/${id}.md.`
    : `The task file is ${root}/.tcon/tasks/${id}.md.`;
  const note = task.extra?.some(([k, v]) => k === "schedule" && v) ? SCHEDULED_NOTE : "";
  const agent = roleAgent(cardRole(task));
  const role = agent
    ? `This card's role is ${cardRole(task)}: use the ${agent} subagent for that part of the work (I authorize spawning it); if it isn't available, do it yourself.`
    : "";
  return oneLine(`
    Work on tCon task ${id} ("${oneLine(task.title)}") with the tcon-tasks skill: read ${proto(root, "work.md")} and follow it. ${where}
    Commit message prefix: "${id}:". If you need a decision from me, set agent: blocked and ask me here. ${role} ${note}
  `);
}

export function planPrompt(tasks: PromptTask[], root: string): string {
  root = trimRoot(root);
  const list = tasks.map((t) => `${t.id} ("${oneLine(t.title)}")`).join(", ");
  return oneLine(`
    Triage and plan (no code changes, no commits) these tCon tasks in ${root}: ${list}; task files are ${root}/.tcon/tasks/<id>.md.
    Use the tcon-tasks skill: read ${proto(root, "triage.md")} and follow it.${tasks.length > 1 ? " Several agents will work these at once: plan them as one batch." : ""}
  `);
}

export interface ReviewPromptInput {
  cardId: string;
  root: string;
  worktree: string;
  branch: string;
  base: string;
  tasks: (PromptTask & { branch: string })[];
  /** Conflicting branches with a short error text. */
  conflicts: [string, string][];
  autoFix: boolean;
  /** how many times a task may fail review */
  rounds: number;
  /** "pr" or "push-main" */
  target: string;
  fixLabel: string;
  verifiedLabel: string;
  /** `reviewClause` of a goal run */
  goalClause?: string;
}

export function reviewPrompt(i: ReviewPromptInput): string {
  const root = trimRoot(i.root);
  const list = i.tasks.map((t) => `${t.id} (${t.branch})`).join(", ");
  const conflictText = i.conflicts.length
    ? `NOT merged (conflict): ${i.conflicts.map(([b, e]) => `${b} (${oneLine(e).slice(0, 160)})`).join("; ")}.`
    : "All branches merged cleanly.";
  return oneLine(`
    You are the tCon review agent, card ${i.cardId}. Use the tcon-tasks skill: read ${proto(root, "review-agent.md")} and follow it.
    Tasks: ${list}. Integration worktree ${i.worktree} on ${i.branch} (from ${i.base}). ${conflictText}
    Card file (not in this worktree): ${root}/.tcon/tasks/${i.cardId}.md. Fix tasks get the label ${i.fixLabel}; verified result gets the label ${i.verifiedLabel}.
    ${i.autoFix ? "tCon starts fix tasks automatically." : "The user starts fix tasks (they stay in Todo)."} A task may fail review ${i.rounds} times at most. Land via ${i.target === "push-main" ? "push to base" : "pull request"}; you never push. ${i.goalClause ?? ""}
  `);
}

export function resumePrompt(id: string, root: string): string {
  return oneLine(
    `Continue tCon task ${id}: check its ## Progress log in ${trimRoot(root)}/.tcon/tasks/${id}.md and the git state, then carry on with the protocol you were following.`,
  );
}

export function fixesBackPrompt(
  cardId: string,
  root: string,
  fixIds: string[],
  branches: string[],
  ship = false,
): string {
  return oneLine(`
    The fixes you asked for (${fixIds.join(", ")}) are back in Review. Continue as ${ship ? "ship" : "review"} agent ${cardId}: merge ${branches.join(", ") || "their branches"} into the integration branch
    (git merge --no-ff), rerun the checks and continue with ${proto(root, ship ? "ship-agent.md" : "review-agent.md")}; finish as it says. Card: ${trimRoot(root)}/.tcon/tasks/${cardId}.md.
  `);
}

export function shipPrompt(i: {
  cardId: string;
  root: string;
  worktree: string;
  branch: string;
  base: string;
  /** "branch" or "push-main" */
  target: string;
  /** `shipClause` of a goal run */
  goalClause?: string;
  mayMerge?: boolean;
}): string {
  const root = trimRoot(i.root);
  return oneLine(`
    You are the tCon ship agent, card ${i.cardId}. Use the tcon-tasks skill: read ${proto(root, "ship-agent.md")} and follow it.
    Worktree ${i.worktree} on ${i.branch} (from ${i.base}). Land via ${i.target === "push-main" ? "push to base" : "pull request"}${i.mayMerge ? "" : "; you never push"}. ${i.goalClause ?? ""}
    Card file (not in this worktree): ${root}/.tcon/tasks/${i.cardId}.md.
  `);
}
