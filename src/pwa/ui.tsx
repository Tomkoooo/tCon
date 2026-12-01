import { useEffect, type ReactNode } from "react";
import { Icon, type IconName } from "../components/icons";
import type { Task } from "../tasks/types";
import { agentLabel } from "./board";
import { useHostUi } from "./host";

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

export function AgentBadge({ task }: { task: Task }) {
  const a = agentLabel(task.agent);
  if (!a.label) return null;
  return (
    <span className={`badge tone-${a.tone}${a.busy ? " busy" : ""}`} title={a.title}>
      {a.label}
    </span>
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

export function ConnBanner() {
  const conn = useHostUi((s) => s.conn);
  const online = typeof navigator === "undefined" || navigator.onLine;
  if (conn === "open" || conn === "connecting") return null;
  return (
    <div className="banner" role="alert">
      {online ? "Live updates lost, reconnecting…" : "Host unreachable — check Tailscale"}
    </div>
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
