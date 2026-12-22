// Where a card runs, for boards connected to a host: the labels of the cards, queue rows, drawer
// and dashboard.
import { isRemotePath } from "../../remote/paths";
import { useMachine } from "../../tasks/machine";
import { runnerLabel } from "../../tasks/runnerLogic";
import type { Task } from "../../tasks/types";

export const thisMachine = () => (/Mac/i.test(navigator.platform) ? "This Mac" : "This computer");

export function useRunnerLabel(root: string, task: Task) {
  const key = root.replace(/\/+$/, "");
  const machine = useMachine((s) => s.byRoot[key]);
  // A project on another tCon has no identity of its own here: its host is the other side.
  if (!machine?.synced && !isRemotePath(key)) return null;
  return runnerLabel(task, machine?.id ?? "", thisMachine());
}
