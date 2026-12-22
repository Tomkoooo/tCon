// "Send to host": move cards and their work to the host. A card with a live agent is first asked
// to commit, log where it is and stop; the rest (bundle, queue for the host, sync) is
// `tcon_core::sync::handoff`. A failure leaves the card here and resumable.
import { api } from "../api";
import { isRemotePath } from "../remote/paths";
import { boardSyncApi } from "../sync/api";
import { closeAgentPane, holdQueue, livePane, pumpQueue } from "./agent";
import { handoffStep, sendableIds, streamMates } from "./handoffLogic";
import { loadMachine, myRunner } from "./machine";
import { useTasks } from "./store";

const SAVE_MINUTES = 10;

const SAVE_MESSAGE =
  "This task moves to the host. Save now: commit your work on your branch, add a line to the task's " +
  "Progress log saying where you are and what is next, then set agent: idle in the task file and stop.";

const trim = (p: string) => p.replace(/\/+$/, "");
const sleep = (ms: number) => new Promise((r) => window.setTimeout(r, ms));
const notice = (text: string, error = false) => useTasks.getState().setNotice(text, error);

const boardOf = async (root: string) => {
  await useTasks.getState().load(root);
  return useTasks.getState().boards[root]?.state;
};

async function transfer(root: string, ids: string[]): Promise<string> {
  const r = await boardSyncApi.handoff(root, ids);
  await useTasks.getState().load(root);
  const text = `${r.ids.join(", ")} sent to the host.${r.warning ? ` ${r.warning}` : ""}`;
  notice(text, !!r.warning);
  return text;
}

/** Wait for the asked agents to stop, then send. `live`: the cards that had a terminal. */
async function finish(root: string, ids: string[], live: string[], release: () => void) {
  try {
    for (const until = Date.now() + SAVE_MINUTES * 60_000; ;) {
      await sleep(5000);
      const state = await boardOf(root);
      const tasks = live.map((id) => state?.tasks.find((t) => t.id === id));
      const step = handoffStep(
        tasks,
        tasks.every((t) => !t || !livePane(t)),
      );
      if (step === "send") break;
      if (step === "finished") return notice(`${live.join(", ")} finished before saving: not sent.`);
      if (Date.now() > until)
        return notice(`${live.join(", ")} did not stop within ${SAVE_MINUTES} minutes: not sent.`, true);
    }
    const state = await boardOf(root);
    for (const t of state?.tasks ?? []) if (live.includes(t.id)) closeAgentPane(t);
    // Let the terminal go before the worktree is checked.
    await sleep(1500);
    try {
      await transfer(root, ids);
    } catch (e) {
      // Stopped here but not sent: leave it where "Resume Agent" finds it.
      for (const id of live)
        await useTasks
          .getState()
          .update(root, id, { agent: "interrupted", paneId: "", log: `Not sent to the host: ${String(e)}` });
      notice(`Not sent to the host: ${String(e)}`, true);
    }
  } finally {
    release();
    void pumpQueue(root);
  }
}

/** Send cards (their whole plan streams) to the host. Resolves with what happens; a running card
 *  is only asked to save here, and follows once its agent has stopped. */
export async function sendToHost(root: string, ids: string[]): Promise<string> {
  root = trim(root);
  if (isRemotePath(root)) throw new Error("This project is already on another machine.");
  const state = await boardOf(root);
  if (!state) throw new Error("No task board.");
  await loadMachine(root);
  const cards = streamMates(state.tasks, ids, myRunner(root));
  const blocked = cards.find((t) => t.agent === "blocked" && livePane(t));
  if (blocked) throw new Error(`${blocked.id} is waiting for your answer: answer it first.`);
  // An agent at its usage limit can't answer: stop it, it resumes (here or there) from its log.
  for (const t of cards.filter((t) => t.agent === "limited")) {
    closeAgentPane(t);
    await useTasks
      .getState()
      .update(root, t.id, { agent: "interrupted", paneId: "", log: "Stopped at its usage limit to send it" });
  }
  const live = cards.filter((t) => ["running", "planning"].includes(t.agent) && livePane(t));
  if (!live.length) return transfer(root, ids);

  const release = holdQueue(root);
  for (const t of live) {
    const pane = livePane(t)!;
    // Enter goes separately: together with a long text Claude takes it as part of a paste.
    await api.ptyWrite(pane, SAVE_MESSAGE).catch(() => {});
    await sleep(300);
    await api.ptyWrite(pane, "\r").catch(() => {});
  }
  const names = live.map((t) => t.id);
  void finish(root, ids, names, release);
  const text = `Asked ${names.join(", ")} to commit and stop; it is sent to the host after that.`;
  notice(text);
  return text;
}

/** The whole queue of a board, as far as it can be sent from here. */
export async function sendQueueToHost(root: string): Promise<string> {
  root = trim(root);
  const state = await boardOf(root);
  await loadMachine(root);
  const ids = state ? sendableIds(state.tasks, myRunner(root)) : [];
  if (!ids.length) throw new Error("No queued cards on this computer.");
  return sendToHost(root, ids);
}
