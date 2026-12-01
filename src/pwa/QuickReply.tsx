// Quick answers for a blocked agent: Yes / No / a typed message. Needs the Terminal scope.
import { useState } from "react";
import { canType } from "./host";
import { KEYS, sendKeys } from "./reply";

export function QuickReply({ root, id }: { root: string; id: string }) {
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState<{ text: string; bad: boolean } | null>(null);

  if (!canType()) {
    return <p className="dim">Answering needs a device paired with the Terminal scope.</p>;
  }

  async function send(data: string, label: string): Promise<boolean> {
    setBusy(true);
    setNote(null);
    try {
      await sendKeys(root, id, data);
      setNote({ text: `${label} sent.`, bad: false });
      return true;
    } catch (e) {
      setNote({ text: (e as Error).message, bad: true });
      return false;
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="reply">
      <div className="reply-row">
        <button type="button" className="btn primary" disabled={busy} onClick={() => void send(KEYS.yes, "Yes")}>
          Yes
        </button>
        <button type="button" className="btn danger" disabled={busy} onClick={() => void send(KEYS.no, "No")}>
          No
        </button>
      </div>
      <form
        className="reply-row"
        onSubmit={(e) => {
          e.preventDefault();
          if (!text.trim()) return;
          void send(text + KEYS.enter, "Message").then((ok) => ok && setText(""));
        }}
      >
        <input
          value={text}
          onChange={(e) => setText(e.target.value)}
          placeholder="Type a reply…"
          aria-label="Reply to the agent"
          autoCapitalize="off"
          autoCorrect="off"
        />
        <button type="submit" className="btn" disabled={busy || !text.trim()}>
          Send
        </button>
      </form>
      <p className="dim">Yes presses Enter (the highlighted choice), No presses Esc.</p>
      {note && (
        <p className={note.bad ? "error" : "ok"} role={note.bad ? "alert" : "status"}>
          {note.text}
        </p>
      )}
    </div>
  );
}
