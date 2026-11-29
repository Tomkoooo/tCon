// Attach a terminal pane of the host to an xterm instance (visible or headless).
import type { Terminal } from "@xterm/xterm";
import type { HostClient } from "./client";

export interface Attachment {
  detach: () => void;
}

/** Stream a pane into `term`: replay first, then live output. The host keeps a replay buffer, so a
 *  late attach shows the current screen. `onData` fires after every write (throttle in the caller). */
export async function attachPane(client: HostClient, pane: string, term: Terminal, onData?: () => void): Promise<Attachment> {
  const offFrame = client.onFrame((p, data) => {
    if (p !== pane) return;
    term.write(data, onData);
  });
  const offReset = client.on("pane-reset", (p) => {
    if ((p as { paneId?: string }).paneId === pane) term.reset();
  });
  try {
    await client.call("pane.attach", { pane });
  } catch (e) {
    offFrame();
    offReset();
    throw e;
  }
  return {
    detach: () => {
      offFrame();
      offReset();
      client.call("pane.release", { pane }).catch(() => {});
      client.call("pane.detach", { pane }).catch(() => {});
    },
  };
}

/** Visible text of the terminal's current screen, trailing blank lines removed. */
export function screenLines(term: Terminal, max = 14): string[] {
  const buf = term.buffer.active;
  const out: string[] = [];
  for (let i = 0; i < buf.length; i++) out.push(buf.getLine(i)?.translateToString(true) ?? "");
  while (out.length && !out[out.length - 1].trim()) out.pop();
  return out.filter((l) => l.trim()).slice(-max);
}
