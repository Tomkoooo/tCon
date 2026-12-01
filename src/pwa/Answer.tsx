// Answer a running agent from the phone: Allow / Deny when Claude shows a permission or choice
// prompt (the host detects it on the agent's screen), and a text box for anything else.
import { useEffect, useState } from "react";
import { errText, useHostUi } from "./host";
import { hostApi, type AgentPrompt } from "./hostApi";

/** The prompt on the agent's screen, looked up when its output changes (debounced). */
export function usePrompt(root: string, id: string, output: string | undefined): AgentPrompt | null {
  const [p, setP] = useState<AgentPrompt | null>(null);
  useEffect(() => {
    let live = true;
    const h = setTimeout(() => {
      hostApi.prompt(root, id).then(
        (r) => live && setP(r),
        () => live && setP(null),
      );
    }, 400);
    return () => {
      live = false;
      clearTimeout(h);
    };
  }, [root, id, output]);
  return p;
}

export function AnswerBar({ root, id, output }: { root: string; id: string; output: string | undefined }) {
  const prompt = usePrompt(root, id, output);
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);
  const toast = useHostUi((s) => s.toast);
  const answer = async (a: string) => {
    setBusy(true);
    try {
      await hostApi.answer(root, id, a);
      if (a !== "allow" && a !== "deny") setText("");
    } catch (e) {
      toast(errText(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className="answer">
      {prompt ? (
        <>
          {prompt.question ? <p className="question">{prompt.question}</p> : null}
          <ol className="prompt-options">
            {prompt.options.map((o) => (
              <li key={o}>{o}</li>
            ))}
          </ol>
          <div className="actions">
            <button type="button" className="btn primary" disabled={busy} onClick={() => void answer("allow")}>
              Allow
            </button>
            <button type="button" className="btn danger" disabled={busy} onClick={() => void answer("deny")}>
              Deny
            </button>
          </div>
        </>
      ) : null}
      <form
        className="answer-form"
        onSubmit={(e) => {
          e.preventDefault();
          if (text.trim()) void answer(text);
        }}
      >
        <input
          value={text}
          placeholder="Answer or follow-up for the agent"
          aria-label="Message to the agent"
          autoCapitalize="sentences"
          onChange={(e) => setText(e.target.value)}
        />
        <button type="submit" className="btn" disabled={busy || !text.trim()}>
          Send
        </button>
      </form>
    </div>
  );
}
