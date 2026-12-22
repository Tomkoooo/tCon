// The run queue of one project: what starts next and why it waits, reorder, remove, add, stop
// and resume, and how many agents work at once. Every button is a host command the desktop's
// queue panel has too; the host's engine decides what starts (docs/host-api.md "Run queue").
import { useEffect, useState } from "react";
import { Icon } from "../components/icons";
import { tasksApi } from "../tasks/api";
import { queueOrder } from "../tasks/queueOrder";
import type { BoardSettings, BoardState, Task } from "../tasks/types";
import { errText, useHostUi } from "./host";
import { hostApi, type QueuePreview } from "./hostApi";
import { busyAgents, moveInQueue, queueCandidates } from "./queueLogic";
import { hrefs } from "./route";
import { endGoalPatch, startGoalPatch, type Goal } from "../tasks/goalLogic";
import { Header, Menu } from "./screens";
import { usePwa } from "./store";
import { AgentBadge, Empty, IconButton, Sheet, Skeleton } from "./ui";
import { HOST_RUNNER, runnerLabel, runnerOf } from "../tasks/runnerLogic";

export function Queue({ root }: { root: string }) {
  const state = usePwa((s) => s.boards[root]);
  const loading = usePwa((s) => s.loading);
  return (
    <>
      <Header title="Run queue" back={hrefs.board(root)}>
        <Menu />
      </Header>
      <main>{state ? <QueueBody root={root} state={state} /> : loading ? <Skeleton /> : <Empty>No board.</Empty>}</main>
    </>
  );
}

/** Why each task waits, asked again whenever the board changes. */
function usePreview(root: string, state: BoardState): QueuePreview | null {
  const [preview, setPreview] = useState<QueuePreview | null>(null);
  useEffect(() => {
    let live = true;
    hostApi.queuePreview(root).then(
      (p) => live && setPreview(p),
      () => undefined, // the order below comes from the board; only the reasons are missing
    );
    return () => {
      live = false;
    };
  }, [root, state]);
  return preview;
}

function QueueBody({ root, state }: { root: string; state: BoardState }) {
  const hosted = state.tasks.some((t) => runnerOf(t) === HOST_RUNNER);
  const preview = usePreview(root, state);
  const [adding, setAdding] = useState(false);
  const [busy, setBusy] = useState(false);
  const [askGoal, setAskGoal] = useState(false);
  const s = state.board.settings;
  const byId = new Map(state.tasks.map((t) => [t.id, t]));
  const order = queueOrder(state);
  const agents = busyAgents(state);
  const max = Math.max(1, s.maxAgents || 1);

  /** One change at a time; the board that comes back (or the error) is what shows. */
  const run = async (fn: () => Promise<unknown>) => {
    if (busy) return;
    setBusy(true);
    try {
      await fn();
    } catch (e) {
      useHostUi.getState().toast(errText(e));
    } finally {
      await usePwa.getState().reload(root);
      setBusy(false);
    }
  };
  const save = (patch: Partial<BoardSettings>) => tasksApi.saveSettings(root, { ...s, ...patch });
  const reorder = (next: string[]) => void run(() => tasksApi.setQueue(root, next));
  const startNext = () =>
    void run(async () => {
      const r = await hostApi.pump(root, true);
      for (const [id, why] of r.failed) useHostUi.getState().toast(`${id}: ${why}`);
    });

  return (
    <>
      <p className="dim" role="status">
        {s.paused ? "Stopped: no new agents start. " : ""}
        {agents.length}/{max} agents working · {order.length} waiting
      </p>
      {s.runGoal ? (
        <p className="dim" role="status">
          Running until: {s.runGoal} · may {s.runMayMerge ? "" : "not "}merge and push, may{" "}
          {s.runMayDeploy ? "" : "not "}
          deploy. Stopping ends the run.
        </p>
      ) : null}
      <div className="actions">
        {s.paused ? (
          <>
            <button
              type="button"
              className="btn primary"
              disabled={busy}
              onClick={() => void run(() => save({ paused: false }))}
            >
              <Icon name="play" size={16} /> Resume
            </button>
            <button type="button" className="btn" disabled={busy || !order.length} onClick={startNext}>
              Start next only
            </button>
          </>
        ) : (
          <button
            type="button"
            className="btn"
            disabled={busy}
            onClick={() => void run(() => save({ paused: true, ...endGoalPatch(s) }))}
          >
            <Icon name="pause" size={16} /> Stop after current
          </button>
        )}
        {s.runGoal ? null : (
          <button type="button" className="btn" disabled={busy} onClick={() => setAskGoal(true)}>
            Run to a goal…
          </button>
        )}
      </div>
      {askGoal && (
        <GoalSheet
          onClose={() => setAskGoal(false)}
          onStart={(g) => {
            setAskGoal(false);
            void run(async () => {
              await save(startGoalPatch(g));
              await hostApi.pump(root, false);
            });
          }}
        />
      )}
      <div className="stepper">
        <span className="grow">Agents at a time</span>
        <button
          type="button"
          className="btn"
          aria-label="Fewer agents"
          disabled={busy || max <= 1}
          onClick={() => void run(() => save({ maxAgents: max - 1 }))}
        >
          −
        </button>
        <b aria-live="polite">{max}</b>
        <button
          type="button"
          className="btn"
          aria-label="More agents"
          disabled={busy}
          onClick={() => void run(() => save({ maxAgents: max + 1 }))}
        >
          +
        </button>
      </div>

      <h3 className="sect">Waiting</h3>
      {order.length === 0 ? <Empty>The queue is empty.</Empty> : null}
      <ol className="list">
        {order.map((id, i) => (
          <li key={id} className="row queue-row">
            <span className="queue-pos">{i + 1}</span>
            <TaskText
              root={root}
              task={byId.get(id)!}
              note={preview?.waiting[id]}
              where={hosted ? runnerLabel(byId.get(id)!, "", "")?.text : undefined}
            />
            <span className="queue-buttons">
              <button
                type="button"
                className="btn icon-btn"
                aria-label={`Move ${id} up`}
                disabled={busy || i === 0}
                onClick={() => reorder(moveInQueue(order, id, -1))}
              >
                <Icon name="arrowUp" size={18} />
              </button>
              <button
                type="button"
                className="btn icon-btn"
                aria-label={`Move ${id} down`}
                disabled={busy || i === order.length - 1}
                onClick={() => reorder(moveInQueue(order, id, 1))}
              >
                <Icon name="arrowDown" size={18} />
              </button>
              <IconButton
                icon="close"
                label={`Remove ${id} from the queue`}
                onClick={() => void run(() => hostApi.stop(root, id))}
              />
            </span>
          </li>
        ))}
      </ol>
      <button type="button" className="btn wide" onClick={() => setAdding(true)}>
        <Icon name="plus" size={16} /> Add a task
      </button>

      {agents.length ? (
        <>
          <h3 className="sect">Working</h3>
          <ul className="list">
            {agents.map((t) => (
              <li key={t.id} className="row">
                <TaskText root={root} task={t} />
                <AgentBadge root={root} task={t} />
              </li>
            ))}
          </ul>
        </>
      ) : null}

      {adding && (
        <Sheet title="Add to the queue" onClose={() => setAdding(false)}>
          {queueCandidates(state).length === 0 ? <Empty>No Todo card without an agent.</Empty> : null}
          {queueCandidates(state).map((t) => (
            <button
              key={t.id}
              type="button"
              className="btn wide queue-add"
              onClick={() => {
                setAdding(false);
                void usePwa.getState().edit(root, t.id, { agent: "queued" });
              }}
            >
              <span className="mono">{t.id}</span> {t.title}
            </button>
          ))}
        </Sheet>
      )}
    </>
  );
}

/** End criteria for a run, as in the desktop's "Start queue" dialog. */
function GoalSheet({ onClose, onStart }: { onClose(): void; onStart(g: Goal): void }) {
  const [goal, setGoal] = useState("");
  const [mayMerge, setMayMerge] = useState(false);
  const [mayDeploy, setMayDeploy] = useState(false);
  return (
    <Sheet title="Run to a goal" onClose={onClose}>
      <label className="lbl" htmlFor="goal">
        Done when…
      </label>
      <textarea id="goal" maxLength={2000} value={goal} onChange={(e) => setGoal(e.target.value)} />
      <label className="check">
        <input type="checkbox" checked={mayMerge} onChange={(e) => setMayMerge(e.target.checked)} /> May merge pull
        requests and push
      </label>
      <label className="check">
        <input type="checkbox" checked={mayDeploy} onChange={(e) => setMayDeploy(e.target.checked)} /> May deploy
      </label>
      <button
        type="button"
        className="btn primary wide"
        disabled={!goal.trim()}
        onClick={() => onStart({ goal, mayMerge, mayDeploy })}
      >
        <Icon name="play" size={16} /> Start
      </button>
    </Sheet>
  );
}

function TaskText({ root, task, note, where }: { root: string; task: Task; note?: string; where?: string }) {
  return (
    <a className="grow row-plain" href={hrefs.card(root, task.id)}>
      <span className="meta mono">
        {task.id}
        {where ? ` · ${where}` : ""}
      </span>
      <span className="title">{task.title}</span>
      {note ? <span className="dim queue-why">{note}</span> : null}
    </a>
  );
}
