import { useEffect, useState, useSyncExternalStore } from "react";
import { Approval } from "./Approval";
import { Pair } from "./Pair";
import { TerminalView } from "./TerminalView";
import { ATTENTION_LABEL, agentWord, attentionRank, canStart, canStop, isActiveAgent, logLines, priorityRank, projectName, section } from "./logic";
import { askNotifications, connect, createTask, hasScope, needsYou, projectsWithBoards, refreshAll, unpair, updateTask, usePwa, getClient } from "./store";

// ───────── hash router: #/ , #/p/<root> , #/t/<root>/<id> , #/term/<pane> ─────────

function useHash(): string {
  return useSyncExternalStore(
    (cb) => {
      addEventListener("hashchange", cb);
      return () => removeEventListener("hashchange", cb);
    },
    () => location.hash.slice(1) || "/",
  );
}
const go = (h: string) => {
  location.hash = h;
};
const enc = encodeURIComponent;

export function App() {
  const paired = usePwa((s) => s.paired);
  const hash = useHash();

  useEffect(() => {
    if (paired) connect(paired);
    const wake = () => document.visibilityState === "visible" && getClient()?.nudge();
    document.addEventListener("visibilitychange", wake);
    addEventListener("online", wake);
    return () => {
      document.removeEventListener("visibilitychange", wake);
      removeEventListener("online", wake);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [paired?.deviceId]);

  if (!paired) return <Pair />;
  const [, kind, a, b] = hash.split("/").map(decodeURIComponent);
  return (
    <>
      <Header back={kind ? (kind === "t" ? `/p/${enc(a)}` : "/") : null} />
      {kind === "p" ? <Board root={a} /> : kind === "t" ? <TaskView root={a} id={b} /> : kind === "term" ? <TerminalPage pane={a} /> : <Home />}
    </>
  );
}

function Header({ back }: { back: string | null }) {
  const link = usePwa((s) => s.link);
  const info = usePwa((s) => s.info);
  return (
    <header className="bar">
      {back ? <button className="icon-btn" onClick={() => go(back)} aria-label="Back">‹</button> : <span className="brand">tCon</span>}
      <span className={`dot ${link}`} role="status" aria-label={`Connection: ${link}`} />
      <span className="grow">{link === "online" ? info?.name ?? "" : link === "unauthorized" ? "Not authorized" : link === "connecting" ? "Connecting…" : "Offline"}</span>
      <button className="icon-btn" onClick={() => void refreshAll()} aria-label="Refresh">⟳</button>
    </header>
  );
}

// ───────── home: needs you, agents, projects ─────────

function Home() {
  const s = usePwa();
  const need = needsYou(s).sort((x, y) => attentionRank(x.why) - attentionRank(y.why));
  const projects = projectsWithBoards(s);
  const agents = projects.flatMap((root) => s.boards[root].tasks.filter((t) => isActiveAgent(t, s.live[t.paneId])).map((task) => ({ root, task })));
  const [perm, setPerm] = useState(() => ("Notification" in window ? Notification.permission : "unsupported"));

  return (
    <main className="screen-pad">
      {s.link === "unauthorized" && (
        <section className="card" role="alert">
          <p><b>This device was revoked or has expired.</b></p>
          <button className="btn" onClick={() => void unpair()}>Pair again</button>
        </section>
      )}
      {s.error && <p className="error">{s.error}</p>}

      <h2>Needs you {need.length > 0 && <span className="badge">{need.length}</span>}</h2>
      {need.length === 0 ? <p className="hint">Nothing is waiting for you.</p> : null}
      <ul className="list">
        {need.map(({ root, task, why }) => (
          <li key={`${root}::${task.id}`} className="card">
            <button className="row-btn" onClick={() => go(`/t/${enc(root)}/${enc(task.id)}`)}>
              <span className={`chip ${why}`}>{ATTENTION_LABEL[why]}</span>
              <b>{task.id}</b> {task.title}
              <small>{projectName(root)}</small>
            </button>
          </li>
        ))}
      </ul>

      <h2>Agents</h2>
      {agents.length === 0 && <p className="hint">No agent is running.</p>}
      <ul className="list">
        {agents.map(({ root, task }) => (
          <li key={`${root}::${task.id}`}>
            <button className="row-btn" onClick={() => go(`/t/${enc(root)}/${enc(task.id)}`)}>
              <span className={`chip ${agentWord(task, s.live[task.paneId])}`}>{agentWord(task, s.live[task.paneId])}</span>
              <b>{task.id}</b> {task.title}
              <small>{projectName(root)}</small>
            </button>
          </li>
        ))}
      </ul>

      <h2>Projects</h2>
      {s.loading && projects.length === 0 && <p className="hint">Loading…</p>}
      {!s.loading && projects.length === 0 && s.link === "online" && <p className="hint">No project with a task board is shared by this host.</p>}
      <ul className="list">
        {projects.map((root) => {
          const b = s.boards[root];
          const open = b.tasks.filter((t) => t.status !== "done").length;
          return (
            <li key={root}>
              <button className="row-btn" onClick={() => go(`/p/${enc(root)}`)}>
                <b>{projectName(root)}</b>
                <small>{open} open · {b.tasks.length} total</small>
              </button>
            </li>
          );
        })}
      </ul>

      <footer className="foot">
        {perm === "default" && <button className="btn" onClick={async () => setPerm(await askNotifications())}>Alert me when an agent needs me</button>}
        <p className="hint">Alerts work while this app is open. Push when closed needs a push service (not built yet).</p>
        <button className="btn danger" onClick={() => confirm("Forget this host on this device?") && void unpair()}>Unpair this device</button>
      </footer>
    </main>
  );
}

// ───────── board: swipeable columns ─────────

function Board({ root }: { root: string }) {
  const board = usePwa((s) => s.boards[root]);
  const live = usePwa((s) => s.live);
  const canWrite = usePwa((s) => !!s.info && hasScope("tasks"));
  const [col, setCol] = useState<string | null>(null);
  const [adding, setAdding] = useState(false);
  if (!board) return <main className="screen-pad"><p className="hint">Loading…</p></main>;
  const cols = board.board.columns;
  const active = col ?? cols.find((c) => c.id === "in-progress")?.id ?? cols[0]?.id;
  const byId = new Map(board.tasks.map((t) => [t.id, t]));
  const ids = board.columns[active] ?? [];

  return (
    <main className="board">
      <h1 className="screen-pad">{projectName(root)}</h1>
      <nav className="tabs" role="tablist">
        {cols.map((c) => (
          <button key={c.id} role="tab" aria-selected={c.id === active} className={c.id === active ? "on" : ""} onClick={() => setCol(c.id)}>
            {c.title} <small>{(board.columns[c.id] ?? []).length}</small>
          </button>
        ))}
      </nav>
      <div className="swipe" onTouchStart={swipeStart} onTouchEnd={(e) => swipeEnd(e, cols.map((c) => c.id), active, setCol)}>
        <ul className="list screen-pad">
          {ids.length === 0 && <li className="hint">Empty.</li>}
          {ids.map((id) => {
            const t = byId.get(id);
            if (!t) return null;
            return (
              <li key={id}>
                <button className="row-btn" onClick={() => go(`/t/${enc(root)}/${enc(id)}`)}>
                  <b>{t.id}</b> {t.title}
                  <small>
                    {t.priority !== "none" && `${t.priority} · `}
                    {agentWord(t, live[t.paneId]) !== "idle" && <span className={`chip ${agentWord(t, live[t.paneId])}`}>{agentWord(t, live[t.paneId])}</span>}
                  </small>
                </button>
              </li>
            );
          })}
        </ul>
      </div>
      {canWrite && (
        <button className="fab" aria-label="Add task" onClick={() => setAdding(true)}>＋</button>
      )}
      {adding && <QuickAdd root={root} onClose={() => setAdding(false)} />}
    </main>
  );
}

let touchX = 0;
function swipeStart(e: React.TouchEvent) {
  touchX = e.touches[0].clientX;
}
function swipeEnd(e: React.TouchEvent, ids: string[], active: string, set: (id: string) => void) {
  const dx = e.changedTouches[0].clientX - touchX;
  if (Math.abs(dx) < 70) return;
  const i = ids.indexOf(active) + (dx < 0 ? 1 : -1);
  if (i >= 0 && i < ids.length) set(ids[i]);
}

function QuickAdd({ root, onClose }: { root: string; onClose: () => void }) {
  const [title, setTitle] = useState("");
  const [desc, setDesc] = useState("");
  const [err, setErr] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  return (
    <div className="sheet" role="dialog" aria-label="New task">
      <form
        onSubmit={async (e) => {
          e.preventDefault();
          if (!title.trim()) return;
          setBusy(true);
          try {
            await createTask(root, title.trim(), desc.trim());
            onClose();
          } catch (x) {
            setErr((x as Error).message);
            setBusy(false);
          }
        }}
      >
        <h2>New task</h2>
        <input autoFocus value={title} onChange={(e) => setTitle(e.target.value)} placeholder="What needs doing?" aria-label="Title" />
        <textarea value={desc} onChange={(e) => setDesc(e.target.value)} rows={4} placeholder="Notes (optional)" aria-label="Description" />
        {err && <p className="error">{err}</p>}
        <div className="row">
          <button type="button" className="btn" onClick={onClose}>Cancel</button>
          <button className="btn primary" disabled={busy || !title.trim()}>Add to Inbox</button>
        </div>
      </form>
    </div>
  );
}

// ───────── task detail ─────────

function TaskView({ root, id }: { root: string; id: string }) {
  const board = usePwa((s) => s.boards[root]);
  const live = usePwa((s) => s.live);
  const canWrite = usePwa((s) => !!s.info && hasScope("tasks"));
  const canTerm = usePwa((s) => !!s.info && hasScope("terminal"));
  const [err, setErr] = useState<string | null>(null);
  const t = board?.tasks.find((x) => x.id === id);
  if (!board || !t) return <main className="screen-pad"><p className="hint">{board ? "Task not found." : "Loading…"}</p></main>;
  const status = live[t.paneId];
  const blocked = (t.agent === "blocked" || status?.state === "blocked") && !!t.paneId;

  const act = async (patch: Parameters<typeof updateTask>[2]) => {
    setErr(null);
    try {
      await updateTask(root, id, patch);
    } catch (e) {
      setErr((e as Error).message);
    }
  };
  const plan = section(t.sections, "Plan");
  const verification = section(t.sections, "Verification");

  return (
    <main className="screen-pad">
      <h1><small>{t.id}</small> {t.title}</h1>
      <p className="meta">
        <span className="chip">{board.board.columns.find((c) => c.id === t.status)?.title ?? t.status}</span>
        {t.priority !== "none" && <span className="chip">{t.priority}</span>}
        <span className={`chip ${agentWord(t, status)}`}>{agentWord(t, status)}</span>
        {t.labels.map((l) => <span key={l} className="chip">{l}</span>)}
      </p>

      {blocked && (
        <section className="card attention">
          <h2>Waiting for your answer</h2>
          <Approval pane={t.paneId} />
        </section>
      )}

      {canWrite ? (
        <section className="actions" aria-label="Actions">
          {canStart(t) && <button className="btn primary" onClick={() => act({ agent: "queued", status: t.status === "inbox" ? "todo" : t.status })}>Start (queue)</button>}
          {canStop(t) && <button className="btn" onClick={() => act({ agent: "idle" })}>Remove from queue</button>}
          <label className="select">
            Move to
            <select value={t.status} onChange={(e) => void act({ status: e.target.value })}>
              {board.board.columns.map((c) => <option key={c.id} value={c.id}>{c.title}</option>)}
            </select>
          </label>
          <label className="select">
            Priority
            <select value={t.priority} onChange={(e) => void act({ priority: e.target.value })}>
              {["urgent", "high", "medium", "low", "none"].sort((a, b) => priorityRank(a) - priorityRank(b)).map((p) => <option key={p}>{p}</option>)}
            </select>
          </label>
        </section>
      ) : (
        <p className="hint">This device is paired view-only.</p>
      )}
      {err && <p className="error">{err}</p>}

      {t.paneId && canTerm && <button className="btn wide" onClick={() => go(`/term/${enc(t.paneId)}`)}>Open terminal</button>}

      {t.description.trim() && <Block title="Description" text={t.description.trim()} />}
      {plan && <Block title="Plan" text={plan} />}
      <h2>Progress</h2>
      <ul className="log">
        {logLines(t.sections).slice(0, 40).map((l, i) => <li key={i}><time>{l.time}</time> {l.msg}</li>)}
        {logLines(t.sections).length === 0 && <li className="hint">No entries yet.</li>}
      </ul>
      {verification && <Block title="Verification" text={verification} />}
    </main>
  );
}

function Block({ title, text }: { title: string; text: string }) {
  return (
    <section>
      <h2>{title}</h2>
      <pre className="text">{text}</pre>
    </section>
  );
}

function TerminalPage({ pane }: { pane: string }) {
  return (
    <main className="term-page">
      <TerminalView pane={pane} />
    </main>
  );
}

