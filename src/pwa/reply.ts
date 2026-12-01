// Answer a blocked agent: type into its terminal over the host's `/api/term` socket (docs/host-api.md).
// The socket is opened only for the answer: take control, send the keys, give control back.
import { getToken } from "./host";

/** Keys a quick reply sends. Yes presses Enter (the highlighted choice), No presses Esc. */
export const KEYS = { yes: "\r", no: "\x1b", enter: "\r" } as const;

const FAIL =
  "Couldn't reach the agent's terminal. Replies work while the desktop app has that agent's terminal open, and need a device paired with the Terminal scope.";

export function sendKeys(root: string, id: string, data: string, timeoutMs = 8000): Promise<void> {
  return new Promise((resolve, reject) => {
    const token = getToken();
    if (!token) return reject(new Error("Not signed in."));
    const proto = location.protocol === "https:" ? "wss" : "ws";
    const url = `${proto}://${location.host}/api/term?root=${encodeURIComponent(root)}&id=${encodeURIComponent(id)}&token=${encodeURIComponent(token)}`;
    const ws = new WebSocket(url);
    let done = false;
    const finish = (err?: Error) => {
      if (done) return;
      done = true;
      clearTimeout(timer);
      try {
        ws.close();
      } catch {
        /* already closed */
      }
      if (err) reject(err);
      else resolve();
    };
    const timer = setTimeout(() => finish(new Error(FAIL)), timeoutMs);
    ws.onopen = () => ws.send(JSON.stringify({ type: "control" }));
    ws.onerror = () => finish(new Error(FAIL));
    ws.onclose = () => finish(new Error(FAIL));
    ws.onmessage = (ev) => {
      if (typeof ev.data !== "string") return; // terminal output is not needed here
      let m: { type?: string; holder?: boolean; message?: string };
      try {
        m = JSON.parse(ev.data);
      } catch {
        return;
      }
      if (m.type === "error") finish(new Error(m.message ?? FAIL));
      else if (m.type === "control" && m.holder) {
        ws.send(JSON.stringify({ type: "input", data }));
        ws.send(JSON.stringify({ type: "release" }));
        // let the frames leave before closing
        setTimeout(() => finish(), 150);
      }
    };
  });
}
