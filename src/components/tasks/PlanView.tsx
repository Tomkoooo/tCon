// Plans in the run queue panel: phases as rows, streams as lanes (one branch each), tasks as chips,
// a size estimate, validation errors, and Approve / Discard for drafts.
import { useEffect, useState } from "react";
import { parsePlan, planState, planStats } from "../../tasks/plan";
import { approvePlan, discardPlan, loadPlans, usePlans, type LoadedPlan } from "../../tasks/planStore";
import { runOnRunner } from "../../tasks/machine";
import { taskById } from "../../tasks/store";
import type { BoardState } from "../../tasks/types";
import { Icon } from "../icons";
import { Badge } from "../ui";

const trim = (p: string) => (p.length > 1 ? p.replace(/\/+$/, "") : p);

function PlanCard({
  root,
  state,
  loaded,
  finished,
}: {
  root: string;
  state: BoardState;
  loaded: LoadedPlan;
  finished?: boolean;
}) {
  const { check } = loaded;
  const plan = check.plan;
  const [busy, setBusy] = useState(false);
  if (!plan) {
    return (
      <div className="tkp-plan tkp-invalid">
        <div className="tkp-head">
          <b>Plan {loaded.id}</b>
          <Badge>invalid</Badge>
        </div>
        <ul className="tkp-errors">
          {check.errors.map((e, i) => (
            <li key={i}>{e}</li>
          ))}
        </ul>
        <div className="tkp-foot">
          <button
            className="btn small ghost"
            disabled={busy}
            onClick={() => {
              setBusy(true);
              void discardPlan(root, loaded.id)
                .then(() => loadPlans(root, state))
                .finally(() => setBusy(false));
            }}
          >
            Discard
          </button>
          <span className="tkp-hint">Ask the planner to fix {`.tcon/plans/${loaded.id}.json`}, or discard it.</span>
        </div>
      </div>
    );
  }
  const st = planStats(plan);
  const done = (id: string) => taskById(root, id)?.status === "review" || taskById(root, id)?.status === "done";
  return (
    <div className="tkp-plan">
      <div className="tkp-head">
        <b>Plan {plan.id}</b>
        <span className="tkp-title" title={plan.title}>
          {plan.title}
        </span>
        <Badge>{plan.status}</Badge>
      </div>
      <div className="tkp-stats">
        {st.tasks} tasks · {st.phases} phase{st.phases === 1 ? "" : "s"} · {st.branches} branch
        {st.branches === 1 ? "" : "es"} · up to {st.parallel} agent{st.parallel === 1 ? "" : "s"} at once · {st.prs}{" "}
        pull request{st.prs === 1 ? "" : "s"}
      </div>
      {plan.phases.map((phase) => (
        <div className="tkp-phase" key={phase.id}>
          <span className="tkp-phase-label">
            Phase {phase.id}
            {phase.title ? ` · ${phase.title}` : ""}
          </span>
          <div className="tkp-lanes">
            {phase.streams.map((s) => (
              <div className="tkp-lane" key={s.id} title={s.reason}>
                <div className="tkp-lane-head">
                  <span className="tkp-stream">{s.id}</span>
                  <span className="tkp-lane-title">{s.title}</span>
                  <code className="tkp-branch">
                    tcon/{plan.id}-{s.id}
                  </code>
                </div>
                <div className="tkp-chips">
                  {s.tasks.map((id) => {
                    const t = taskById(root, id);
                    return (
                      <span key={id} className={`tkp-chip${done(id) ? " done" : ""}`} title={t?.title ?? id}>
                        {id}
                      </span>
                    );
                  })}
                </div>
                <div className="tkp-lane-foot">
                  {s.base ? `builds on ${s.base} · ` : ""}lands: {s.land === "pr" ? "own PR" : s.land}
                </div>
              </div>
            ))}
          </div>
        </div>
      ))}
      {plan.mergeOrder.length > 0 && <div className="tkp-order">Merge order: {plan.mergeOrder.join(" → ")}</div>}
      {check.warnings.length > 0 && (
        <ul className="tkp-warnings">
          {check.warnings.map((w, i) => (
            <li key={i}>{w}</li>
          ))}
        </ul>
      )}
      {plan.status === "draft" && (
        <div className="tkp-foot">
          {!finished && (
            <button
              className="btn small primary"
              disabled={busy}
              onClick={() => {
                setBusy(true);
                void approvePlan(root, plan.id, runOnRunner(root)).finally(() => setBusy(false));
              }}
              title="Moves the tasks to Todo and queues the streams"
            >
              Approve and queue
            </button>
          )}
          <button
            className="btn small ghost"
            disabled={busy}
            onClick={() => {
              setBusy(true);
              void discardPlan(root, plan.id)
                .then(() => loadPlans(root, state))
                .finally(() => setBusy(false));
            }}
          >
            Discard
          </button>
        </div>
      )}
    </div>
  );
}

/** The board's plans: open ones (drafts to approve, approved ones in progress), then the finished
 *  ones folded away. Renders nothing without plans. */
export function PlanSection({ root, state }: { root: string; state: BoardState }) {
  const plans = usePlans((s) => s.byRoot[trim(root)]) ?? [];
  useEffect(() => void loadPlans(root, state), [root, state]);
  const [showFinished, setShowFinished] = useState(false);
  const statuses = new Map(state.tasks.map((t) => [t.id, t.status]));
  const open: LoadedPlan[] = [];
  const finished: LoadedPlan[] = [];
  for (const p of plans) {
    // A plan naming cards that are gone doesn't validate against the board; read it without the board.
    const plan = p.check.plan ?? parsePlan(p.json).plan;
    if (plan && planState(plan, statuses) === "finished") finished.push({ ...p, check: { ...p.check, plan } });
    else open.push(p);
  }
  if (!plans.length) return null;
  return (
    <div className="tkp">
      {open.map((p) => (
        <PlanCard key={p.id} root={root} state={state} loaded={p} />
      ))}
      {finished.length > 0 && (
        <button className="tkp-finished" aria-expanded={showFinished} onClick={() => setShowFinished((v) => !v)}>
          <Icon name={showFinished ? "chevronDown" : "chevronRight"} size={12} />
          Finished plans ({finished.length})
        </button>
      )}
      {showFinished && finished.map((p) => <PlanCard key={p.id} root={root} state={state} loaded={p} finished />)}
    </div>
  );
}
