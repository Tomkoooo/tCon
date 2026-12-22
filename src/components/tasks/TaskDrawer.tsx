// Card detail drawer: edit title / description / status / priority / labels, follow the agent's
// plan, progress log and verification, and run the agent actions.
import { useEffect, useRef, useState } from "react";
import { useTasks } from "../../tasks/store";
import { startActionLabel } from "../../tasks/agentStatus";
import { reviewStage } from "../../tasks/reviewSelect";
import { tmuxSession } from "../../pwa/board";
import { StartOnHost } from "../../sync/StartOnHost";
import { SendToHost } from "./SendToHost";
import {
  canQueue,
  enqueue,
  hasAgentChat,
  livePane,
  openAgentChat,
  queueActive,
  planTasks,
  projectForRoot,
  resumeAgent,
  startAgent,
  stopAgent,
  taskStreamKey,
} from "../../tasks/agent";
import { myRunner, runOnRunner } from "../../tasks/machine";
import { describeRunner, runnerOf, runsHere } from "../../tasks/runnerLogic";
import { mergeTaskBranch, openTaskPr, removeTaskWorktree } from "../../tasks/worktree";
import { PRIORITIES, type BoardState, type Task } from "../../tasks/types";
import { cardRole, ROLES } from "../../tasks/roles";
import { useWorkspace } from "../../store/workspace";
import { confirmDelete } from "./TasksView";
import { AgentChip, ClaudeMark, PriorityIcon, StatusIcon, labelColor, relTime, useAgentView } from "./parts";
import { Icon } from "../icons";

interface Section {
  heading: string;
  body: string;
}

function splitSections(md: string): Section[] {
  const out: Section[] = [];
  let cur: Section | null = null;
  for (const line of md.split("\n")) {
    const m = /^##\s+(.+?)\s*$/.exec(line);
    if (m) {
      cur = { heading: m[1], body: "" };
      out.push(cur);
    } else if (cur) cur.body += (cur.body ? "\n" : "") + line;
  }
  return out.map((s) => ({ ...s, body: s.body.trim() }));
}

/** Tiny Markdown renderer for agent notes: bullets, numbered lists, code fences, paragraphs. */
function MiniMarkdown({ text, log }: { text: string; log?: boolean }) {
  const blocks: React.ReactNode[] = [];
  const lines = text.split("\n");
  let i = 0;
  let key = 0;
  while (i < lines.length) {
    const line = lines[i];
    if (line.startsWith("```")) {
      const code: string[] = [];
      i++;
      while (i < lines.length && !lines[i].startsWith("```")) code.push(lines[i++]);
      i++;
      blocks.push(
        <pre key={key++} className="tkd-code">
          {code.join("\n")}
        </pre>,
      );
      continue;
    }
    const bullet = /^\s*(?:[-*]|\d+[.)])\s+/;
    if (bullet.test(line)) {
      const items: string[] = [];
      const ordered = /^\s*\d/.test(line);
      while (i < lines.length && bullet.test(lines[i])) items.push(lines[i++].replace(bullet, ""));
      const List = ordered ? "ol" : "ul";
      blocks.push(
        <List key={key++} className={log ? "tkd-log" : "tkd-list"}>
          {items.map((it, j) => {
            const m = log ? /^(\d{4}-\d\d-\d\d \d\d:\d\d)\s+[—–-]\s+(.*)$/.exec(it) : null;
            return m ? (
              <li key={j} className={/^(blocked|failed)/i.test(m[2]) ? "warn" : /^done/i.test(m[2]) ? "ok" : ""}>
                <time>{m[1].slice(5)}</time>
                <span>{m[2]}</span>
              </li>
            ) : (
              <li key={j}>{it}</li>
            );
          })}
        </List>,
      );
      continue;
    }
    if (!line.trim()) {
      i++;
      continue;
    }
    const para: string[] = [];
    while (i < lines.length && lines[i].trim() && !bullet.test(lines[i]) && !lines[i].startsWith("```"))
      para.push(lines[i++]);
    blocks.push(<p key={key++}>{para.join(" ")}</p>);
  }
  return <>{blocks}</>;
}

export function TaskDrawer({
  root,
  task,
  state,
  onClose,
}: {
  root: string;
  task: Task;
  state: BoardState;
  onClose(): void;
}) {
  const st = useTasks.getState();
  const [title, setTitle] = useState(task.title);
  const [desc, setDesc] = useState(task.description);
  const [labelDraft, setLabelDraft] = useState("");
  const titleDirty = useRef(false);
  const descDirty = useRef(false);
  const ref = useRef<HTMLDivElement>(null);
  const view = useAgentView(task);
  const alive = useWorkspace(() => !!livePane(task));
  const chat = alive || hasAgentChat(task);

  // Follow external edits (Claude, another view) unless the user is editing that field.
  useEffect(() => {
    if (!titleDirty.current) setTitle(task.title);
  }, [task.title]);
  useEffect(() => {
    // The backend stores the description trimmed, so our own autosave comes back without the
    // trailing space/newline the user just typed. Keep the local text when only that differs.
    if (!descDirty.current) setDesc((cur) => (cur.trim() === task.description.trim() ? cur : task.description));
  }, [task.description]);

  const saveTitle = () => {
    titleDirty.current = false;
    const t = title.trim();
    if (t && t !== task.title) void st.update(root, task.id, { title: t });
    else setTitle(task.title);
  };
  const saveDesc = () => {
    descDirty.current = false;
    if (desc.trim() !== task.description.trim()) void st.update(root, task.id, { description: desc });
  };
  const closeAll = () => {
    if (titleDirty.current) saveTitle();
    if (descDirty.current) saveDesc();
    onClose();
  };

  // Autosave the description shortly after typing stops.
  useEffect(() => {
    if (!descDirty.current) return;
    const t = window.setTimeout(saveDesc, 900);
    return () => window.clearTimeout(t);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [desc]);

  useEffect(() => {
    ref.current?.focus();
  }, []);

  const addLabel = () => {
    const parts = labelDraft
      .split(",")
      .map((s) => s.trim())
      .filter(Boolean);
    setLabelDraft("");
    if (!parts.length) return;
    const labels = [...task.labels];
    for (const p of parts) if (!labels.includes(p)) labels.push(p);
    void st.update(root, task.id, { labels });
  };

  const sections = splitSections(task.sections);
  const project = projectForRoot(root);
  const running = (task.agent === "running" || task.agent === "blocked" || task.agent === "planning") && alive;
  const queued = task.agent === "queued";
  const stage = reviewStage(state, task);
  // A working agent with no terminal here: say where it is instead of only greying the button.
  const lost = !chat && (task.agent === "running" || task.agent === "blocked");
  const hostSession = tmuxSession(task.paneId);

  return (
    <div className="tkd-backdrop" onMouseDown={(e) => e.target === e.currentTarget && closeAll()}>
      <div
        className="tkd"
        ref={ref}
        tabIndex={-1}
        onKeyDown={(e) => {
          if (e.key === "Escape") {
            e.preventDefault();
            e.stopPropagation();
            closeAll();
          }
          e.stopPropagation(); // board shortcuts don't apply inside the drawer
        }}
      >
        <div className="tkd-head">
          <StatusIcon status={task.status} />
          <span className="tkd-id">{task.id}</span>
          <span className="tkd-updated" title={task.updated}>
            Updated {relTime(task.updated || task.created)}
          </span>
          <span className="sb-spacer" />
          {project && (
            <button
              className="sb-icon-btn"
              title={`Open .tcon/tasks/${task.id}.md`}
              aria-label={`Open .tcon/tasks/${task.id}.md`}
              onClick={() =>
                useWorkspace.getState().openEditor(project.id, `${project.rootPath}/.tcon/tasks/${task.id}.md`)
              }
            >
              <Icon name="file" />
            </button>
          )}
          <button className="sb-icon-btn" title="Close (Esc)" aria-label="Close" onClick={closeAll}>
            <Icon name="close" />
          </button>
        </div>

        <div className="tkd-scroll">
          <textarea
            className="tkd-title"
            rows={1}
            value={title}
            placeholder="Task title"
            onChange={(e) => {
              titleDirty.current = true;
              setTitle(e.target.value.replace(/\n/g, " "));
            }}
            onBlur={saveTitle}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                e.preventDefault();
                (e.target as HTMLTextAreaElement).blur();
              }
            }}
          />

          <div className="tkd-props">
            <span className="tkd-prop-label">Status</span>
            <span className="tkd-prop">
              <StatusIcon status={task.status} size={12} />
              <select
                value={task.status}
                onChange={(e) => void st.move(root, task.id, e.target.value, Number.MAX_SAFE_INTEGER)}
              >
                {state.board.columns.map((c) => (
                  <option key={c.id} value={c.id}>
                    {c.title}
                  </option>
                ))}
              </select>
            </span>

            <span className="tkd-prop-label">Priority</span>
            <span className="tkd-prop">
              <PriorityIcon priority={task.priority} size={12} />
              <select
                value={task.priority}
                onChange={(e) => void st.update(root, task.id, { priority: e.target.value })}
              >
                {PRIORITIES.map((p) => (
                  <option key={p.id} value={p.id}>
                    {p.label}
                  </option>
                ))}
                {!PRIORITIES.some((p) => p.id === task.priority) && (
                  <option value={task.priority}>{task.priority}</option>
                )}
              </select>
            </span>

            <span className="tkd-prop-label">Role</span>
            <span className="tkd-prop">
              <select value={cardRole(task)} onChange={(e) => void st.update(root, task.id, { role: e.target.value })}>
                <option value="">None</option>
                {ROLES.map((r) => (
                  <option key={r.id} value={r.id}>
                    {r.label}
                  </option>
                ))}
                {cardRole(task) && !ROLES.some((r) => r.id === cardRole(task)) && (
                  <option value={cardRole(task)}>{cardRole(task)}</option>
                )}
              </select>
            </span>

            <span className="tkd-prop-label">Labels</span>
            <span className="tkd-prop tkd-labels">
              {task.labels.map((l) => (
                <span key={l} className="tk-label tk-label-edit" style={{ ["--tk-label" as string]: labelColor(l) }}>
                  <i />
                  {l}
                  <button
                    title={`Remove ${l}`}
                    aria-label={`Remove ${l}`}
                    onClick={() => void st.update(root, task.id, { labels: task.labels.filter((x) => x !== l) })}
                  >
                    <Icon name="close" size={12} />
                  </button>
                </span>
              ))}
              <input
                className="tkd-label-input"
                placeholder={task.labels.length ? "Add" : "Add label"}
                value={labelDraft}
                onChange={(e) => setLabelDraft(e.target.value)}
                onBlur={addLabel}
                onKeyDown={(e) => {
                  if (e.key === "Enter" || e.key === ",") {
                    e.preventDefault();
                    addLabel();
                  } else if (e.key === "Backspace" && !labelDraft && task.labels.length) {
                    void st.update(root, task.id, { labels: task.labels.slice(0, -1) });
                  }
                }}
              />
            </span>

            <span className="tkd-prop-label">Agent</span>
            <span className="tkd-prop">
              {view.kind === "none" ? (
                <span className="tkd-dim">{task.agent === "idle" || !task.agent ? "Not started" : task.agent}</span>
              ) : (
                <AgentChip root={root} task={task} />
              )}
            </span>

            {stage && (
              <>
                <span className="tkd-prop-label">Review</span>
                <span className="tkd-prop">{stage}</span>
              </>
            )}

            {(task.branch || task.commits.length > 0) && (
              <>
                <span className="tkd-prop-label">Git</span>
                <span className="tkd-prop tkd-git">
                  {task.branch && <span className="tkd-branch">{task.branch}</span>}
                  {task.commits.map((c) => (
                    <code key={c}>{c.slice(0, 8)}</code>
                  ))}
                </span>
              </>
            )}
          </div>

          <div className="tkd-actions">
            {running || queued ? (
              <button className="btn small" onClick={() => void stopAgent(root, task.id)}>
                <Icon name="stop" size={14} />
                {queued ? "Remove from queue" : "Stop agent"}
              </button>
            ) : (
              <button
                className="btn small"
                disabled={!project}
                title={project ? undefined : "Open this folder as a project first"}
                onClick={() => void startAgent(root, task.id)}
              >
                <ClaudeMark size={12} />
                {startActionLabel(task.agent)}
              </button>
            )}
            {!running && !queued && task.status !== "done" && <StartOnHost root={root} id={task.id} />}
            {(running || queued || task.agent === "interrupted") && <SendToHost root={root} tasks={[task]} />}
            {!running && canQueue(task) && queueActive(state) && (
              <button
                className="btn small"
                disabled={!project}
                title="Start it when the run queue gets to it"
                onClick={() => void enqueue(root, [task.id], undefined, false, runOnRunner(root))}
              >
                <Icon name="queue" size={14} />
                Add to queue
              </button>
            )}
            {!running && canQueue(task) && !taskStreamKey(task) && (
              <button
                className="btn small"
                disabled={!project}
                title="Queue it for the board's time window (set it under Queue)"
                onClick={() => void enqueue(root, [task.id], undefined, true, runOnRunner(root))}
              >
                <Icon name="clock" size={14} />
                Schedule
              </button>
            )}
            {!running && !queued && task.status !== "done" && (
              <button
                className="btn small"
                disabled={!project}
                title="Write a plan and move the task to Todo, without changing code"
                onClick={() => void planTasks(root, [task.id])}
              >
                <Icon name="notes" size={14} />
                Plan with Claude
              </button>
            )}
            <button
              className="btn small"
              disabled={!chat}
              title={
                alive
                  ? "Show the agent's terminal"
                  : chat
                    ? "Open the Claude session that worked on this task (claude --resume)"
                    : "No agent chat for this task yet"
              }
              onClick={() => openAgentChat(root, task.id)}
            >
              <Icon name="terminal" size={14} />
              {alive ? "Agent terminal" : "Open chat"}
            </button>
            {lost && !hostSession && task.paneId && task.session && (
              <button
                className="btn small"
                disabled={!project}
                title="The agent's terminal is gone: continue its session in a new one"
                onClick={() => void resumeAgent(root, task.id)}
              >
                <Icon name="terminal" size={14} />
                Resume
              </button>
            )}
            <span className="sb-spacer" />
            <button className="btn small ghost danger" onClick={() => void confirmDelete(root, task)}>
              Delete
            </button>
          </div>
          {lost && (
            <div className="tkd-dim">
              {!runsHere(task, myRunner(root))
                ? `This agent runs on ${describeRunner(runnerOf(task))}, not in this app.`
                : hostSession
                  ? `This agent runs under tcon-host, not in this app: attach with tmux attach -t ${hostSession}, or open it in the host's web app.`
                  : "This app has no terminal for this agent."}
            </div>
          )}
          {task.worktree && task.branch.startsWith("tcon/") && (
            <WorktreeActions root={root} task={task} busy={running} />
          )}

          <div className="tkd-section">
            <div className="tkd-section-title">Description</div>
            <textarea
              className="tkd-desc"
              value={desc}
              placeholder="Add a description (Markdown)"
              onChange={(e) => {
                descDirty.current = true;
                setDesc(e.target.value);
              }}
              onBlur={saveDesc}
            />
          </div>

          {sections.map((s) => (
            <div key={s.heading} className="tkd-section">
              <div className="tkd-section-title">{s.heading}</div>
              {s.body ? (
                <div className="tkd-md">
                  <MiniMarkdown text={s.body} log={/progress log/i.test(s.heading)} />
                </div>
              ) : (
                <div className="tkd-dim tkd-placeholder">
                  {/plan/i.test(s.heading)
                    ? "Claude adds its plan here."
                    : /verification/i.test(s.heading)
                      ? "Test and build results appear here."
                      : "Empty"}
                </div>
              )}
            </div>
          ))}
        </div>
      </div>
    </div>
  );
}

/** Review actions for a task done in its own worktree: merge, open a PR, remove the worktree. */
function WorktreeActions({ root, task, busy }: { root: string; task: Task; busy: boolean }) {
  const [force, setForce] = useState(false);
  return (
    <div className="tkd-actions tkd-wt" title={task.worktree}>
      <span className="tkd-wt-label">
        <Icon name="branch" size={12} />
        {task.branch}
      </span>
      <button
        className="btn small"
        disabled={busy}
        title="Merge this branch into the main checkout's current branch"
        onClick={() => void mergeTaskBranch(root, task)}
      >
        Merge
      </button>
      <button
        className="btn small"
        disabled={busy}
        title="Push the branch and open a pull request (GitHub CLI)"
        onClick={() => void openTaskPr(root, task)}
      >
        Open PR
      </button>
      <span className="sb-spacer" />
      {force ? (
        <>
          <button
            className="btn small danger"
            onClick={() => void removeTaskWorktree(root, task, true).then(() => setForce(false))}
          >
            Remove anyway
          </button>
          <button className="btn small ghost" onClick={() => setForce(false)}>
            Cancel
          </button>
        </>
      ) : (
        <button
          className="btn small ghost"
          disabled={busy}
          onClick={() => void removeTaskWorktree(root, task).then((ok) => !ok && setForce(true))}
        >
          Remove worktree
        </button>
      )}
    </div>
  );
}
