// Home screen: the cross-project dashboard (T-48 on the desktop). The numbers come from the host's
// `dashboard_get` (tcon-core, one implementation), so they match the desktop. Every figure is a link
// to the cards it counts.
import { Icon } from "../components/icons";
import { fmtHours, WEEKS, type Overview, type TaskRef } from "../tasks/overview";
import { Header, Menu } from "./screens";
import { hrefs, type ListKind } from "./route";
import { usePwa } from "./store";
import { Empty, Skeleton } from "./ui";

type Tone = "bad" | "warn" | "ok";

function Tile({ label, value, href, tone }: { label: string; value: React.ReactNode; href?: string; tone?: Tone }) {
  const cls = `dash-tile${tone ? ` ${tone}` : ""}`;
  const body = (
    <>
      <span className="dash-n">{value}</span>
      <span className="dash-l">{label}</span>
    </>
  );
  return href ? (
    <a className={cls} href={href}>
      {body}
    </a>
  ) : (
    <div className={cls}>{body}</div>
  );
}

function Kpis({ ov }: { ov: Overview }) {
  const stuck = ov.attention.filter((a) => a.kind === "stuck").length;
  const high = ov.attention.some((a) => a.severity === "high");
  const week = ov.throughput[WEEKS - 1] ?? 0;
  return (
    <section className="dash-kpis" aria-label="Key figures">
      <Tile
        label="need you"
        value={ov.needsYou.length}
        href={hrefs.needs()}
        tone={ov.needsYou.length ? "warn" : "ok"}
      />
      <Tile
        label="agents working"
        value={`${ov.wip.active}/${ov.wip.capacity}`}
        href={hrefs.list("running")}
        tone={ov.wip.capacity && ov.wip.active >= ov.wip.capacity ? "warn" : undefined}
      />
      <Tile
        label="need attention"
        value={ov.attention.length}
        href={hrefs.list("attention")}
        tone={high ? "bad" : ov.attention.length ? "warn" : "ok"}
      />
      <Tile label="stuck agents" value={stuck} href={hrefs.list("attention")} tone={stuck ? "bad" : "ok"} />
      <Tile label="open tasks" value={ov.totals.open} />
      <Tile label="done this week" value={week} />
      <Tile label="median cycle" value={fmtHours(ov.cycleHours)} />
    </section>
  );
}

function Projects({ ov }: { ov: Overview }) {
  return (
    <section>
      <h3 className="sect">Projects</h3>
      <div className="dash-projects">
        {ov.projects.map((p) => (
          <article key={p.root} className="dash-proj">
            <a className="dash-proj-head" href={hrefs.board(p.root)}>
              <Icon name="folder" size={18} />
              <strong className="grow">{p.name}</strong>
              {p.paused ? <span className="pill">paused · {p.pauseReason}</span> : null}
              {p.attention > 0 ? <span className="pill warn">{p.attention} attention</span> : null}
            </a>
            <div className="dash-cols">
              {p.columns.map((c) => (
                <a
                  key={c.id}
                  className="dash-col"
                  href={hrefs.board(p.root, c.id)}
                  aria-label={`${c.title}: ${c.count}`}
                >
                  <b>{c.count}</b>
                  <span>{c.title}</span>
                </a>
              ))}
            </div>
            <div className="dash-proj-foot">
              <a href={hrefs.queue(p.root)}>
                {p.active}/{p.maxAgents} agents working{p.queued ? ` · ${p.queued} queued` : ""} · Queue
              </a>
              {p.needsYou > 0 ? (
                <a className="pill warn" href={hrefs.needs(p.root)}>
                  {p.needsYou} need you
                </a>
              ) : null}
            </div>
          </article>
        ))}
      </div>
    </section>
  );
}

function Recent({ ov }: { ov: Overview }) {
  if (!ov.recent.length) return null;
  return (
    <section>
      <h3 className="sect">Recent activity</h3>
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
    </section>
  );
}

export function Dashboard() {
  const ov = usePwa((s) => s.dashboard);
  const loading = usePwa((s) => s.loading);
  return (
    <>
      <Header title="tCon">
        <a className="btn icon-btn" href={hrefs.projects} aria-label="All projects">
          <Icon name="folder" size={20} />
        </a>
        <Menu />
      </Header>
      <main className="wide">
        {!ov && loading ? <Skeleton /> : null}
        {ov && ov.projects.length === 0 ? (
          <Empty>No projects with a .tcon folder in the host's work folder.</Empty>
        ) : null}
        {ov && ov.projects.length > 0 ? (
          <>
            <Kpis ov={ov} />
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

const TITLES: Record<ListKind, string> = { running: "Agents working", attention: "Needs attention" };

function RefRow({ t, note }: { t: TaskRef; note?: string }) {
  return (
    <a className="row" href={hrefs.card(t.root, t.taskId)}>
      <span className="grow">
        <span className="meta">
          <span className="mono">{t.taskId}</span> · {t.project}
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
