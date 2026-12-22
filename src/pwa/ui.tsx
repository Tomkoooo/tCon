import { useEffect, useState, type ReactNode } from "react";
import { Icon, type IconName } from "../components/icons";
import type { Task } from "../tasks/types";
import { agentLabel } from "./board";
import { reconnect, useHostUi } from "./host";
import { reloadNow, useUpdate } from "./update";
import { HOST_RUNNER, runnerLabel, runnerOf } from "../tasks/runnerLogic";
import { usePwa } from "./store";

export function Skeleton({ rows = 4 }: { rows?: number }) {
  return (
    <div className="skel" aria-busy="true" aria-label="Loading">
      {Array.from({ length: rows }, (_, i) => (
        <div key={i} className="skel-row" />
      ))}
    </div>
  );
}

export function Empty({ children }: { children: ReactNode }) {
  return <p className="empty">{children}</p>;
}

/** The agent state of a card; with `root`, also where it runs on a board connected to a host. */
export function AgentBadge({ task, root }: { task: Task; root?: string }) {
  const hosted = usePwa((s) => !!root && !!s.boards[root]?.tasks.some((t) => runnerOf(t) === HOST_RUNNER));
  const a = agentLabel(task.agent);
  const where = hosted ? runnerLabel(task, "", "") : null;
  const queued = task.agent === "queued" && !!where;
  if (!a.label && !where) return null;
  return (
    <>
      {where && !queued ? <span className="badge">{where.name}</span> : null}
      {a.label ? (
        <span className={`badge tone-${a.tone}${a.busy ? " busy" : ""}`} title={a.title}>
          {queued ? where.text : a.label}
        </span>
      ) : null}
    </>
  );
}

export function PriorityDot({ priority }: { priority: string }) {
  if (priority === "none" || !priority) return null;
  return (
    <span className={`prio prio-${priority}`} title={`${priority} priority`}>
      {priority}
    </span>
  );
}

export function IconButton({
  icon,
  label,
  onClick,
  primary,
}: {
  icon: IconName;
  label: string;
  onClick: () => void;
  primary?: boolean;
}) {
  return (
    <button
      type="button"
      className={`btn icon-btn${primary ? " primary" : ""}`}
      aria-label={label}
      title={label}
      onClick={onClick}
    >
      <Icon name={icon} size={20} />
    </button>
  );
}

export function Toasts() {
  const { toasts, dismiss } = useHostUi();
  return (
    <div className="toasts" role="status" aria-live="polite">
      {toasts.map((t) => (
        <button key={t.id} type="button" className={`toast${t.bad ? " bad" : ""}`} onClick={() => dismiss(t.id)}>
          {t.text}
        </button>
      ))}
    </div>
  );
}

const hhmm = (ms: number) => new Date(ms).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });

/** Live-stream state for the header: live / reconnecting / offline since HH:MM. */
export function connLabel(
  conn: string,
  lostAt: number | null,
  online: boolean,
  now: number,
): { tone: string; text: string } {
  if (conn === "open") return { tone: "ok", text: "Live" };
  if (!online || (lostAt && now - lostAt > 15_000)) {
    return { tone: "bad", text: lostAt ? `Offline since ${hhmm(lostAt)}` : "Offline" };
  }
  return { tone: "warn", text: conn === "connecting" && !lostAt ? "Connecting…" : "Reconnecting…" };
}

function useOnline() {
  const [online, setOnline] = useState(() => typeof navigator === "undefined" || navigator.onLine);
  useEffect(() => {
    const f = () => setOnline(navigator.onLine);
    window.addEventListener("online", f);
    window.addEventListener("offline", f);
    return () => {
      window.removeEventListener("online", f);
      window.removeEventListener("offline", f);
    };
  }, []);
  return online;
}

export function ConnDot() {
  const conn = useHostUi((s) => s.conn);
  const lostAt = useHostUi((s) => s.lostAt);
  const online = useOnline();
  // re-render while down, so "Reconnecting…" turns into "Offline since …"
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    if (conn === "open") return;
    const h = setInterval(() => setNow(Date.now()), 5000);
    return () => clearInterval(h);
  }, [conn]);
  const { tone, text } = connLabel(conn, lostAt, online, now);
  return (
    <button
      type="button"
      className={`conn conn-${tone}`}
      title={conn === "open" ? "Changes appear by themselves" : "Tap to reconnect now"}
      onClick={() => conn !== "open" && reconnect()}
    >
      <span className="conn-dot" aria-hidden="true" />
      <span className="conn-text">{text}</span>
    </button>
  );
}

/** Only when the host has been away for a while; short blips just show in the header dot. */
export function ConnBanner() {
  const conn = useHostUi((s) => s.conn);
  const lostAt = useHostUi((s) => s.lostAt);
  const online = useOnline();
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    if (conn === "open") return;
    const h = setInterval(() => setNow(Date.now()), 5000);
    return () => clearInterval(h);
  }, [conn]);
  if (connLabel(conn, lostAt, online, now).tone !== "bad") return null;
  return (
    <div className="banner" role="alert">
      {online ? "Host unreachable, retrying…" : "You're offline — check Tailscale."} Changes made meanwhile arrive when
      it's back.
    </div>
  );
}

/** A newer web app is on the host but something is open: reload when the person is ready. */
export function UpdateBanner() {
  const ready = useUpdate((s) => s.ready);
  if (!ready) return null;
  return (
    <button type="button" className="banner banner-update" onClick={reloadNow}>
      New version — tap to reload
    </button>
  );
}

/** Bottom sheet; closes on backdrop tap or Escape. */
export function Sheet({ title, onClose, children }: { title: string; onClose: () => void; children: ReactNode }) {
  useEffect(() => {
    const k = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    window.addEventListener("keydown", k);
    return () => window.removeEventListener("keydown", k);
  }, [onClose]);
  return (
    <div className="sheet-wrap" onClick={onClose}>
      <div className="sheet" role="dialog" aria-modal="true" aria-label={title} onClick={(e) => e.stopPropagation()}>
        <div className="sheet-head">
          <h2>{title}</h2>
          <IconButton icon="close" label="Close" onClick={onClose} />
        </div>
        {children}
      </div>
    </div>
  );
}
