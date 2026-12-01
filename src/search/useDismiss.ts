// Close an overlay on Escape at the document level, wherever focus is (terminal, editor, nothing).
// Registered in the capture phase so xterm/CodeMirror can't swallow the key first.
import { useEffect, useRef } from "react";

export function useDismiss(close: () => void, enabled = true) {
  const ref = useRef(close);
  ref.current = close;
  useEffect(() => {
    if (!enabled) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.isComposing) return;
      e.preventDefault();
      e.stopPropagation();
      ref.current();
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [enabled]);
}
