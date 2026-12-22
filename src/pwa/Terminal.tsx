// A terminal of the host in the browser: xterm.js over the host's WebSocket (`/api/term/ws`),
// with a key bar for what a phone keyboard lacks. The tmux session lives on the host, so closing
// the page only drops the attach; opening it again redraws the same screen.
import { FitAddon } from "@xterm/addon-fit";
import { Terminal as XTerm } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import { useCallback, useEffect, useRef, useState } from "react";
import { Icon } from "../components/icons";
import { getToken, useHostUi } from "./host";
import { hostApi } from "./hostApi";
import { hrefs } from "./route";
import { Header } from "./screens";
import { keyBytes, nextBackoff, swipeLines, termUrl } from "./termKeys";

const FONT_KEY = "tcon.pwa.termFont";
const readFont = () => {
  try {
    return Math.min(24, Math.max(9, Number(localStorage.getItem(FONT_KEY)) || 13));
  } catch {
    return 13;
  }
};

type Link = "connecting" | "open" | "retry" | "ended";

/** Height of the visible page (shrinks when the on-screen keyboard is up), so the key bar stays above it. */
function useVisibleHeight(): number {
  const [h, setH] = useState(() => window.visualViewport?.height ?? window.innerHeight);
  useEffect(() => {
    const vv = window.visualViewport;
    const f = () => setH(vv?.height ?? window.innerHeight);
    vv?.addEventListener("resize", f);
    window.addEventListener("resize", f);
    return () => {
      vv?.removeEventListener("resize", f);
      window.removeEventListener("resize", f);
    };
  }, []);
  return h;
}

export default function TerminalScreen({ root, id }: { root: string; id: string }) {
  const box = useRef<HTMLDivElement>(null);
  const term = useRef<XTerm | null>(null);
  const fit = useRef<FitAddon | null>(null);
  const sock = useRef<WebSocket | null>(null);
  const ctrl = useRef(false);
  const [link, setLink] = useState<Link>("connecting");
  const [ctrlOn, setCtrlOn] = useState(false);
  const [font, setFont] = useState(readFont);
  const height = useVisibleHeight();

  const send = useCallback((s: string) => {
    const ws = sock.current;
    if (ws?.readyState === WebSocket.OPEN) ws.send(new TextEncoder().encode(s));
  }, []);

  // The terminal itself, once per page.
  useEffect(() => {
    const el = box.current;
    if (!el) return;
    const css = getComputedStyle(document.documentElement);
    const t = new XTerm({
      fontSize: readFont(),
      fontFamily: css.getPropertyValue("--font-mono") || "ui-monospace, Menlo, monospace",
      cursorBlink: true,
      scrollback: 5000,
      allowProposedApi: true,
      theme: {
        background: css.getPropertyValue("--term-bg").trim() || undefined,
        foreground: css.getPropertyValue("--term-fg").trim() || undefined,
      },
    });
    const f = new FitAddon();
    t.loadAddon(f);
    t.open(el);
    f.fit();
    t.onData((d) => {
      // The Ctrl button turns the next letter into its control code.
      if (ctrl.current && d.length === 1 && /[a-z]/i.test(d)) {
        ctrl.current = false;
        setCtrlOn(false);
        send(String.fromCharCode(d.toLowerCase().charCodeAt(0) - 96));
      } else send(d);
    });
    t.onResize(({ cols, rows }) => {
      const ws = sock.current;
      if (ws?.readyState === WebSocket.OPEN) ws.send(JSON.stringify({ type: "resize", cols, rows }));
    });
    term.current = t;
    fit.current = f;
    const ro = new ResizeObserver(() => f.fit());
    ro.observe(el);
    return () => {
      ro.disconnect();
      t.dispose();
      term.current = fit.current = null;
    };
  }, [send]);

  // A vertical swipe scrolls. xterm has no history of a tmux session (tmux draws on the
  // alternate screen), so the host scrolls it; a terminal with its own scrollback scrolls here.
  useEffect(() => {
    const el = box.current;
    if (!el) return;
    let y: number | null = null;
    let carry = 0;
    let pending = 0;
    let timer: number | undefined;
    const flush = () => {
      timer = undefined;
      const ws = sock.current;
      if (pending && ws?.readyState === WebSocket.OPEN) ws.send(JSON.stringify({ type: "scroll", lines: pending }));
      pending = 0;
    };
    const start = (e: TouchEvent) => {
      y = e.touches.length === 1 ? e.touches[0].clientY : null;
      carry = 0;
    };
    const move = (e: TouchEvent) => {
      const t = term.current;
      if (y === null || !t || e.touches.length !== 1) return;
      e.preventDefault();
      e.stopPropagation(); // not xterm's own touch scrolling on top of this
      const next = e.touches[0].clientY;
      const cell = (el.querySelector(".xterm-screen")?.clientHeight ?? 0) / t.rows;
      const r = swipeLines(carry, next - y, cell);
      y = next;
      carry = r.carry;
      if (!r.lines) return;
      if (t.buffer.active.baseY > 0) return t.scrollLines(-r.lines);
      pending += r.lines;
      // at most ~16 messages a second: each one runs tmux on the host
      timer ??= window.setTimeout(flush, 60);
    };
    el.addEventListener("touchstart", start, { capture: true, passive: true });
    el.addEventListener("touchmove", move, { capture: true, passive: false });
    return () => {
      window.clearTimeout(timer);
      el.removeEventListener("touchstart", start, { capture: true });
      el.removeEventListener("touchmove", move, { capture: true });
    };
  }, []);

  // The socket: reconnects after a drop (phone asleep, network change) and redraws the screen.
  useEffect(() => {
    let dead = false;
    let attempt = 0;
    let timer: number | undefined;
    const open = () => {
      const t = term.current;
      const token = getToken();
      if (dead || !t || !token) return;
      setLink(attempt ? "retry" : "connecting");
      const ws = new WebSocket(termUrl(location, id, token, t.cols, t.rows));
      ws.binaryType = "arraybuffer";
      sock.current = ws;
      ws.onopen = () => {
        attempt = 0;
        setLink("open");
        t.reset(); // tmux redraws the whole screen on attach
        t.focus();
      };
      ws.onmessage = (e) => {
        if (e.data instanceof ArrayBuffer) t.write(new Uint8Array(e.data));
      };
      ws.onclose = (e) => {
        if (dead || sock.current !== ws) return;
        // 1000: the tmux session ended; 1011: the host couldn't attach to it.
        if (e.code === 1000 || e.code === 1011) return setLink("ended");
        setLink("retry");
        const n = attempt++;
        timer = window.setTimeout(async () => {
          // Refused upgrades look like plain drops: after a few tries ask whether it still exists.
          if (n >= 2) {
            const l = await hostApi.termList(root).catch(() => null);
            if (dead) return;
            if (l && !l.terminals.some((x) => x.id === id)) return setLink("ended");
          }
          open();
        }, nextBackoff(n));
      };
    };
    open();
    const back = () => {
      if (!document.hidden && sock.current?.readyState !== WebSocket.OPEN) {
        window.clearTimeout(timer);
        attempt = 0;
        open();
      }
    };
    document.addEventListener("visibilitychange", back);
    window.addEventListener("online", back);
    return () => {
      dead = true;
      window.clearTimeout(timer);
      document.removeEventListener("visibilitychange", back);
      window.removeEventListener("online", back);
      sock.current?.close();
      sock.current = null;
    };
  }, [id, root]);

  useEffect(() => {
    if (!term.current) return;
    term.current.options.fontSize = font;
    fit.current?.fit();
    try {
      localStorage.setItem(FONT_KEY, String(font));
    } catch {
      /* not remembered */
    }
  }, [font]);

  const paste = async () => {
    try {
      const text = await navigator.clipboard.readText();
      if (text) term.current?.paste(text);
    } catch {
      useHostUi.getState().toast("Paste isn't allowed here: long-press in the terminal and choose Paste");
    }
  };
  const key = (name: string) => {
    send(keyBytes(name));
    term.current?.focus();
  };
  const status: Record<Link, string> = {
    connecting: "Connecting…",
    open: "",
    retry: "Reconnecting…",
    ended: "The terminal ended",
  };

  return (
    <div className="term-screen" style={{ height }}>
      <Header title={id.replace(/^tcon-/, "")} back={hrefs.terms(root)}>
        <button
          type="button"
          className="btn icon-btn"
          aria-label="Smaller text"
          onClick={() => setFont((f) => Math.max(9, f - 1))}
        >
          <span aria-hidden="true">A−</span>
        </button>
        <button
          type="button"
          className="btn icon-btn"
          aria-label="Larger text"
          onClick={() => setFont((f) => Math.min(24, f + 1))}
        >
          <span aria-hidden="true">A+</span>
        </button>
      </Header>
      {status[link] ? <div className={`term-status ${link}`}>{status[link]}</div> : null}
      <div className="term-box" ref={box} />
      <div className="keybar" role="toolbar" aria-label="Keys">
        {(
          [
            ["Esc", "Esc"],
            ["Tab", "Tab"],
            ["↑", "Up"],
            ["↓", "Down"],
            ["←", "Left"],
            ["→", "Right"],
            ["^C", "C-c"],
            ["⇧⏎", "S-Enter"],
          ] as const
        ).map(([label, name]) => (
          <button
            key={name}
            type="button"
            className="key"
            onMouseDown={(e) => e.preventDefault()}
            onClick={() => key(name)}
          >
            {label}
          </button>
        ))}
        <button
          type="button"
          className={`key${ctrlOn ? " on" : ""}`}
          aria-pressed={ctrlOn}
          onMouseDown={(e) => e.preventDefault()}
          onClick={() => {
            ctrl.current = !ctrl.current;
            setCtrlOn(ctrl.current);
            term.current?.focus();
          }}
        >
          Ctrl
        </button>
        <button type="button" className="key" onMouseDown={(e) => e.preventDefault()} onClick={() => void paste()}>
          <Icon name="copy" size={16} /> Paste
        </button>
      </div>
    </div>
  );
}
