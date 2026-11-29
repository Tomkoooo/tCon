// Full terminal for one pane: xterm.js plus an extra-keys bar for what phone keyboards lack.
import { FitAddon } from "@xterm/addon-fit";
import { Terminal } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import { useEffect, useRef, useState } from "react";
import { ctrlChar, KEYS } from "./logic";
import { attachPane } from "./panes";
import { getClient, hasScope, usePwa } from "./store";

const cssVar = (n: string) => getComputedStyle(document.documentElement).getPropertyValue(n).trim() || undefined;

const EXTRA: { label: string; data: string }[] = [
  { label: "Esc", data: KEYS.esc },
  { label: "Tab", data: KEYS.tab },
  { label: "↑", data: KEYS.up },
  { label: "↓", data: KEYS.down },
  { label: "←", data: KEYS.left },
  { label: "→", data: KEYS.right },
  { label: "|", data: "|" },
  { label: "~", data: "~" },
  { label: "/", data: "/" },
  { label: "-", data: "-" },
];

export function TerminalView({ pane }: { pane: string }) {
  const host = useRef<HTMLDivElement>(null);
  const term = useRef<Terminal | null>(null);
  const [ctrl, setCtrl] = useState(false);
  const ctrlRef = useRef(false);
  const [err, setErr] = useState<string | null>(null);
  const [control, setControl] = useState(false);
  const controlRef = useRef(false);
  const online = usePwa((s) => s.link === "online");
  const canType = usePwa((s) => !!s.info && hasScope("terminal"));
  ctrlRef.current = ctrl;
  controlRef.current = control;

  async function write(data: string) {
    const c = getClient();
    if (!c || !controlRef.current) return;
    try {
      await c.call("pane.write", { pane, data });
    } catch (e) {
      setErr((e as Error).message);
    }
  }

  useEffect(() => {
    const client = getClient();
    if (!client || !online || !host.current) return;
    const t = new Terminal({ fontSize: 13, cursorBlink: true, scrollback: 3000, convertEol: false, theme: { background: cssVar("--bg"), foreground: cssVar("--fg") } });
    const fit = new FitAddon();
    t.loadAddon(fit);
    t.open(host.current);
    term.current = t;
    const doFit = () => {
      try {
        fit.fit();
        if (controlRef.current) client.call("pane.resize", { pane, cols: t.cols, rows: t.rows }).catch(() => {});
      } catch {
        /* not laid out yet */
      }
    };
    doFit();
    const ro = new ResizeObserver(doFit);
    ro.observe(host.current);
    t.onData((d) => {
      let data = d;
      if (ctrlRef.current) {
        const c = ctrlChar(d);
        if (c !== null) data = c;
        setCtrl(false);
      }
      void write(data);
    });
    let detach: (() => void) | null = null;
    let dead = false;
    attachPane(client, pane, t)
      .then((a) => {
        if (dead) a.detach();
        else detach = a.detach;
      })
      .catch((e: Error) => setErr(e.message));
    return () => {
      dead = true;
      ro.disconnect();
      detach?.();
      t.dispose();
      term.current = null;
      setControl(false);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [pane, online]);

  async function takeControl() {
    const c = getClient();
    if (!c) return;
    try {
      await c.call("pane.control", { pane });
      controlRef.current = true;
      setControl(true);
      const t = term.current;
      if (t) await c.call("pane.resize", { pane, cols: t.cols, rows: t.rows });
      t?.focus();
    } catch (e) {
      setErr((e as Error).message);
    }
  }

  return (
    <div className="terminal">
      <div className="term-host" ref={host} />
      {err && <p className="error">{err}</p>}
      {!canType ? (
        <p className="hint">This device is paired view-only. The terminal needs the <b>terminal</b> scope.</p>
      ) : !control ? (
        <button className="btn primary wide" onClick={takeControl}>Take control</button>
      ) : (
        <div className="extra-keys" role="toolbar" aria-label="Extra keys">
          <button className={`key${ctrl ? " on" : ""}`} aria-pressed={ctrl} onClick={() => setCtrl(!ctrl)}>Ctrl</button>
          {EXTRA.map((k) => (
            <button
              key={k.label}
              className="key"
              onClick={() => {
                const c = ctrl ? ctrlChar(k.data) : null;
                setCtrl(false);
                void write(c ?? k.data);
                term.current?.focus();
              }}
            >
              {k.label}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}
