// Find in a terminal (⌘F while a terminal has focus; T-102): next / previous, case and regex,
// Esc closes. Uses xterm's search addon on the pane's scrollback.
import { useEffect, useRef, useState } from "react";
import { create } from "zustand";
import { terminals } from "./registry";
import { Icon } from "../components/icons";
import "./findbar.css";

/** The pane whose find bar is open. */
export const useTermFind = create<{ paneId: string | null }>(() => ({ paneId: null }));
export const openTermFind = (paneId: string) => useTermFind.setState({ paneId });

/** A theme token as #rrggbb (the search addon only takes hex colors). */
function tokenHex(name: string): string | null {
  const v = getComputedStyle(document.documentElement).getPropertyValue(name).trim();
  const ctx = document.createElement("canvas").getContext("2d");
  if (!ctx || !v) return null;
  ctx.fillStyle = v;
  return ctx.fillStyle.startsWith("#") ? ctx.fillStyle : null;
}

/** Match highlights in the theme's colors (without them the matches are only selected). */
function decorations() {
  const match = tokenHex("--fg-dim");
  const active = tokenHex("--accent");
  return match && active ? { matchOverviewRuler: match, activeMatchColorOverviewRuler: active } : undefined;
}

export function FindBar({ paneId }: { paneId: string }) {
  const [q, setQ] = useState("");
  const [caseSensitive, setCase] = useState(false);
  const [regex, setRegex] = useState(false);
  const [count, setCount] = useState<{ index: number; total: number } | null>(null);
  const input = useRef<HTMLInputElement>(null);

  useEffect(() => {
    input.current?.focus();
    input.current?.select();
    const s = terminals.search(paneId);
    const sub = s?.onDidChangeResults((r) => setCount({ index: r.resultIndex, total: r.resultCount }));
    return () => {
      sub?.dispose();
      s?.clearDecorations();
    };
  }, [paneId]);

  const find = (back = false, incremental = false) => {
    const s = terminals.search(paneId);
    if (!s) return;
    if (!q) {
      s.clearDecorations();
      setCount(null);
      return;
    }
    const opts = { caseSensitive, regex, incremental, decorations: decorations() };
    if (back) s.findPrevious(q, opts);
    else s.findNext(q, opts);
  };
  useEffect(() => find(false, true), [q, caseSensitive, regex]); // eslint-disable-line react-hooks/exhaustive-deps

  const close = () => {
    useTermFind.setState({ paneId: null });
    terminals.focus(paneId);
  };

  return (
    <div className="term-find" onMouseDown={(e) => e.stopPropagation()}>
      <input
        ref={input}
        value={q}
        placeholder="Find"
        aria-label="Find in terminal"
        onChange={(e) => setQ(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Escape") close();
          else if (e.key === "Enter") find(e.shiftKey);
        }}
      />
      <span className="term-find-count">
        {q && count ? (count.total ? `${count.index + 1} of ${count.total}` : "No results") : ""}
      </span>
      <button
        className={`icon-btn${caseSensitive ? " on" : ""}`}
        title="Match case"
        onClick={() => setCase(!caseSensitive)}
      >
        Aa
      </button>
      <button
        className={`icon-btn${regex ? " on" : ""}`}
        title="Use regular expression"
        onClick={() => setRegex(!regex)}
      >
        .*
      </button>
      <button className="icon-btn" title="Previous (⇧↵)" aria-label="Previous match" onClick={() => find(true)}>
        <Icon name="arrowUp" size={14} />
      </button>
      <button className="icon-btn" title="Next (↵)" aria-label="Next match" onClick={() => find()}>
        <Icon name="arrowDown" size={14} />
      </button>
      <button className="icon-btn" title="Close (Esc)" aria-label="Close find" onClick={close}>
        <Icon name="close" size={14} />
      </button>
    </div>
  );
}
