// Pure parts of the pull request watcher (landing.ts), kept free of Tauri imports so they can be
// unit tested (tests/landing.test.ts).
import type { Task } from "./types";

type TaskLike = Pick<Task, "id" | "status" | "agent" | "branch" | "extra" | "labels">;

/** Frontmatter value as written by tasks.rs `quote` (double quotes, backslash escapes). */
export function unquoteYaml(raw: string): string {
  const s = raw.trim();
  if (s.length >= 2 && ((s.startsWith('"') && s.endsWith('"')) || (s.startsWith("'") && s.endsWith("'")))) {
    return s.slice(1, -1).replace(/\\(.)/g, "$1");
  }
  return s;
}

/** The pull request a card waits for (`pr:` frontmatter key), or "". */
export function prOf(t: Pick<Task, "extra">): string {
  const raw = t.extra.find(([k]) => k === "pr")?.[1] ?? "";
  const url = unquoteYaml(raw);
  return /^https:\/\/\S+$/.test(url) ? url : "";
}

/** Open cards with a pull request, grouped by PR (one `gh pr view` per PR). */
export function groupByPr<T extends TaskLike>(tasks: T[]): Map<string, T[]> {
  const out = new Map<string, T[]>();
  for (const t of tasks) {
    const url = prOf(t);
    if (!url || t.status === "done") continue;
    out.set(url, [...(out.get(url) ?? []), t]);
  }
  return out;
}

export type PrAction = "wait" | "land" | "block" | "none";

/** What to do with a card when its pull request is in `state` (OPEN | MERGED | CLOSED). A closed
 *  PR blocks the card once; a reopened one makes a blocked card wait again. */
export function prAction(card: Pick<TaskLike, "agent" | "status">, state: string): PrAction {
  if (card.status === "done") return "none";
  switch (state.toUpperCase()) {
    case "MERGED":
      return "land";
    case "CLOSED":
      return card.agent === "blocked" ? "none" : "block";
    case "OPEN":
      return card.agent === "blocked" ? "wait" : "none";
    default:
      return "none";
  }
}

/** Order for cleaning up after a merge: the PR's head branch last, so the cards whose branches
 *  were merged into it can still be checked against it. */
export function landingOrder<T extends Pick<TaskLike, "branch">>(cards: T[], head: string): T[] {
  return [...cards.filter((c) => c.branch !== head), ...cards.filter((c) => c.branch === head)];
}

const ACTIVE_AGENT = new Set(["running", "blocked", "queued", "planning", "interrupted", "limited"]);

/** Branches the automatic cleanup must not touch: tasks still being worked on. A merged task
 *  in Review (its work landed) is fair game. */
export function busyBranches(tasks: TaskLike[]): string[] {
  return tasks
    .filter(
      (t) =>
        t.branch.startsWith("tcon/") &&
        (ACTIVE_AGENT.has(t.agent) ||
          (t.status !== "review" && t.status !== "done") ||
          (!!prOf(t) && t.status !== "done")),
    )
    .map((t) => t.branch);
}

/** "12.3 GB" / "450 MB" from kilobytes. */
export function formatKb(kb: number): string {
  if (kb >= 1024 * 1024) return `${(kb / 1024 / 1024).toFixed(1)} GB`;
  if (kb >= 1024) return `${Math.round(kb / 1024)} MB`;
  return `${kb} KB`;
}

export function taskStreamKey(t: Pick<Task, "extra">): string {
  const get = (k: string) => (t.extra.find(([x]) => x === k)?.[1] ?? "").replace(/^["']|["']$/g, "");
  const plan = get("plan");
  const stream = get("stream");
  return plan && stream ? `${plan}-${stream}` : "";
}

/** Cards still to be worked on: queued or waiting for a usage limit, plan-stream cards included.
 *  Same rule as `pending_count` in tcon-core. */
export function pendingCount(tasks: Pick<Task, "status" | "agent" | "extra">[]): number {
  return tasks.filter(
    (t) =>
      (t.agent === "queued" || t.agent === "limited") &&
      t.status !== "done" &&
      !(t.status === "review" && taskStreamKey(t)),
  ).length;
}
