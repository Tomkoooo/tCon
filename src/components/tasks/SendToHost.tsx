// "Send to host" buttons (drawer, bulk bar, run queue) for boards connected to a host.
import { useState } from "react";
import { sendQueueToHost, sendToHost } from "../../tasks/handoff";
import { canSend } from "../../tasks/handoffLogic";
import { useMachine } from "../../tasks/machine";
import type { Task } from "../../tasks/types";
import { Icon } from "../icons";
import { sendNow } from "./sendNow";

export function SendToHost({
  root,
  tasks,
  queue,
  onSent,
}: {
  root: string;
  /** The cards to send; ignored with `queue`. */
  tasks: Task[];
  /** Send every queued card of this computer. */
  queue?: boolean;
  onSent?(): void;
}) {
  const machine = useMachine((s) => s.byRoot[root.replace(/\/+$/, "")]);
  const [busy, setBusy] = useState(false);
  const ids = machine?.synced ? tasks.filter((t) => canSend(t, machine.id)).map((t) => t.id) : [];
  if (!ids.length) return null;
  const send = async () => {
    setBusy(true);
    onSent?.();
    await sendNow(() => (queue ? sendQueueToHost(root) : sendToHost(root, ids)));
    setBusy(false);
  };
  return (
    <button
      className={`btn small${queue ? " tkq-send" : ""}`}
      disabled={busy}
      title="Move to the host with the branch. A running agent saves and stops first; its Claude transcript stays here."
      onClick={() => void send()}
    >
      <Icon name="cloud" size={14} />
      {busy ? "Sending…" : queue ? "Send queue to host" : "Send to host"}
    </button>
  );
}
