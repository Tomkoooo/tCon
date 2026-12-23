// The queue screen's board-wide buttons: stop and resume, goal runs, the agent limit and
// "Stop all now". All but the last (and "Start next only") are board settings, which a paired
// device may change only with the Terminal scope.
import { useState } from "react";
import { Icon } from "../components/icons";
import { tasksApi } from "../tasks/api";
import { endGoalPatch, startGoalPatch, type Goal } from "../tasks/goalLogic";
import type { BoardSettings, BoardState } from "../tasks/types";
import { hostApi } from "./hostApi";
import { useHostUi } from "./host";
import { busyAgents } from "./queueLogic";
import { stopAll } from "./queueActions";
import { Sheet } from "./ui";

export interface QueueRun {
  busy: boolean;
  /** One change at a time; the board that comes back (or the error) is what shows. */
  run: (fn: () => Promise<unknown>) => Promise<void>;
}

export function QueueControls({
  root,
  state,
  scope,
  waiting,
  busy,
  run,
}: QueueRun & { root: string; state: BoardState; scope: string; waiting: number }) {
  const [askGoal, setAskGoal] = useState(false);
  const s = state.board.settings;
  const max = Math.max(1, s.maxAgents || 1);
  const running = busyAgents(state).length;
  const settings = scope === "terminal";
  const save = (patch: Partial<BoardSettings>) => tasksApi.saveSettings(root, { ...s, ...patch });
  const startNext = () =>
    void run(async () => {
      const r = await hostApi.pump(root, true);
      for (const [id, why] of r.failed) useHostUi.getState().toast(`${id}: ${why}`);
    });
  const stopNow = () => {
    const what = `Stop ${running} running agent${running === 1 ? "" : "s"} now?`;
    const dropped = !settings && !s.paused && waiting;
    const note = dropped
      ? `\n\nThis device can't stop the queue, so the ${waiting} waiting task${waiting === 1 ? "" : "s"} will be taken out of it, or the next one would start.`
      : "";
    if (confirm(what + note)) void run(() => stopAll(root, state, settings));
  };

  return (
    <>
      <div className="actions">
        {settings && s.paused ? (
          <button
            type="button"
            className="btn primary"
            disabled={busy}
            onClick={() => void run(() => save({ paused: false }))}
          >
            <Icon name="play" size={16} /> Resume
          </button>
        ) : null}
        {s.paused ? (
          <button type="button" className="btn" disabled={busy || !waiting} onClick={startNext}>
            Start next only
          </button>
        ) : settings ? (
          <button
            type="button"
            className="btn"
            disabled={busy}
            onClick={() => void run(() => save({ paused: true, ...endGoalPatch(s) }))}
          >
            <Icon name="pause" size={16} /> Stop after current
          </button>
        ) : null}
        {settings && !s.runGoal ? (
          <button type="button" className="btn" disabled={busy} onClick={() => setAskGoal(true)}>
            Run to a goal…
          </button>
        ) : null}
        {running ? (
          <button type="button" className="btn danger" disabled={busy} onClick={stopNow}>
            <Icon name="stop" size={16} /> Stop all now
          </button>
        ) : null}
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
      {settings ? (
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
      ) : (
        <p className="dim">
          Stop after current, Resume, goal runs and the number of agents need the Terminal scope. Pair this device again
          with it to use them.
        </p>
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
