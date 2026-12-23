// The run queue of one project: what starts next and why it waits, reorder, remove, start now and
// the time window per card; the board-wide buttons are in QueueControls.tsx, adding in
// QueueAdd.tsx. Every button is a host command the desktop's queue panel has too; the host's
// engine decides what starts (docs/host-api.md "Run queue").
import { useEffect, useState } from "react";
import { Icon } from "../components/icons";
import { tasksApi } from "../tasks/api";
import { queueOrder } from "../tasks/queueOrder";
import { HOST_RUNNER, runnerLabel, runnerOf } from "../tasks/runnerLogic";
import { scheduleOf } from "../tasks/scheduled";
import { taskStreamKey } from "../tasks/landingLogic";
import type { BoardState, Task } from "../tasks/types";
import { errText, getScope, useHostUi } from "./host";
import { hostApi, type QueuePreview } from "./hostApi";
import { busyAgents, moveInQueue } from "./queueLogic";
import { QueueAdd } from "./QueueAdd";
import { QueueControls } from "./QueueControls";
import { hrefs } from "./route";
import { Header, Menu } from "./screens";
import { usePwa } from "./store";
import { AgentBadge, Empty, IconButton, Skeleton } from "./ui";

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
  const [busy, setBusy] = useState(false);
  const s = state.board.settings;
  const byId = new Map(state.tasks.map((t) => [t.id, t]));
  const order = queueOrder(state);
  const agents = busyAgents(state);
  const max = Math.max(1, s.maxAgents || 1);
  const scope = getScope();
  const canEdit = scope !== "view";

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
  const reorder = (next: string[]) => void run(() => tasksApi.setQueue(root, next));
  const setWindow = (id: string, on: boolean) => {
    if (on && (!s.scheduleStart || !s.scheduleEnd)) {
      useHostUi.getState().toast(`${id} waits until a time window is set in the Run queue on the computer`, false);
    }
    void run(() => tasksApi.update(root, id, { schedule: on ? "window" : "" }));
  };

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
      {canEdit ? (
        <QueueControls root={root} state={state} scope={scope} waiting={order.length} busy={busy} run={run} />
      ) : (
        <p className="dim">This device can only look. Changing the queue needs the Tasks scope.</p>
      )}

      <h3 className="sect">Waiting</h3>
      {order.length === 0 ? <Empty>The queue is empty.</Empty> : null}
      <ol className="list">
        {order.map((id, i) => {
          const task = byId.get(id)!;
          const schedule = scheduleOf(task);
          const paused = schedule === "paused";
          return (
            <li key={id} className="row queue-row">
              <span className="queue-pos">{i + 1}</span>
              <TaskText
                root={root}
                task={task}
                note={preview?.waiting[id]}
                where={hosted ? runnerLabel(task, "", "")?.text : undefined}
                schedule={paused ? "Paused" : schedule ? "Scheduled" : undefined}
              />
              {canEdit ? (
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
                    icon="play"
                    label={paused ? `Continue ${id} now, outside the time window` : `Start ${id} now`}
                    onClick={() => void run(() => hostApi.start(root, id))}
                  />
                  {paused || taskStreamKey(task) ? null : (
                    <button
                      type="button"
                      className={`btn icon-btn${schedule ? " on" : ""}`}
                      aria-label={`Run ${id} only in the time window`}
                      aria-pressed={!!schedule}
                      disabled={busy}
                      onClick={() => setWindow(id, !schedule)}
                    >
                      <Icon name="clock" size={18} />
                    </button>
                  )}
                  <IconButton
                    icon="close"
                    label={`Remove ${id} from the queue`}
                    onClick={() => void run(() => hostApi.stop(root, id))}
                  />
                </span>
              ) : null}
            </li>
          );
        })}
      </ol>
      {canEdit ? <QueueAdd root={root} state={state} busy={busy} run={run} /> : null}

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
    </>
  );
}

function TaskText(props: { root: string; task: Task; note?: string; where?: string; schedule?: string }) {
  const { root, task, note, where, schedule } = props;
  return (
    <a className="grow row-plain" href={hrefs.card(root, task.id)}>
      <span className="meta mono">
        {task.id}
        {where ? ` · ${where}` : ""}
        {schedule ? <span className="badge">{schedule}</span> : null}
      </span>
      <span className="title">{task.title}</span>
      {note ? <span className="dim queue-why">{note}</span> : null}
    </a>
  );
}
