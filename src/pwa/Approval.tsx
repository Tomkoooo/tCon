// A blocked agent: what its terminal says right now, and quick replies. Replies are keystrokes
// into the pane, so they need the `terminal` scope and take control of the pane for a moment.
import { Terminal } from "@xterm/xterm";
import { useEffect, useRef, useState } from "react";
import { KEYS } from "./logic";
import { attachPane, screenLines } from "./panes";
import { getClient, hasScope, usePwa } from "./store";

export function Approval({ pane }: { pane: string }) {
  const [lines, setLines] = useState<string[]>([]);
  const [text, setText] = useState("");
  const [err, setErr] = useState<string | null>(null);
  const [sent, setSent] = useState<string | null>(null);
  const controlled = useRef(false);
  const online = usePwa((s) => s.link === "online");
  const canReply = usePwa((s) => !!s.info && hasScope("terminal"));

  useEffect(() => {
    const client = getClient();
    if (!client || !online || !pane) return;
    const term = new Terminal({ cols: 100, rows: 40, scrollback: 200, allowProposedApi: true });
    let timer: ReturnType<typeof setTimeout> | null = null;
    const update = () => {
      if (timer) return;
      timer = setTimeout(() => {
        timer = null;
        setLines(screenLines(term));
      }, 150);
    };
    let detach: (() => void) | null = null;
    let dead = false;
    attachPane(client, pane, term, update)
      .then((a) => {
        if (dead) a.detach();
        else detach = a.detach;
      })
      .catch((e: Error) => setErr(e.message));
    return () => {
      dead = true;
      if (timer) clearTimeout(timer);
      detach?.();
      controlled.current = false;
      term.dispose();
    };
  }, [pane, online]);

  async function send(data: string, label: string) {
    const client = getClient();
    if (!client) return;
    setErr(null);
    try {
      if (!controlled.current) {
        await client.call("pane.control", { pane });
        controlled.current = true;
      }
      await client.call("pane.write", { pane, data });
      setSent(label);
      setTimeout(() => setSent(null), 2500);
    } catch (e) {
      setErr((e as Error).message);
    }
  }

  return (
    <div className="approval">
      <pre className="screen" aria-label="Last terminal lines">{lines.length ? lines.join("\n") : "Waiting for terminal output…"}</pre>
      {canReply ? (
        <>
          <div className="row">
            <button className="btn primary" onClick={() => send(KEYS.enter, "Yes")}>Yes</button>
            <button className="btn danger" onClick={() => send(KEYS.esc, "No")}>No</button>
          </div>
          <form
            className="row"
            onSubmit={(e) => {
              e.preventDefault();
              if (!text.trim()) return;
              void send(text + KEYS.enter, "Message").then(() => setText(""));
            }}
          >
            <input value={text} onChange={(e) => setText(e.target.value)} placeholder="Type a reply…" aria-label="Reply to the agent" autoCapitalize="off" autoCorrect="off" />
            <button className="btn" type="submit">Send</button>
          </form>
          <p className="hint">Yes presses Enter (the highlighted choice), No presses Esc. Open the terminal for other answers.</p>
        </>
      ) : (
        <p className="hint">Answering needs the <b>terminal</b> scope. Pair this device again with that scope on the host.</p>
      )}
      {sent && <p className="ok">{sent} sent.</p>}
      {err && <p className="error">{err}</p>}
    </div>
  );
}
