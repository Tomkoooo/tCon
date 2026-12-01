import { useEffect, useMemo, useRef, useState } from "react";
import { Icon } from "../components/icons";
import { tasksApi } from "../tasks/api";
import type { BoardState, Task } from "../tasks/types";
import { PRIORITIES } from "../tasks/types";
import {
  blockedQuestion,
  canResume,
  canStart,
  canStop,
  columnCounts,
  groupBoard,
  lastLines,
  moveTargets,
  needsYou,
  needsYouCount,
  sectionText,
  tmuxSession,
} from "./board";
import { errText, forgetToken, useHostUi } from "./host";
import { hostApi } from "./hostApi";
import { Markdown } from "./Markdown";
import { hrefs } from "./route";
import { usePwa } from "./store";
import { startActionLabel } from "../tasks/agentStatus";
import { AgentBadge, Empty, IconButton, PriorityDot, Sheet, Skeleton } from "./ui";

const toast = (e: unknown) => useHostUi.getState().toast(errText(e));
const rootName = (root: string) => root.split("/").filter(Boolean).pop() ?? root;

export function Header({ title, back, children }: { title: string; back?: string; children?: React.ReactNode }) {
  return (
    <header className="top">
      {back ? (
        <a className="btn icon-btn" href={back} aria-label="Back">
          <Icon name="arrowLeft" size={20} />
        </a>
      ) : null}
      <h1>{title}</h1>
      <div className="top-actions">{children}</div>
    </header>
  );
}

export function Menu() {
  const [open, setOpen] = useState(false);
  return (
    <>
      <IconButton icon="more" label="Menu" onClick={() => setOpen(true)} />
      {open && (
        <Sheet title="Menu" onClose={() => setOpen(false)}>
          <button
            type="button"
            className="btn wide"
            onClick={() => {
              void usePwa.getState().loadAll();
              setOpen(false);
            }}
          >
            Refresh all
          </button>
          <a className="btn wide" href={hrefs.settings} onClick={() => setOpen(false)}>
            Settings
          </a>
          <button
            type="button"
            className="btn wide danger"
            onClick={() => {
              forgetToken();
              location.reload();
            }}
          >
            Forget this device
          </button>
        </Sheet>
      )}
    </>
  );
}

// ---------- Projects ----------
export function Projects() {
  const { projects, boards, loading } = usePwa();
  const all = Object.values(boards).flatMap((b) => b.tasks);
  const need = needsYouCount(all);
  return (
    <>
      <Header title="tCon">
        <Menu />
      </Header>
      <main>
        <a className={`need-link${need ? " has" : ""}`} href={hrefs.needs}>
          <Icon name="dot" size={14} /> Needs you <b>{need}</b>
        </a>
        {loading && !projects ? <Skeleton /> : null}
        {projects && projects.length === 0 ? (
          <Empty>No projects with a .tcon folder in the host's work folder.</Empty>
        ) : null}
        <ul className="list">
          {projects?.map((p) => {
            const b = boards[p.root];
            return (
              <li key={p.root}>
                <a className="row" href={hrefs.board(p.root)}>
                  <Icon name="folder" size={20} />
                  <span className="grow">
                    <strong>{p.name}</strong>
                    {b ? <ProjectCounts b={b} /> : <span className="dim">Loading…</span>}
                  </span>
                  {b && needsYouCount(b.tasks) > 0 ? <span className="pill warn">{needsYouCount(b.tasks)}</span> : null}
                </a>
              </li>
            );
          })}
        </ul>
      </main>
    </>
  );
}

function ProjectCounts({ b }: { b: BoardState }) {
  const c = columnCounts(b);
  return (
    <span className="counts">
      {b.board.columns.map((col) => (
        <span key={col.id}>
          {c[col.id] ?? 0} {col.title}
        </span>
      ))}
    </span>
  );
}

// ---------- Board ----------
export function Board({ root }: { root: string }) {
  const state = usePwa((s) => s.boards[root]);
  const loading = usePwa((s) => s.loading);
  const [col, setCol] = useState("in-progress");
  const [adding, setAdding] = useState(false);
  const lanes = useMemo(() => (state ? groupBoard(state) : []), [state]);
  const idx = Math.max(
    0,
    lanes.findIndex((l) => l.id === col),
  );
  const lane = lanes[idx];
  const touch = useRef<{ x: number; y: number } | null>(null);

  const go = (d: number) => {
    const n = lanes[idx + d];
    if (n) setCol(n.id);
  };

  return (
    <>
      <Header title={rootName(root)} back={hrefs.projects}>
        <Menu />
      </Header>
      {state ? (
        <div className="seg" role="tablist" aria-label="Columns">
          {lanes.map((l) => (
            <button
              key={l.id}
              type="button"
              role="tab"
              aria-selected={l.id === lane?.id}
              className={l.id === lane?.id ? "on" : ""}
              onClick={() => setCol(l.id)}
            >
              {l.short}
              <span className="n">{l.tasks.length}</span>
            </button>
          ))}
        </div>
      ) : null}
      <main
        className="lane"
        onTouchStart={(e) => {
          touch.current = { x: e.touches[0].clientX, y: e.touches[0].clientY };
        }}
        onTouchEnd={(e) => {
          const s = touch.current;
          touch.current = null;
          if (!s) return;
          const dx = e.changedTouches[0].clientX - s.x;
          const dy = e.changedTouches[0].clientY - s.y;
          if (Math.abs(dx) > 60 && Math.abs(dx) > Math.abs(dy) * 1.5) go(dx < 0 ? 1 : -1);
        }}
      >
        {!state && loading ? <Skeleton /> : null}
        {state && lane && lane.tasks.length === 0 ? <Empty>No cards in {lane.title}.</Empty> : null}
        <ul className="list">
          {lane?.tasks.map((t) => (
            <li key={t.id}>
              <TaskRow root={root} task={t} />
            </li>
          ))}
        </ul>
      </main>
      <button type="button" className="fab" aria-label="Add card" onClick={() => setAdding(true)}>
        <Icon name="plus" size={26} />
      </button>
      {adding && <QuickAdd root={root} column={lane?.id ?? "inbox"} onClose={() => setAdding(false)} />}
    </>
  );
}

function TaskRow({ root, task }: { root: string; task: Task }) {
  return (
    <a className="row card" href={hrefs.card(root, task.id)}>
      <span className="grow">
        <span className="meta">
          <span className="mono">{task.id}</span> <PriorityDot priority={task.priority} />
        </span>
        <strong className="title">{task.title}</strong>
        {task.labels.length ? (
          <span className="labels">
            {task.labels.map((l) => (
              <span key={l} className="label">
                {l}
              </span>
            ))}
          </span>
        ) : null}
      </span>
      <AgentBadge task={task} />
    </a>
  );
}

// ---------- Quick add ----------
function QuickAdd({ root, column, onClose }: { root: string; column: string; onClose: () => void }) {
  const state = usePwa((s) => s.boards[root]);
  const [title, setTitle] = useState("");
  const [desc, setDesc] = useState("");
  const [status, setStatus] = useState(column);
  const [busy, setBusy] = useState(false);
  const ref = useRef<HTMLInputElement>(null);
  useEffect(() => ref.current?.focus(), []);
  const save = async () => {
    if (!title.trim() || busy) return;
    setBusy(true);
    try {
      await tasksApi.create(root, title.trim(), desc, status);
      await usePwa.getState().reload(root);
      onClose();
    } catch (e) {
      toast(e);
      setBusy(false);
    }
  };
  return (
    <Sheet title="New card" onClose={onClose}>
      <form
        className="stack"
        onSubmit={(e) => {
          e.preventDefault();
          void save();
        }}
      >
        <label className="lbl" htmlFor="qa-title">
          Title
        </label>
        <input id="qa-title" ref={ref} value={title} onChange={(e) => setTitle(e.target.value)} enterKeyHint="next" />
        <label className="lbl" htmlFor="qa-desc">
          Description
        </label>
        <textarea id="qa-desc" rows={4} value={desc} onChange={(e) => setDesc(e.target.value)} />
        <label className="lbl" htmlFor="qa-status">
          Column
        </label>
        <select id="qa-status" value={status} onChange={(e) => setStatus(e.target.value)}>
          {state?.board.columns.map((c) => (
            <option key={c.id} value={c.id}>
              {c.title}
            </option>
          ))}
        </select>
        <button type="submit" className="btn primary wide" disabled={!title.trim() || busy}>
          {busy ? "Adding…" : "Add card"}
        </button>
      </form>
    </Sheet>
  );
}

// ---------- Card detail ----------
export function Card({ root, id }: { root: string; id: string }) {
  const state = usePwa((s) => s.boards[root]);
  const loading = usePwa((s) => s.loading);
  const task = state?.tasks.find((t) => t.id === id);
  const [edit, setEdit] = useState(false);
  const [moving, setMoving] = useState(false);
  const [busy, setBusy] = useState(false);

  const act = async (fn: () => Promise<unknown>) => {
    if (busy) return;
    setBusy(true);
    try {
      await fn();
      await usePwa.getState().reload(root);
    } catch (e) {
      toast(e);
    } finally {
      setBusy(false);
    }
  };

  if (!task) {
    return (
      <>
        <Header title={id} back={hrefs.board(root)} />
        <main>{!state && loading ? <Skeleton /> : <Empty>Card not found.</Empty>}</main>
      </>
    );
  }
  const session = tmuxSession(task.paneId);
  const active = canStop(task);
  return (
    <>
      <Header title={task.id} back={hrefs.board(root)}>
        <Menu />
      </Header>
      <main className="detail">
        <h2 className="detail-title">{task.title}</h2>
        <div className="meta-row">
          <span className="pill">{state?.board.columns.find((c) => c.id === task.status)?.title ?? task.status}</span>
          <PriorityDot priority={task.priority} />
          <AgentBadge task={task} />
          {task.branch ? <span className="mono dim">{task.branch}</span> : null}
        </div>
        {task.labels.length ? (
          <span className="labels">
            {task.labels.map((l) => (
              <span key={l} className="label">
                {l}
              </span>
            ))}
          </span>
        ) : null}

        <div className="actions">
          {canStart(task) ? (
            <button
              type="button"
              className="btn primary"
              disabled={busy}
              onClick={() => void act(() => hostApi.start(root, id, "work"))}
            >
              <Icon name="play" size={16} /> {canResume(task) ? "Start new agent" : startActionLabel(task.agent)}
            </button>
          ) : null}
          {canStart(task) && task.status !== "in-progress" ? (
            <button
              type="button"
              className="btn"
              disabled={busy}
              onClick={() => void act(() => hostApi.start(root, id, "plan"))}
            >
              Plan
            </button>
          ) : null}
          {canResume(task) ? (
            <button
              type="button"
              className="btn"
              disabled={busy}
              onClick={() => void act(() => hostApi.resume(root, id))}
            >
              Resume agent
            </button>
          ) : null}
          {active ? (
            <button
              type="button"
              className="btn danger"
              disabled={busy}
              onClick={() => void act(() => hostApi.stop(root, id))}
            >
              <Icon name="stop" size={16} /> Stop agent
            </button>
          ) : null}
          <button type="button" className="btn" onClick={() => setMoving(true)}>
            Move to…
          </button>
          <button type="button" className="btn" onClick={() => setEdit(true)}>
            Edit
          </button>
        </div>

        {active ? <LiveTail root={root} id={id} session={session} /> : null}

        {task.description.trim() ? (
          <section>
            <h3>Description</h3>
            <Markdown text={task.description} />
          </section>
        ) : null}
        {(["Plan", "Progress log", "Verification"] as const).map((name) => {
          const t = sectionText(task.sections, name);
          return t ? (
            <section key={name}>
              <h3>{name}</h3>
              <Markdown text={t} />
            </section>
          ) : null;
        })}
      </main>
      {moving && state && (
        <Sheet title="Move to…" onClose={() => setMoving(false)}>
          {moveTargets(state, task).map((c) => (
            <button
              key={c.id}
              type="button"
              className="btn wide"
              onClick={() => {
                setMoving(false);
                void act(() => tasksApi.move(root, id, c.id, state.tasks.filter((t) => t.status === c.id).length));
              }}
            >
              {c.title}
            </button>
          ))}
        </Sheet>
      )}
      {edit && <EditSheet root={root} task={task} onClose={() => setEdit(false)} />}
    </>
  );
}

function EditSheet({ root, task, onClose }: { root: string; task: Task; onClose: () => void }) {
  const [title, setTitle] = useState(task.title);
  const [desc, setDesc] = useState(task.description);
  const [prio, setPrio] = useState(task.priority);
  const [busy, setBusy] = useState(false);
  const save = async () => {
    setBusy(true);
    try {
      await tasksApi.update(root, task.id, { title: title.trim() || task.title, description: desc, priority: prio });
      await usePwa.getState().reload(root);
      onClose();
    } catch (e) {
      toast(e);
      setBusy(false);
    }
  };
  return (
    <Sheet title={`Edit ${task.id}`} onClose={onClose}>
      <form
        className="stack"
        onSubmit={(e) => {
          e.preventDefault();
          void save();
        }}
      >
        <label className="lbl" htmlFor="ed-title">
          Title
        </label>
        <input id="ed-title" value={title} onChange={(e) => setTitle(e.target.value)} />
        <label className="lbl" htmlFor="ed-desc">
          Description
        </label>
        <textarea id="ed-desc" rows={6} value={desc} onChange={(e) => setDesc(e.target.value)} />
        <label className="lbl" htmlFor="ed-prio">
          Priority
        </label>
        <select id="ed-prio" value={prio} onChange={(e) => setPrio(e.target.value)}>
          {PRIORITIES.map((p) => (
            <option key={p.id} value={p.id}>
              {p.label}
            </option>
          ))}
        </select>
        <button type="submit" className="btn primary wide" disabled={busy}>
          {busy ? "Saving…" : "Save"}
        </button>
      </form>
    </Sheet>
  );
}

/** Last terminal lines of a running agent, refreshed every 3 s while the card is open. */
function LiveTail({ root, id, session, lines = 14 }: { root: string; id: string; session: string; lines?: number }) {
  const text = useTail(root, id);
  return (
    <section>
      <h3>Live</h3>
      <pre className="tail" aria-live="off">
        {lastLines(text, lines).join("\n") || "No output yet."}
      </pre>
      {session ? (
        <a
          className="btn wide"
          href={`/term/?arg=${encodeURIComponent(session)}`}
          target="_blank"
          rel="noopener noreferrer"
        >
          <Icon name="terminal" size={16} /> Open terminal
        </a>
      ) : null}
    </section>
  );
}

function useTail(root: string, id: string, ms = 3000): string {
  const [text, setText] = useState("");
  useEffect(() => {
    let live = true;
    const pull = () =>
      hostApi.tail(root, id, 60).then(
        (r) => live && setText(r.text),
        () => undefined,
      );
    void pull();
    const h = setInterval(() => {
      if (!document.hidden) void pull();
    }, ms);
    return () => {
      live = false;
      clearInterval(h);
    };
  }, [root, id, ms]);
  return text;
}

// ---------- Needs you ----------
export function Needs() {
  const { boards, projects, loading } = usePwa();
  const groups = (projects ?? []).map((p) => ({
    p,
    n: boards[p.root] ? needsYou(boards[p.root].tasks) : { blocked: [], review: [] },
  }));
  const blocked = groups.flatMap(({ p, n }) => n.blocked.map((t) => ({ root: p.root, t })));
  const review = groups.flatMap(({ p, n }) => n.review.map((t) => ({ root: p.root, t })));
  return (
    <>
      <Header title="Needs you" back={hrefs.projects}>
        <Menu />
      </Header>
      <main>
        {loading && !projects ? <Skeleton /> : null}
        {!loading && blocked.length + review.length === 0 ? <Empty>Nothing waits for you.</Empty> : null}
        {blocked.map(({ root, t }) => (
          <BlockedCard key={root + t.id} root={root} task={t} />
        ))}
        {review.length ? <h3 className="sect">In review</h3> : null}
        <ul className="list">
          {review.map(({ root, t }) => (
            <li key={root + t.id}>
              <TaskRow root={root} task={t} />
            </li>
          ))}
        </ul>
      </main>
    </>
  );
}

function BlockedCard({ root, task }: { root: string; task: Task }) {
  const text = useTail(root, task.id, 5000);
  const q = blockedQuestion(task.sections);
  const session = tmuxSession(task.paneId);
  return (
    <article className="blocked">
      <a href={hrefs.card(root, task.id)} className="row-plain">
        <span className="meta">
          <span className="mono">{task.id}</span> · {rootName(root)}
        </span>
        <strong className="title">{task.title}</strong>
      </a>
      {q ? <p className="question">{q}</p> : null}
      <pre className="tail">{lastLines(text, 8).join("\n") || "No output."}</pre>
      {session ? (
        <a
          className="btn wide"
          href={`/term/?arg=${encodeURIComponent(session)}`}
          target="_blank"
          rel="noopener noreferrer"
        >
          <Icon name="terminal" size={16} /> Open terminal
        </a>
      ) : null}
    </article>
  );
}
