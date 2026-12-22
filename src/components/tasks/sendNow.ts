import { useTasks } from "../../tasks/store";

/** Run a send and show its error as a notice. */
export async function sendNow(send: () => Promise<string>) {
  try {
    await send();
  } catch (e) {
    useTasks.getState().setNotice(String(e), true);
  }
}
