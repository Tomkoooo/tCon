// Home screen. First what waits for you, then what is running, then the projects; quiet projects
// are folded away. The numbers come from the host's `dashboard_get` (tcon-core, one
// implementation), so they match the desktop.
import { Icon } from "../components/icons";
import type { Overview, ProjectStats, TaskRef } from "../tasks/overview";
import { Header, Menu } from "./screens";
import { hrefs, type ListKind } from "./route";
import { usePwa } from "./store";
import { Empty, Skeleton } from "./ui";
import { HOST_RUNNER, runnerName } from "../tasks/runnerLogic";

function Tile({ label, value, href }: { label: string; value: React.ReactNode; href: string }) {
  return (
    <a className="dash-tile" href={href}>
      <span className="dash-n">{value}</span>
      <span className="dash-l">{label}</span>
    </a>
  );
}

function Waiting({ ov }: { ov: Overview }) {
  if (!ov.needsYou.length) return <p className="dash-calm">No agent is waiting for you.</p>;
  return (
    <section>
      <h3 className="sect">Needs you</h3>
      <ul className="list">
        {ov.needsYou.map((t) => (
          <li key={t.root + t.taskId}>
            <RefRow t={t} note={t.agent === "failed" ? "Agent failed" : "Waiting for your answer"} warn />
          </li>
        ))}
      </ul>
      <a className="btn wide primary" href={hrefs.needs()}>
        Answer
      </a>
    </section>
  );
}

const isQuiet = (p: ProjectStats) => !p.needsYou && !p.active && !p.queued && !p.attention && !p.toReview && !p.paused;

function ProjectRow({ p }: { p: ProjectStats }) {
  return (
    <a className="row" href={hrefs.board(p.root)}>
      <Icon name="folder" size={18} />
      <span className="grow">
        <strong>{p.name}</strong>
        <span className="meta wrap">
          {p.openTasks} open
          {p.active ? <span className="pill tone-work">{p.active} working</span> : null}
          {p.queued ? <span className="pill">{p.queued} queued</span> : null}
          {p.toReview ? <span className="pill">{p.toReview} to review</span> : null}
          {p.paused ? <span className="pill">paused · {p.pauseReason}</span> : null}
        </span>
      </span>
      {p.needsYou ? (
        <span className="pill warn">
          {p.needsYou} need{p.needsYou === 1 ? "s" : ""} you
        </span>
      ) : null}
    </a>
  );
}

function Projects({ ov }: { ov: Overview }) {
  const busy = ov.projects.filter((p) => !isQuiet(p));
  const quiet = ov.projects.filter(isQuiet);
  const rows = (list: ProjectStats[]) => (
    <ul className="list">
      {list.map((p) => (
        <li key={p.root}>
          <ProjectRow p={p} />
        </li>
      ))}
    </ul>
  );
  return (
    <section>
      <h3 className="sect">Projects</h3>
      {rows(busy)}
      {quiet.length ? (
        <details className="fold">
          <summary>Nothing going on ({quiet.length})</summary>
          {rows(quiet)}
        </details>
      ) : null}
    </section>
  );
}

function Recent({ ov }: { ov: Overview }) {
  if (!ov.recent.length) return null;
  return (
    <details className="fold">
      <summary>Recent activity</summary>
      <ul className="list">
        {ov.recent.map((r) => (
          <li key={`${r.root}${r.taskId}${r.ts}${r.msg}`}>
            <a className="row" href={hrefs.card(r.root, r.taskId)}>
              <span className="grow">
                <span className="meta">
                  <span className="mono">{r.taskId}</span> · {r.project} · {r.at}
                </span>
                <span className="title">{r.msg}</span>
              </span>
            </a>
          </li>
        ))}
      </ul>
    </details>
  );
}

export function Dashboard() {
  const ov = usePwa((s) => s.dashboard);
  const loading = usePwa((s) => s.loading);
  return (
    <>
      <Header title="tCon">
        <Menu />
      </Header>
      <main className="wide">
        {!ov && loading ? <Skeleton /> : null}
        {ov && ov.projects.length === 0 ? (
          <Empty>No projects with a .tcon folder in the host's work folder.</Empty>
        ) : null}
        {ov && ov.projects.length > 0 ? (
          <>
            <Waiting ov={ov} />
            <section className="dash-kpis" aria-label="Key figures">
              <Tile label="working" value={`${ov.wip.active}/${ov.wip.capacity}`} href={hrefs.list("running")} />
              <Tile label="to review" value={ov.review.length} href={hrefs.needs()} />
              <Tile label="stuck or stale" value={ov.attention.length} href={hrefs.list("attention")} />
            </section>
            {ov.paused.length ? (
              <p className="dash-paused" role="status">
                Queue paused: {ov.paused.map((p) => `${p.name} (${p.reason})`).join(", ")}
              </p>
            ) : null}
            <Projects ov={ov} />
            <Recent ov={ov} />
          </>
        ) : null}
      </main>
    </>
  );
}

const TITLES: Record<ListKind, string> = { running: "Agents working", attention: "Stuck or stale" };

/** Some card of the dashboard runs on the host: then say where each one runs. */
const useHostSeen = () =>
  usePwa((s) =>
    [...(s.dashboard?.running ?? []), ...(s.dashboard?.needsYou ?? []), ...(s.dashboard?.review ?? [])].some(
      (r) => r.runner === HOST_RUNNER,
    ),
  );

function RefRow({ t, note, warn }: { t: TaskRef; note?: string; warn?: boolean }) {
  const hostSeen = useHostSeen();
  return (
    <a className={`row${warn ? " warn" : ""}`} href={hrefs.card(t.root, t.taskId)}>
      <span className="grow">
        <span className="meta">
          <span className="mono">{t.taskId}</span> · {t.project}
          {hostSeen && t.runner ? ` · ${runnerName(t.runner, "", "")}` : ""}
        </span>
        <span className="title">{t.title}</span>
        {note ? <span className="dim">{note}</span> : null}
      </span>
    </a>
  );
}

/** The cards behind a dashboard figure that has no screen of its own. */
export function DashList({ kind }: { kind: ListKind }) {
  const ov = usePwa((s) => s.dashboard);
  const rows =
    kind === "running"
      ? (ov?.running ?? []).map((t) => ({ t, note: undefined as string | undefined }))
      : (ov?.attention ?? []).map((a) => ({ t: { ...a, status: "", agent: "" } as TaskRef, note: a.reason }));
  return (
    <>
      <Header title={TITLES[kind]} back={hrefs.home}>
        <Menu />
      </Header>
      <main>
        {!ov ? <Skeleton /> : null}
        {ov && rows.length === 0 ? <Empty>Nothing here.</Empty> : null}
        <ul className="list">
          {rows.map(({ t, note }) => (
            <li key={t.root + t.taskId}>
              <RefRow t={t} note={note} />
            </li>
          ))}
        </ul>
      </main>
    </>
  );
}
