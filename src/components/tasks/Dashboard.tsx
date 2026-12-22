// Cross-project dashboard, opened as an editor tab ("dashboard" kind): task KPIs for every
// project the app knows (open or recent) and a severity-sorted list of what needs attention.
// Local only: the data is read straight from each project's .tcon/ by `tasks_dashboard` (tcon-core).
import { useMemo } from "react";
import { PALETTE, useWorkspace } from "../../store/workspace";
import { openBoard } from "../../tasks/actions";
import { reloadDashboard, useDashboardOverview } from "../../tasks/dashboardFeed";
import {
  DEFAULT_THRESHOLDS,
  WEEKS,
  fmtHours,
  type Attention,
  type DashProject,
  type Overview,
  type ProjectStats,
  type Thresholds,
} from "../../tasks/overview";
import { useSetting } from "../settingsKit";
import { Icon } from "../icons";
import "./tasks.css";
import { useMachine } from "../../tasks/machine";
import { HOST_RUNNER, runnerName } from "../../tasks/runnerLogic";
import { thisMachine } from "./runnerLabel";

export const DASH_STALE = "dashboard.staleDays";
export const DASH_REVIEW = "dashboard.reviewDays";
export const DASH_INBOX = "dashboard.inboxDays";

const trim = (p: string) => (p.length > 1 ? p.replace(/\/+$/, "") : p);

export function useThresholds(): Thresholds {
  const [staleDays] = useSetting<number>(DASH_STALE, DEFAULT_THRESHOLDS.staleDays);
  const [reviewDays] = useSetting<number>(DASH_REVIEW, DEFAULT_THRESHOLDS.reviewDays);
  const [inboxDays] = useSetting<number>(DASH_INBOX, DEFAULT_THRESHOLDS.inboxDays);
  return useMemo(() => ({ staleDays, reviewDays, inboxDays }), [staleDays, reviewDays, inboxDays]);
}

/** Jump to a task's card: open the project first when it is only in the recent list. */
function jump(root: string, taskId: string | undefined, known: DashProject[]) {
  const ws = useWorkspace.getState();
  let p = Object.values(ws.projects).find((x) => trim(x.rootPath) === trim(root));
  if (!p) {
    const info = known.find((k) => trim(k.root) === trim(root));
    const id = ws.openProject({
      path: root,
      name: info?.name,
      color: PALETTE[ws.order.length % PALETTE.length],
      profileId: null,
      claude: false,
    });
    p = useWorkspace.getState().projects[id];
  }
  if (p) openBoard(p.id, taskId);
}

export function Dashboard() {
  const th = useThresholds();
  const { known, ov, error } = useDashboardOverview(th);
  const reload = () => void reloadDashboard();

  return (
    <div className="dash" tabIndex={-1}>
      <header className="dash-head">
        <Icon name="chart" size={18} />
        <h1>Dashboard</h1>
        <span className="dash-sub">
          {ov ? `${ov.projects.length} project${ov.projects.length === 1 ? "" : "s"} with tasks` : "Loading…"}
        </span>
        <button className="icon-btn dash-refresh" title="Refresh" aria-label="Refresh" onClick={reload}>
          <Icon name="refresh" />
        </button>
      </header>
      {error && <div className="dash-error">Could not read the projects: {error}</div>}
      {ov && ov.projects.length === 0 && !error && (
        <div className="dash-empty">
          No project has a task board yet. Open a project and add a task; it shows up here.
        </div>
      )}
      {ov && ov.projects.length > 0 && (
        <>
          <Kpis ov={ov} />
          <Attentions rows={ov.attention} th={th} onOpen={(r) => jump(r.root, r.taskId, known)} />
          <Backlog rows={ov.old ?? []} onOpen={(r) => jump(r.root, r.taskId, known)} />
          <Projects rows={ov.projects} onOpen={(p) => jump(p.root, undefined, known)} />
        </>
      )}
    </div>
  );
}

function Tile({
  label,
  value,
  hint,
  tone,
}: {
  label: string;
  value: React.ReactNode;
  hint?: string;
  tone?: "bad" | "warn" | "ok";
}) {
  return (
    <div className={`dash-tile${tone ? ` ${tone}` : ""}`} title={hint}>
      <div className="dash-tile-value">{value}</div>
      <div className="dash-tile-label">{label}</div>
    </div>
  );
}

function Kpis({ ov }: { ov: Overview }) {
  const high = ov.attention.filter((a) => a.severity === "high").length;
  const stuck = ov.attention.filter((a) => a.kind === "stuck").length;
  const week = ov.throughput[WEEKS - 1];
  const max = Math.max(1, ...ov.throughput);
  return (
    <section className="dash-kpis" aria-label="Key figures">
      <Tile label="Open tasks" value={ov.totals.open} hint="Everything that is not Done" />
      <Tile
        label="Need attention"
        value={ov.attention.length}
        tone={high ? "bad" : ov.attention.length ? "warn" : "ok"}
        hint={`${high} urgent`}
      />
      <Tile
        label="Stuck agents"
        value={stuck}
        tone={stuck ? "bad" : "ok"}
        hint="Blocked, failed, limited or interrupted"
      />
      <Tile label="In review" value={ov.totals.review} />
      <Tile
        label="Agents working"
        value={`${ov.wip.active}/${ov.wip.capacity}`}
        hint="Working now / sum of 'agents at a time' of every board"
        tone={ov.wip.capacity && ov.wip.active >= ov.wip.capacity ? "warn" : undefined}
      />
      <Tile label="Median cycle time" value={fmtHours(ov.cycleHours)} hint="Created → ready for review, last 8 weeks" />
      <div className="dash-tile dash-spark" title={`Tasks that reached Review or Done per week (last ${WEEKS} weeks)`}>
        <div className="dash-tile-value">
          {week}
          <span className="dash-tile-unit"> this week</span>
        </div>
        <div className="dash-bars" role="img" aria-label={`Throughput per week: ${ov.throughput.join(", ")}`}>
          {ov.throughput.map((n, i) => (
            <span
              key={i}
              className={`dash-bar${i === WEEKS - 1 ? " cur" : ""}`}
              style={{ height: `${Math.max(6, (n / max) * 100)}%` }}
              title={`${n}`}
            />
          ))}
        </div>
        <div className="dash-tile-label">Throughput per week</div>
      </div>
      {ov.paused.length > 0 && (
        <div className="dash-paused" role="status">
          <Icon name="pause" size={14} />
          <span>Queue paused: {ov.paused.map((p) => `${p.name} (${p.reason})`).join(", ")}</span>
        </div>
      )}
    </section>
  );
}

/** Where an attention row's agent runs, on boards connected to a host. */
function RowRunner({ row }: { row: Attention }) {
  const machines = useMachine((s) => s.byRoot);
  const connected = row.runner === HOST_RUNNER || machines[row.root]?.synced;
  if (!row.runner || !connected) return null;
  const me = Object.values(machines)[0]?.id ?? "";
  return <span className="tk-runner">{runnerName(row.runner, me, thisMachine())}</span>;
}

function Attentions({ rows, th, onOpen }: { rows: Attention[]; th: Thresholds; onOpen(r: Attention): void }) {
  return (
    <section className="dash-section">
      <h2>
        Needs attention <span className="dash-count">{rows.length}</span>
      </h2>
      {rows.length === 0 ? (
        <div className="dash-ok">
          Nothing is stuck. Stale after {th.staleDays} d, review after {th.reviewDays} d, inbox after {th.inboxDays} d
          (Settings → Dashboard).
        </div>
      ) : (
        <ul className="dash-list">
          {rows.map((r) => (
            <li key={`${r.root}:${r.taskId}`}>
              <button className={`dash-row sev-${r.severity}`} onClick={() => onOpen(r)} title="Open this card">
                <span className="dash-sev" aria-label={r.severity} />
                <span className="dash-row-id">{r.taskId}</span>
                <span className="dash-row-title">{r.title}</span>
                <RowRunner row={r} />
                <span className="dash-row-reason">{r.reason}</span>
                <span className="dash-row-proj">{r.project}</span>
              </button>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}

/** Old review and inbox cards: listed, but folded away and not counted as attention. */
function Backlog({ rows, onOpen }: { rows: Attention[]; onOpen(r: Attention): void }) {
  if (!rows.length) return null;
  return (
    <details className="dash-section">
      <summary>
        Waiting a long time <span className="dash-count">{rows.length}</span>
      </summary>
      <ul className="dash-list">
        {rows.map((r) => (
          <li key={`${r.root}:${r.taskId}`}>
            <button className={`dash-row sev-${r.severity}`} onClick={() => onOpen(r)} title="Open this card">
              <span className="dash-sev" aria-label={r.severity} />
              <span className="dash-row-id">{r.taskId}</span>
              <span className="dash-row-title">{r.title}</span>
              <span className="dash-row-reason">{r.reason}</span>
              <span className="dash-row-proj">{r.project}</span>
            </button>
          </li>
        ))}
      </ul>
    </details>
  );
}

function Projects({ rows, onOpen }: { rows: ProjectStats[]; onOpen(p: ProjectStats): void }) {
  return (
    <section className="dash-section">
      <h2>Projects</h2>
      <div className="dash-projects">
        {rows.map((p) => {
          const max = Math.max(1, ...p.columns.map((c) => c.count));
          return (
            <button key={p.root} className="dash-proj" onClick={() => onOpen(p)} title={p.root}>
              <div className="dash-proj-head">
                <span className="dash-dot" style={{ background: p.color ?? "var(--fg-dim)" }} />
                <span className="dash-proj-name">{p.name}</span>
                {p.attention > 0 && <span className="dash-badge warn">{p.attention} need attention</span>}
                {p.pauseReason && <span className="dash-badge">paused · {p.pauseReason}</span>}
                {!p.open && <span className="dash-badge dim">closed</span>}
              </div>
              <div className="dash-cols">
                {p.columns.map((c) => (
                  <div key={c.id} className="dash-col" title={`${c.title}: ${c.count}`}>
                    <span className="dash-col-n">{c.count}</span>
                    <span className="dash-col-bar">
                      <span className={`dash-col-fill tk-st-${c.id}`} style={{ height: `${(c.count / max) * 100}%` }} />
                    </span>
                    <span className="dash-col-label">{c.title}</span>
                  </div>
                ))}
              </div>
              <div className="dash-proj-foot">
                {p.active}/{p.maxAgents} agents working{p.queued ? ` · ${p.queued} queued` : ""} · {p.openTasks} open of{" "}
                {p.total}
              </div>
            </button>
          );
        })}
      </div>
    </section>
  );
}
