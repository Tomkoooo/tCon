// After landing: watch pull requests until they merge, then close the cards and clean up
// (worktrees, local and remote branches, fast-forward the main checkout). Also removes merged
// worktrees when a board loads (setting `tasks.autoCleanup`).
import { tasksApi, hasBackend } from "./api";
import { projectForRoot } from "./agent";
import { onBoardLoaded, taskById, useTasks } from "./store";
import { busyBranches, formatKb, groupByPr, landingOrder, prAction } from "./landingLogic";
import { notifyTask } from "../notify";
import { useTheming } from "../theming/store";
import type { Task, TaskPatch } from "./types";
import { isGoalRun } from "./goalLogic";
import { isRemotePath } from "../remote/paths";

export const AUTO_CLEANUP_SETTING = "tasks.autoCleanup";
const POLL_MS = 2 * 60 * 1000;

const trim = (p: string) => (p.length > 1 ? p.replace(/\/+$/, "") : p);
const note = (text: string, error = false) => useTasks.getState().setNotice(text, error);
export const autoCleanupOn = () => useTheming.getState().settings[AUTO_CLEANUP_SETTING] !== false;

/** Drop undefined fields, so the optimistic local update doesn't blank them. */
const defined = (p: TaskPatch): TaskPatch => Object.fromEntries(Object.entries(p).filter(([, v]) => v !== undefined));

const checking = new Set<string>();

/** Check every pull request a board waits for; land merged ones, block closed ones. */
export async function checkPullRequests(root: string): Promise<void> {
  root = trim(root);
  if (checking.has(root) || !hasBackend()) return;
  checking.add(root);
  try {
    const state = useTasks.getState().boards[root]?.state;
    if (!state) return;
    for (const [url, cards] of groupByPr(state.tasks)) {
      let pr;
      try {
        pr = await tasksApi.prState(root, url);
      } catch {
        continue; // offline, gh missing or not signed in: try again next round
      }
      if (cards.some((c) => prAction(c, pr.state) === "land")) {
        await landMerged(root, url, pr.head, cards);
        continue;
      }
      for (const c of cards) {
        const a = prAction(c, pr.state);
        if (a === "block") {
          await useTasks.getState().update(root, c.id, {
            agent: "blocked",
            log: `Blocked — the pull request was closed without merging (${url}). Reopen it, or move the card back to Todo.`,
          });
        } else if (a === "wait") {
          await useTasks.getState().update(root, c.id, {
            agent: c.labels.includes("review-agent") ? "waiting" : "done",
            log: `Pull request reopened — ${url}`,
          });
        }
      }
    }
  } finally {
    checking.delete(root);
  }
}

async function landMerged(root: string, url: string, head: string, cards: Task[]) {
  const sync = await tasksApi.syncBase(root).catch((e) => String(e));
  const done: string[] = [];
  for (const c0 of landingOrder(cards, head)) {
    const c = taskById(root, c0.id) ?? c0;
    let cleaned = "";
    if (/^tcon\//.test(c.branch)) {
      try {
        cleaned = await tasksApi.worktreeRemove(root, c.worktree, c.branch, false, true, c.branch === head ? "" : head);
      } catch (e) {
        // Not part of this PR (it conflicted and was left out) or has uncommitted changes: keep it.
        await useTasks
          .getState()
          .update(root, c.id, { log: `Pull request merged (${url}), but ${c.branch} was kept: ${e}` });
        continue;
      }
    }
    // A goal run keeps the tasks in Review until its ship agent confirms the criteria.
    const settings = useTasks.getState().boards[root]?.state?.board.settings;
    if (settings && isGoalRun(settings) && !c.labels.includes("review-agent")) {
      await useTasks.getState().update(
        root,
        c.id,
        defined({
          landed: url,
          pr: "",
          agent: c.agent === "waiting" || c.agent === "blocked" ? "done" : undefined,
          worktree: c.branch.startsWith("tcon/") ? "" : undefined,
          log: `Pull request merged — ${url}${cleaned ? `. ${cleaned}` : ""}`,
        }),
      );
      done.push(c.id);
      continue;
    }
    await useTasks.getState().update(
      root,
      c.id,
      defined({
        status: "done",
        agent: c.agent === "waiting" || c.agent === "blocked" ? "done" : undefined,
        worktree: c.branch.startsWith("tcon/") ? "" : undefined,
        log: `Pull request merged — ${url}${cleaned ? `. ${cleaned}` : ""}`,
      }),
    );
    done.push(c.id);
  }
  const name = projectForRoot(root)?.name ?? root;
  note(`Pull request merged: ${done.join(", ") || "nothing"}. ${sync}`);
  void notifyTask("prMerged", `${name} · pull request merged`, `${done.join(", ")} landed and cleaned up.`, {
    root,
  });
}

/** Remove merged worktrees and branches that no active task uses; close their Review cards. */
export async function cleanMerged(root: string, opts: { quiet?: boolean } = {}): Promise<number> {
  root = trim(root);
  const state = useTasks.getState().boards[root]?.state;
  if (!state || !hasBackend()) return 0;
  let rep;
  try {
    rep = await tasksApi.worktreeClean(root, busyBranches(state.tasks));
  } catch (e) {
    if (!opts.quiet) note(`Cleanup failed: ${e}`, true);
    return 0;
  }
  for (const b of rep.removed) {
    // A stream's cards share one branch: all of them are closed.
    for (const t of (useTasks.getState().boards[root]?.state?.tasks ?? []).filter((x) => x.branch === b)) {
      // Only cards with recorded commits move to Done: a branch without commits is "merged" too.
      // A goal run's ship agent closes its cards.
      const close = !isGoalRun(state.board.settings) && t.status === "review" && t.commits.length > 0;
      await useTasks.getState().update(
        root,
        t.id,
        defined({
          worktree: "",
          status: close ? "done" : undefined,
          log: `Branch merged; worktree and ${b} removed by cleanup${close ? ", moved to Done" : ""}`,
        }),
      );
    }
  }
  if (rep.removed.length || !opts.quiet) {
    note(
      rep.removed.length
        ? `Cleaned up ${rep.removed.length} merged branch${rep.removed.length === 1 ? "" : "es"}, freed ${formatKb(rep.freedKb)}.`
        : "Nothing merged to clean up.",
    );
  }
  return rep.removed.length;
}

let installed = false;

/** Poll pull requests every 2 minutes and on each board's first load; clean up on first load.
 *  Call once (TasksHost). */
export function installLandingRuntime(): () => void {
  if (installed) return () => {};
  installed = true;
  const seen = new Set<string>();
  const off = onBoardLoaded((root, prev) => {
    if (prev || seen.has(root) || !projectForRoot(root)) return;
    seen.add(root);
    void (async () => {
      await checkPullRequests(root);
      if (autoCleanupOn()) await cleanMerged(root, { quiet: true });
    })();
  });
  const timer = window.setInterval(() => {
    for (const root of Object.keys(useTasks.getState().boards))
      if (projectForRoot(root) && !isRemotePath(root)) void checkPullRequests(root);
  }, POLL_MS);
  return () => {
    installed = false;
    off();
    window.clearInterval(timer);
  };
}
