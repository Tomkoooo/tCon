import { useEffect, useMemo, useRef, useState } from "react";
import { reviewStage } from "../tasks/reviewSelect.ts";
import { Icon } from "../components/icons";
import type { BoardState, Task } from "../tasks/types";
import { PRIORITIES } from "../tasks/types";
import {
  agentSince,
  blockedQuestion,
  canResume,
  canStart,
  canStop,
  columnCounts,
  elapsed,
  extraKey,
  groupBoard,
  isPending,
  lastLines,
  moveTargets,
  needsYou,
  needsYouCount,
  sectionText,
  tmuxSession,
} from "./board";
import { forgetToken } from "./host";
import { hostApi } from "./hostApi";
import { Markdown } from "./Markdown";
import { QuickReply } from "./QuickReply";
import { hrefs } from "./route";
import { prefetchTail, tailKey, usePwa } from "./store";
import { startActionLabel } from "../tasks/agentStatus";
import { NotifySettings } from "./NotifySettings";
import { AnswerBar } from "./Answer";
import { AgentBadge, ConnDot, Empty, IconButton, PriorityDot, Sheet, Skeleton } from "./ui";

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
      <ConnDot />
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
          <NotifySettings />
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
const codeProblem = (c: { state: string; reason: string }) =>
  c.state === "fetch-failed" || c.state === "not-git" || (c.state === "skipped" && c.reason !== "busy");

export function Projects() {
  const { projects, boards, loading } = usePwa();
  return (
    <>
      <Header title="Projects">
        <Menu />
      </Header>
      <main>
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
                    {p.remote ? (
                      <span className="meta wrap">
                        <span className="mono">{p.remote}</span>
                        <span>{p.checkout === "none" ? "cloned when an agent starts" : "cloned on the host"}</span>
                      </span>
                    ) : null}
                    {p.code && codeProblem(p.code) ? <span className="meta wrap">⚠ {p.code.message}</span> : null}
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
export function Board({ root, col: initialCol }: { root: string; col?: string }) {
  const state = usePwa((s) => s.boards[root]);
  const loading = usePwa((s) => s.loading);
  const [col, setCol] = useState(initialCol ?? "in-progress");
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
      <Header title={rootName(root)} back={hrefs.home}>
        <a className="btn icon-btn" href={hrefs.queue(root)} aria-label="Run queue" title="Run queue">
          <Icon name="queue" size={20} />
        </a>
        <a className="btn icon-btn" href={hrefs.terms(root)} aria-label="Terminals" title="Terminals">
          <Icon name="terminal" size={20} />
        </a>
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
  const state = usePwa((s) => s.boards[root]);
  const stage = state ? reviewStage(state, task) : "";
  if (isPending(task)) {
    // created on this device, the host hasn't answered yet
    return (
      <div className="row card pending" aria-busy="true">
        <span className="grow">
          <span className="meta">Saving…</span>
          <strong className="title">{task.title}</strong>
        </span>
      </div>
    );
  }
  const warm = canStop(task) ? () => prefetchTail(root, task.id) : undefined;
  return (
    <a className="row card" href={hrefs.card(root, task.id)} onPointerDown={warm} onMouseEnter={warm}>
      <span className="grow">
        <span className="meta">
          <span className="mono">{task.id}</span> <PriorityDot priority={task.priority} />
        </span>
        <strong className="title">{task.title}</strong>
        {stage ? <span className="meta">{stage}</span> : null}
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
      <AgentBadge root={root} task={task} />
    </a>
  );
}

// ---------- Quick add ----------
function QuickAdd({ root, column, onClose }: { root: string; column: string; onClose: () => void }) {
  const state = usePwa((s) => s.boards[root]);
  const [title, setTitle] = useState("");
  const [desc, setDesc] = useState("");
  const [status, setStatus] = useState(column);
  const ref = useRef<HTMLInputElement>(null);
  useEffect(() => ref.current?.focus(), []);
  const save = () => {
    if (!title.trim()) return;
    // the card shows up right away; the store rolls it back with a toast if the host refuses
    void usePwa.getState().add(root, title.trim(), desc, status);
    onClose();
  };
  return (
    <Sheet title="New card" onClose={onClose}>
      <form
        className="stack"
        onSubmit={(e) => {
          e.preventDefault();
          save();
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
        <button type="submit" className="btn primary wide" disabled={!title.trim()}>
          Add card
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

  /** Show the agent's new state at once (`agent`), then ask the host; rolled back on error. */
  const act = async (agent: string, fn: () => Promise<unknown>) => {
    if (busy) return;
    setBusy(true);
    try {
      await usePwa.getState().edit(root, id, { agent }, fn);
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
          <AgentBadge root={root} task={task} />
          {task.branch ? <span className="mono dim">{task.branch}</span> : null}
        </div>
        {state && reviewStage(state, task) ? <p className="dim">{reviewStage(state, task)}</p> : null}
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
              onClick={() => void act("running", () => hostApi.start(root, id, "work"))}
            >
              <Icon name="play" size={16} /> {canResume(task) ? "Start new agent" : startActionLabel(task.agent)}
            </button>
          ) : null}
          {canStart(task) && task.status !== "in-progress" ? (
            <button
              type="button"
              className="btn"
              disabled={busy}
              onClick={() => void act("planning", () => hostApi.start(root, id, "plan"))}
            >
              Plan
            </button>
          ) : null}
          {canResume(task) ? (
            <button
              type="button"
              className="btn"
              disabled={busy}
              onClick={() => void act("running", () => hostApi.resume(root, id))}
            >
              Resume agent
            </button>
          ) : null}
          {active ? (
            <button
              type="button"
              className="btn danger"
              disabled={busy}
              onClick={() => void act("idle", () => hostApi.stop(root, id))}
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

        {active ? <LiveTail root={root} task={task} session={session} /> : null}
        {!active && session ? (
          <a className="btn wide" href={hrefs.term(root, session)}>
            <Icon name="terminal" size={16} /> Open terminal
          </a>
        ) : null}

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
                void usePwa.getState().move(root, id, c.id, state.tasks.filter((t) => t.status === c.id).length);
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
  const save = () => {
    void usePwa
      .getState()
      .edit(root, task.id, { title: title.trim() || task.title, description: desc, priority: prio });
    onClose();
  };
  return (
    <Sheet title={`Edit ${task.id}`} onClose={onClose}>
      <form
        className="stack"
        onSubmit={(e) => {
          e.preventDefault();
          save();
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
        <button type="submit" className="btn primary wide">
          Save
        </button>
      </form>
    </Sheet>
  );
}

/** A running agent's terminal, pushed by the host (`agent.output`) while the card is open, with
 *  how long the agent has been at it. */
function LiveTail({ root, task, session, lines = 14 }: { root: string; task: Task; session: string; lines?: number }) {
  const text = useLiveOutput(root, task.id);
  const since = agentSince(task.sections);
  const now = useNow(since ? 15_000 : 0);
  const phase = extraKey(task, "phase");
  return (
    <section>
      <h3 className="live-head">
        <span className="live-dot" aria-hidden="true" /> Live
        {since ? <span className="dim">· {elapsed(now - since.getTime())}</span> : null}
        {phase ? <span className="dim">· phase {phase}</span> : null}
      </h3>
      <pre className="tail" aria-live="off">
        {text === undefined ? "Loading…" : lastLines(text, lines).join("\n") || "No output yet."}
      </pre>
      {task.agent === "failed" ? <p className="question">The agent failed. Open the card to start it again.</p> : null}
      {task.agent === "failed" && !session ? null : session ? (
        <>
          <AnswerBar root={root} id={task.id} output={text} />
          <a className="btn wide" href={hrefs.term(root, session)}>
            <Icon name="terminal" size={16} /> Open terminal
          </a>
        </>
      ) : null}
    </section>
  );
}

/** Watch a card's agent output while mounted: the host pushes changes as `agent.output`; the
 *  lease is renewed every 10 s (the renewal also returns the text, so it works without the stream). */
function useLiveOutput(root: string, id: string): string | undefined {
  const text = usePwa((s) => s.tails[tailKey(root, id)]);
  useEffect(() => {
    let live = true;
    const renew = () =>
      hostApi.watch(root, id).then(
        (r) => live && usePwa.getState().setTail(root, id, r.text),
        () => undefined,
      );
    void renew();
    const h = setInterval(() => {
      if (!document.hidden) void renew();
    }, 10_000);
    const back = () => {
      if (!document.hidden) void renew();
    };
    document.addEventListener("visibilitychange", back);
    return () => {
      live = false;
      clearInterval(h);
      document.removeEventListener("visibilitychange", back);
    };
  }, [root, id]);
  return text;
}

/** The current time, updated every `ms` (0 = never). */
function useNow(ms: number): number {
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    if (!ms) return;
    const h = setInterval(() => setNow(Date.now()), ms);
    return () => clearInterval(h);
  }, [ms]);
  return now;
}

// ---------- Needs you ----------
export function Needs({ root: only }: { root?: string }) {
  const { boards, projects, loading } = usePwa();
  const groups = (projects ?? [])
    .filter((p) => !only || p.root === only)
    .map((p) => ({
      p,
      n: boards[p.root] ? needsYou(boards[p.root].tasks) : { blocked: [], review: [] },
    }));
  const blocked = groups.flatMap(({ p, n }) => n.blocked.map((t) => ({ root: p.root, t })));
  const review = groups.flatMap(({ p, n }) => n.review.map((t) => ({ root: p.root, t })));
  return (
    <>
      <Header title={only ? `Needs you · ${rootName(only)}` : "Needs you"} back={only ? hrefs.home : undefined}>
        <Menu />
      </Header>
      <main>
        {loading && !projects ? <Skeleton /> : null}
        {!loading && blocked.length + review.length === 0 ? <Empty>Nothing waits for you.</Empty> : null}
        {blocked.map(({ root, t }) => (
          <BlockedCard key={root + t.id} root={root} task={t} />
        ))}
        {review.length ? <InReview items={review} /> : null}
      </main>
    </>
  );
}

/** Cards in Review, with a way to close the ones that have landed without opening each. */
function InReview({ items }: { items: { root: string; t: Task }[] }) {
  const done = ({ root, t }: { root: string; t: Task }) => {
    const n = usePwa.getState().boards[root]?.tasks.filter((x) => x.status === "done").length ?? 0;
    return usePwa.getState().move(root, t.id, "done", n);
  };
  const all = async () => {
    if (!confirm(`Move all ${items.length} cards in Review to Done?`)) return;
    for (const it of items) if (!(await done(it))) return;
  };
  return (
    <section>
      <h3 className="sect">In review ({items.length})</h3>
      <ul className="list">
        {items.map((it) => (
          <li key={it.root + it.t.id} className="review-item">
            <div className="grow">
              <span className="meta">{rootName(it.root)}</span>
              <TaskRow root={it.root} task={it.t} />
            </div>
            <button type="button" className="btn" onClick={() => void done(it)}>
              Done
            </button>
          </li>
        ))}
      </ul>
      {items.length > 1 ? (
        <button type="button" className="btn wide" onClick={() => void all()}>
          Move all to Done
        </button>
      ) : null}
    </section>
  );
}

function BlockedCard({ root, task }: { root: string; task: Task }) {
  const text = useLiveOutput(root, task.id) ?? "";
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
        <>
          <AnswerBar root={root} id={task.id} output={text} />
          <a className="btn wide" href={hrefs.term(root, session)}>
            <Icon name="terminal" size={16} /> Open terminal
          </a>
        </>
      ) : (
        // A desktop-hosted agent has no tmux session on the host: answer through the desktop.
        <QuickReply root={root} id={task.id} />
      )}
    </article>
  );
}
