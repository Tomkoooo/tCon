// Run queue panel rows of a board that is synced with a host: where new queue entries run, and
// which machine does the board's automation.
import { useEffect } from "react";
import { loadMachine, setRunOnHost, useMachine } from "../../tasks/machine";
import { describeRunner, HOST_RUNNER } from "../../tasks/runnerLogic";
import { useTasks } from "../../tasks/store";
import type { BoardState } from "../../tasks/types";
import { Segmented } from "../ui";
import { thisMachine } from "./runnerLabel";
import { SendToHost } from "./SendToHost";

export function RunOnRows({ root, state }: { root: string; state: BoardState }) {
  const key = root.replace(/\/+$/, "");
  const machine = useMachine((s) => s.byRoot[key]);
  const onHost = useMachine((s) => !!s.onHost[key]);
  useEffect(() => void loadMachine(key), [key, state]);
  if (!machine?.synced) return null;
  const auto = state.board.settings.autoRunner;
  const other = auto && auto !== machine.id && auto !== HOST_RUNNER ? auto : "";
  const options = [
    { value: machine.id, label: thisMachine() },
    { value: HOST_RUNNER, label: "Host" },
    ...(other ? [{ value: other, label: describeRunner(other) }] : []),
  ];
  return (
    <>
      <span className="tkq-label" title="Where tasks you add to the queue (or approve in a plan) run">
        Run on
      </span>
      <Segmented
        ariaLabel="Run on"
        value={onHost ? HOST_RUNNER : machine.id}
        onChange={(v) => setRunOnHost(key, v === HOST_RUNNER)}
        options={options.slice(0, 2)}
      />
      <span
        className="tkq-label"
        title="Auto-pickup, planning new Inbox cards, review and ship run on one machine, so two never do the same work"
      >
        {auto ? "Automation runs on" : "Automation runs on — choose one"}
      </span>
      <Segmented
        ariaLabel="Automation runs on"
        value={auto}
        onChange={(v) => void useTasks.getState().saveSettings(key, { autoRunner: v })}
        options={options}
      />
      <SendToHost root={key} tasks={state.tasks.filter((t) => t.agent === "queued")} queue />
    </>
  );
}
