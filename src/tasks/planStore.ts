// Plans of a board (`.tcon/plans/*.json`): loaded after every board load, validated, and
// approved from the Plan view. The pure parts live in plan.ts.
import { create } from "zustand";
import { hasBackend, tasksApi } from "./api";
import { parsePlan, planMarkdown, serializePlan, allStreams, type Plan, type PlanCheck } from "./plan.ts";
import type { BoardState } from "./types";
import { useTasks } from "./store";
import { loadMachine } from "./machine";

export interface LoadedPlan {
  id: string;
  /** The file's text. */
  json: string;
  check: PlanCheck;
}

const trim = (p: string) => (p.length > 1 ? p.replace(/\/+$/, "") : p);

export const usePlans = create<{ byRoot: Record<string, LoadedPlan[]> }>(() => ({ byRoot: {} }));

/** Next free plan id: p1, p2, … (ids of existing plan files count, valid or not). */
export function nextPlanId(existing: string[]): string {
  const used = existing
    .map((id) => /^p(\d+)$/.exec(id)?.[1])
    .filter(Boolean)
    .map(Number);
  return `p${Math.max(0, ...used) + 1}`;
}

export function dependsOf(state: BoardState): Record<string, string[]> {
  return Object.fromEntries(state.tasks.filter((t) => t.depends.length).map((t) => [t.id, t.depends]));
}

export async function loadPlans(root: string, state: BoardState): Promise<LoadedPlan[]> {
  root = trim(root);
  if (!hasBackend()) return [];
  const files = await tasksApi.plansLoad(root).catch(() => []);
  const known = new Set(state.tasks.map((t) => t.id));
  const deps = dependsOf(state);
  const plans = files.map((f) => ({ id: f.id, json: f.json, check: parsePlan(f.json, known, deps) }));
  usePlans.setState((s) => ({ byRoot: { ...s.byRoot, [root]: plans } }));
  return plans;
}

export const plansOf = (root: string): LoadedPlan[] => usePlans.getState().byRoot[trim(root)] ?? [];

/** Valid, approved plans (the ones whose streams the queue runs). */
export function approvedPlans(root: string): Plan[] {
  return plansOf(root).flatMap((p) => (p.check.plan?.status === "approved" ? [p.check.plan] : []));
}

/** Approve a draft plan: its tasks move to Todo, get their `plan`/`phase`/`stream` keys and join the queue as streams. */
export async function approvePlan(root: string, id: string, runner?: string): Promise<boolean> {
  root = trim(root);
  const target = runner ?? (await loadMachine(root))?.id;
  const store = useTasks.getState();
  const plan = plansOf(root).find((p) => p.id === id)?.check.plan;
  if (!plan || plan.status !== "draft") return false;
  try {
    await tasksApi.planSave(root, id, serializePlan({ ...plan, status: "approved" }), planMarkdown(plan));
    for (const r of allStreams(plan)) {
      for (const taskId of r.stream.tasks) {
        const t = useTasks.getState().boards[root]?.state?.tasks.find((x) => x.id === taskId);
        if (!t || t.status === "done") continue;
        const idle = !t.agent || t.agent === "idle";
        await store.update(root, taskId, {
          planKeys: [
            ["plan", plan.id],
            ["phase", String(r.phase.id)],
            ["stream", r.stream.id],
          ],
          ...(t.status === "inbox" ? { status: "todo" } : {}),
          ...(idle ? { agent: "queued" } : {}),
          ...(target && (idle || t.agent === "queued") ? { runner: target } : {}),
          log: `Plan ${plan.id} approved: stream ${r.stream.id} (${r.branch}), phase ${r.phase.id}`,
        });
      }
    }
    await loadPlans(root, useTasks.getState().boards[root]!.state!);
    return true;
  } catch (e) {
    store.setNotice(`Couldn't approve plan ${id}: ${e}`, true);
    return false;
  }
}

/** Throw a draft plan away (files only; the tasks keep their own ## Plan). */
export async function discardPlan(root: string, id: string): Promise<boolean> {
  root = trim(root);
  const plan = plansOf(root).find((p) => p.id === id)?.check.plan;
  if (plan && plan.status !== "draft") return false;
  try {
    await tasksApi.planDelete(root, id);
    useTasks.getState().setNotice(`Plan ${id} discarded.`);
    return true;
  } catch (e) {
    useTasks.getState().setNotice(String(e), true);
    return false;
  }
}
