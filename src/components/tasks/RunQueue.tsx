// Run queue panel (board header): auto-pickup, run mode and agent limits, the queue itself
// (drag to reorder, add or remove tasks) with why each task waits, a preview of the start
// groups, and Stop / Resume.
import { GoalDialog } from "./GoalDialog";
import { useEffect, useMemo, useRef, useState } from "react";
import {
  CLOSE_AGENT_TERMINALS_SETTING,
  USAGE_RESERVE_5H_SETTING,
  USAGE_RESERVE_WEEKLY_SETTING,
  USAGE_RESUME_SETTING,
  boardUsagePolicy,
  useUsageHolds,
  canQueue,
  enqueue,
  isQueued,
  queueOrder,
  queuePreview,
  type QueuePreviewView,
  reorderQueue,
  resumeQueue,
  startNextOnly,
  stopAfterCurrent,
  stopAgent,
  stopAllNow,
  livePane,
  startAgent,
  taskStreamKey,
} from "../../tasks/agent";
import { isRemotePath } from "../../remote/paths";
import { scheduleOf } from "../../tasks/scheduled";
import { ScheduleSettings } from "./ScheduleSettings";
import { boardAccount, useQueuePins } from "../../tasks/queueAccount";
import { QueueAccountRow } from "./QueueAccountRow";
import { useTasks } from "../../tasks/store";
import type { AutoPickup, BoardSettings, BoardState, PickupPosition, Task } from "../../tasks/types";
import { Icon } from "../icons";
import { Badge, CommitInput, Segmented, Select, Toggle } from "../ui";
import { PriorityIcon } from "./parts";
import { PlanSection } from "./PlanView";
import { RunOnRows } from "./RunOnRows";
import { useRunnerLabel } from "./runnerLabel";
import { runOnRunner } from "../../tasks/machine";
import { runnerOf } from "../../tasks/runnerLogic";
import { formatReset, usageText } from "../../accountRotation";
import { useAccounts } from "../../store/accounts";
import { useSetting } from "../settingsKit";

const QUEUE_DRAG = "text/tcon-queue";

/** A mousedown on these leaves the panel open: the header's queue controls and context menus. */
const KEEP_OPEN = "[data-queue-keep], .ctx-menu";

/** Running / queued counts and the pause state of a board. */
export function queueCounts(state: BoardState | null) {
  const tasks = state?.tasks ?? [];
  const running = tasks.filter((t) => (t.agent === "running" || t.agent === "blocked") && livePane(t)).length;
  const planning = tasks.filter((t) => t.agent === "planning" && livePane(t)).length;
  const queued = tasks.filter(isQueued).length;
  return { running, planning, queued, paused: !!state?.board.settings.paused };
}

/** "Queued for Host" on a queue row of a board connected to a host. */
function QueueRunner({ root, task }: { root: string; task: Task }) {
  const where = useRunnerLabel(root, task);
  return where ? <Badge>{where.text}</Badge> : null;
}

/** Stop / Resume button for the board header. */
export function QueueControl({ root, state }: { root: string; state: BoardState }) {
  const { running, queued, paused } = queueCounts(state);
  if (!paused && running === 0 && queued === 0) return null;
  if (paused) {
    return (
      <span className="tkq-control" data-queue-keep>
        <span
          className="tkq-state"
          title={running ? "Running agents finish their task; no new ones start" : "No new agents start"}
        >
          {running ? `Stopping… (${running} running)` : `Stopped · ${queued} waiting`}
        </span>
        <button className="btn small" onClick={() => void resumeQueue(root)} title="Start queued tasks again">
          <Icon name="play" size={12} />
          Resume
        </button>
        {queued > 0 && (
          <button
            className="btn small ghost"
            onClick={() => void startNextOnly(root)}
            title="Start exactly one queued task, then stay stopped"
          >
            Next only
          </button>
        )}
      </span>
    );
  }
  return (
    <button
      className="btn small ghost"
      data-queue-keep
      onClick={() => void stopAfterCurrent(root)}
      title="Let running agents finish their task, start no new ones"
    >
      <Icon name="pause" size={12} />
      Stop after this one
    </button>
  );
}

export function RunQueuePanel({
  root,
  state,
  onClose,
  onDismiss,
}: {
  root: string;
  state: BoardState;
  onClose(): void;
  /** Closed by a click elsewhere: the clicked element keeps the focus. */
  onDismiss(): void;
}) {
  const [askGoal, setAskGoal] = useState(false);
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const onDown = (e: MouseEvent) => {
      const el = ref.current;
      const target = e.target as Element;
      if (!el || el.contains(target) || target.closest(KEEP_OPEN)) return;
      // Blur first, so a field being edited in the panel is saved before it unmounts.
      const focused = document.activeElement;
      if (focused instanceof HTMLElement && el.contains(focused)) focused.blur();
      onDismiss();
    };
    // Esc with nothing focused: neither the panel nor the board gets the key.
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && e.target === document.body && onClose();
    window.addEventListener("mousedown", onDown, true);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("mousedown", onDown, true);
      window.removeEventListener("keydown", onKey);
    };
  }, [onClose, onDismiss]);
  const s = state.board.settings;
  const save = (patch: Partial<BoardSettings>) => void useTasks.getState().saveSettings(root, patch);
  const [closeTerms, setCloseTerms] = useSetting<boolean>(CLOSE_AGENT_TERMINALS_SETTING, true);
  const [g5] = useSetting<number>(USAGE_RESERVE_5H_SETTING, 0);
  const [gw] = useSetting<number>(USAGE_RESERVE_WEEKLY_SETTING, 0);
  const [gResume] = useSetting<boolean>(USAGE_RESUME_SETTING, false);
  const key = root.replace(/\/+$/, "");
  const hold = useUsageHolds((h) => h.holds[key]);
  const pin = useQueuePins((q) => q.pins[key] ?? null);
  // Read again with the board: `tcon queue account` can change the pin too.
  useEffect(() => void boardAccount(key), [key, state]);
  const policy = boardUsagePolicy(s);
  // Usage shown here is the board's account's: the pinned one, else the active one.
  const accountId = useAccounts((a) =>
    pin === null ? a.activeId : a.accounts.find((x) => (x.configDir ?? "default") === pin)?.id,
  );
  const limit = useAccounts((a) => a.limits[accountId ?? ""]);
  const usage = useAccounts((a) => a.usage[accountId ?? ""]);
  const reading = usageText(limit, usage, Date.now(), true);
  const reserveOpts = (g: number) => [
    <option key="g" value="-1">{`Global (${g ? `keep ${g}% free` : "off"})`}</option>,
    ...[0, 10, 20, 30, 40, 50].map((n) => (
      <option key={n} value={n}>
        {n === 0 ? "Off (use everything)" : `Keep ${n}% free`}
      </option>
    )),
  ];
  // The engine decides the order and why tasks wait; until its answer arrives the board's own order shows.
  const [preview, setPreview] = useState<QueuePreviewView>(() => ({
    order: queueOrder(state),
    waiting: new Map(),
    groups: [],
    phases: new Map(),
  }));
  useEffect(() => {
    let live = true;
    queuePreview(root, state)
      .then((p) => live && setPreview(p))
      .catch(() => {});
    return () => {
      live = false;
    };
  }, [root, state]);
  const byId = useMemo(() => new Map(state.tasks.map((t) => [t.id, t])), [state]);
  const { running, queued, paused } = queueCounts(state);
  const [drop, setDrop] = useState<number | null>(null);
  const [confirmStop, setConfirmStop] = useState(false);
  const todoIdle = (state.columns.todo ?? []).filter((id) => {
    const t = byId.get(id);
    return t && (t.agent === "idle" || t.agent === "done" || t.agent === "failed" || !t.agent);
  });
  // Tasks that can join the queue, grouped by column in board order.
  const addable = state.board.columns
    .map((c) => ({
      col: c,
      tasks: (state.columns[c.id] ?? [])
        .map((id) => byId.get(id))
        .filter((t): t is NonNullable<typeof t> => !!t && canQueue(t)),
    }))
    .filter((g) => g.tasks.length);
  const parallel =
    preview.order.length > 0 && (s.runMode !== "rolling" || s.maxAgents > 1) && s.isolation !== "worktree";

  const onDrop = (e: React.DragEvent, index: number) => {
    const id = e.dataTransfer.getData(QUEUE_DRAG);
    setDrop(null);
    if (!id) return;
    e.preventDefault();
    const order = preview.order.filter((x) => x !== id);
    const from = preview.order.indexOf(id);
    order.splice(from >= 0 && from < index ? index - 1 : index, 0, id);
    void reorderQueue(root, order);
  };

  return (
    <div
      ref={ref}
      className="tkq"
      role="dialog"
      aria-label="Run queue"
      onKeyDown={(e) => e.key === "Escape" && (e.stopPropagation(), onClose())}
    >
      <div className="tkq-head">
        <Icon name="queue" size={14} />
        <span className="tkq-title">Run queue</span>
        <span className="tkq-sub">
          {running} running · {queued} queued{paused ? " · stopped" : ""}
        </span>
        <span className="sb-spacer" />
        <button className="sb-icon-btn" aria-label="Close" title="Close (Esc)" onClick={onClose}>
          <Icon name="close" size={14} />
        </button>
      </div>

      <div className="tkq-body">
        <PlanSection root={root} state={state} />
        <div className="tkq-grid">
          <RunOnRows root={root} state={state} />
          <span className="tkq-label" title="What happens when a task enters Todo">
            When a task enters Todo
          </span>
          <Segmented<AutoPickup>
            ariaLabel="Auto-pickup"
            value={s.autoPickup}
            onChange={(v) => save({ autoPickup: v })}
            options={[
              { value: "off", label: "Nothing" },
              { value: "ask", label: "Ask", title: "Ask whether Claude should start on it" },
              { value: "auto", label: "Queue it", title: "Add it to the run queue and start when there's room" },
            ]}
          />
          <span className="tkq-label">New tasks join the queue</span>
          <Select
            ariaLabel="Queue position"
            value={s.pickupPosition}
            onChange={(v) => save({ pickupPosition: v as PickupPosition })}
          >
            <option value="end">At the end</option>
            <option value="front">At the front</option>
            <option value="priority">By priority</option>
          </Select>
          <span
            className="tkq-label"
            title="New Inbox cards get a planning agent that writes a plan and moves them to Todo"
          >
            Plan new Inbox cards
          </span>
          <Toggle checked={s.inboxAutoPlan} onChange={(v) => save({ inboxAutoPlan: v })} />
          {s.runMode !== "rolling" && (
            <>
              <span
                className="tkq-label"
                title="Old setting for tasks without a plan. Plans decide what runs in parallel now."
              >
                Run mode (old)
              </span>
              <Segmented<BoardSettings["runMode"]>
                ariaLabel="Run mode"
                value={s.runMode}
                onChange={(v) => save({ runMode: v })}
                options={[
                  { value: "rolling", label: "Rolling", title: "Keep up to the agent limit busy, in queue order" },
                  {
                    value: "batch",
                    label: "Batches",
                    title: "Start a batch, wait until all of it is done, then the next",
                  },
                  {
                    value: "parallel-safe",
                    label: "Parallel-safe",
                    title: "Start tasks together whose plans touch different files",
                  },
                ]}
              />
            </>
          )}
          {s.runMode === "batch" ? (
            <>
              <span className="tkq-label">Batch size</span>
              <Select
                ariaLabel="Batch size"
                value={String(s.batchSize)}
                onChange={(v) => save({ batchSize: Number(v) })}
              >
                {[1, 2, 3, 4, 5, 6, 8].map((n) => (
                  <option key={n} value={n}>
                    {n} at a time
                  </option>
                ))}
              </Select>
            </>
          ) : (
            <>
              <span className="tkq-label">Agents at a time</span>
              <Select
                ariaLabel="Agents at a time"
                value={String(s.maxAgents)}
                onChange={(v) => save({ maxAgents: Number(v) })}
              >
                {[1, 2, 3, 4, 5, 6, 8].map((n) => (
                  <option key={n} value={n}>
                    {n}
                  </option>
                ))}
              </Select>
            </>
          )}
          <span
            className="tkq-label"
            title="Builds, test suites and installs that agents run with `tcon job --` wait for a free slot. Set 1 on a small host so they never run at the same time. Editing and git stay parallel."
          >
            Heavy jobs at a time
          </span>
          <Select
            ariaLabel="Heavy jobs at a time"
            value={String(s.heavyJobs)}
            onChange={(v) => save({ heavyJobs: Number(v) })}
          >
            <option value="0">No limit</option>
            {[1, 2, 3, 4].map((n) => (
              <option key={n} value={n}>
                {n}
              </option>
            ))}
          </Select>
          <span
            className="tkq-label"
            title="Don't start another agent while the machine has less free memory than this. Automatic keeps 1.5 GB free on machines under 16 GB RAM."
          >
            Memory guard
          </span>
          <Select
            ariaLabel="Memory guard"
            value={s.minFreeMemMb < 0 ? "-1" : s.minFreeMemMb === 0 ? "0" : String(s.minFreeMemMb)}
            onChange={(v) => save({ minFreeMemMb: Number(v) })}
          >
            <option value="0">Automatic</option>
            <option value="-1">Off</option>
            {[1000, 2000, 4000].map((n) => (
              <option key={n} value={n}>
                Keep {n / 1000} GB free
              </option>
            ))}
          </Select>
          <ScheduleSettings root={root} s={s} save={save} />
          <span className="tkq-label" title="When an agent's session was cut off (tCon closed, the Mac restarted)">
            Interrupted agents
          </span>
          <Segmented<BoardSettings["resumeInterrupted"]>
            ariaLabel="Interrupted agents"
            value={s.resumeInterrupted}
            onChange={(v) => save({ resumeInterrupted: v })}
            options={[
              { value: "ask", label: "Ask to resume" },
              { value: "auto", label: "Resume automatically" },
            ]}
          />
          {/* A host pins its own boards (`tcon queue account` there). */}
          {!isRemotePath(root) && <QueueAccountRow root={key} pin={pin} reading={reading} />}
          <span
            className="tkq-label"
            title="When an agent hits a Claude usage limit (5-hour or weekly), switch to the next account that isn't limited and continue there. Settings → Accounts can turn this on for all sessions."
          >
            Switch accounts on usage limit
          </span>
          <span title={pin === null ? undefined : "This board is pinned to one account, so it never switches"}>
            <Toggle
              checked={pin === null && s.autoSwitchAccount}
              disabled={pin !== null}
              onChange={(v) => save({ autoSwitchAccount: v })}
            />
          </span>
          <span
            className="tkq-label"
            title="Start no new agents once the 5-hour usage is within this reserve of the limit, so something is left for you. Running agents finish."
          >
            Usage reserve · 5h limit
          </span>
          <Select
            ariaLabel="5-hour usage reserve"
            value={String(s.usageReserve5h ?? -1)}
            onChange={(v) => save({ usageReserve5h: Number(v) })}
          >
            {reserveOpts(g5)}
          </Select>
          <span className="tkq-label" title="Same for the weekly limit">
            Usage reserve · weekly limit
          </span>
          <Select
            ariaLabel="Weekly usage reserve"
            value={String(s.usageReserveWeekly ?? -1)}
            onChange={(v) => save({ usageReserveWeekly: Number(v) })}
          >
            {reserveOpts(gw)}
          </Select>
          {(policy.reserve.session > 0 || policy.reserve.weekly > 0) && (
            <>
              <span
                className="tkq-label"
                title="When the queue waited for the reserve, start it again by itself after the limit resets"
              >
                Continue after the reset
              </span>
              <Segmented<BoardSettings["usageResume"]>
                ariaLabel="Continue after the reset"
                value={s.usageResume ?? "global"}
                onChange={(v) => save({ usageResume: v })}
                options={[
                  { value: "global", label: `Global (${gResume ? "yes" : "no"})` },
                  { value: "on", label: "Yes" },
                  { value: "off", label: "No" },
                ]}
              />
              <span
                className="tkq-label"
                title="The reserve uses the usage warnings Claude Code prints in its sessions (tCon doesn't read Claude's credentials to ask the API). Until Claude prints one, the reserve can't tell how much is used."
              >
                Current usage
              </span>
              <span className="tkq-sub" key={accountId} title={reading?.long}>
                {reading ? reading.short : "No reading yet — Claude hasn't printed a usage warning"}
              </span>
            </>
          )}
          <span
            className="tkq-label"
            title="Close an agent's terminal when its task is done (all boards). Open the chat again from the task."
          >
            Close finished agent terminals
          </span>
          <Toggle checked={closeTerms} onChange={setCloseTerms} />
          {
            <>
              <span className="tkq-label" title="Runs in each new worktree before the agent starts">
                Worktree setup
              </span>
              <CommitInput
                value={s.worktreeSetup}
                placeholder="e.g. npm ci"
                onCommit={(v) => save({ worktreeSetup: v })}
              />
              <span
                className="tkq-label"
                title="Keeps worktrees small: pnpm projects install from the pnpm store (offline), others link the main checkout's node_modules; Rust builds share one target folder per project in ~/.tcon/cache"
              >
                Share dependencies
              </span>
              <Toggle checked={s.linkNodeModules} onChange={(v) => save({ linkNodeModules: v })} />
              <span
                className="tkq-label"
                title="A Claude agent that merges the branches of tasks in Review into one integration branch, verifies it, asks for fixes when something fails and lands the result"
              >
                Review agent
              </span>
              <Segmented<BoardSettings["reviewMode"]>
                ariaLabel="Review agent"
                value={s.reviewMode}
                onChange={(v) => save({ reviewMode: v })}
                options={[
                  { value: "off", label: "Off" },
                  { value: "manual", label: "Manual", title: "Select Review cards and choose Integrate" },
                  {
                    value: "auto",
                    label: "Auto",
                    title: "Starts when tasks arrive in Review, lands verified work by itself",
                  },
                ]}
              />
              {s.reviewMode !== "off" && (
                <>
                  <span
                    className="tkq-label"
                    title="Where verified work goes. Pushing never forces and only happens when a review agent verified the result."
                  >
                    Land verified work
                  </span>
                  <Segmented<BoardSettings["reviewTarget"]>
                    ariaLabel="Land verified work"
                    value={s.reviewTarget}
                    onChange={(v) => save({ reviewTarget: v })}
                    options={[
                      { value: "branch", label: "Pull request" },
                      {
                        value: "push-main",
                        label: "Push to base",
                        title: "git push origin <integration>:<base branch>, then fast-forward the local branch",
                      },
                    ]}
                  />
                  <span
                    className="tkq-label"
                    title="Fix tasks the review agent creates join the run queue right away; it waits for them and continues"
                  >
                    Start fixes automatically
                  </span>
                  <Toggle checked={s.reviewAutoFix} onChange={(v) => save({ reviewAutoFix: v })} />
                </>
              )}
              <span
                className="tkq-label"
                title="How many times a task may fail review before tCon blocks it for you instead of sending it round again"
              >
                Review rounds
              </span>
              <Select
                ariaLabel="Review rounds"
                value={String(s.reviewRounds)}
                onChange={(v) => save({ reviewRounds: Number(v) })}
              >
                {[1, 2, 3, 4, 5, 8, 10].map((n) => (
                  <option key={n} value={n}>
                    {n}
                  </option>
                ))}
              </Select>
              <span
                className="tkq-label"
                title="After reviewed work lands and no card is left in progress or in review, a ship agent runs all checks on the base branch and follows GitHub. It never pushes, merges or releases by itself."
              >
                Ship after review
              </span>
              <Toggle checked={s.shipAfterReview} onChange={(v) => save({ shipAfterReview: v })} />
            </>
          }
        </div>

        {hold && (
          <div className="tkq-warn">
            Paused for the usage reserve · {hold.reason}.{" "}
            {hold.resume
              ? hold.resetAt
                ? `Resumes ${formatReset(hold.resetAt)}.`
                : "Resumes when the limit resets."
              : "Stays stopped until you resume it."}
          </div>
        )}

        {s.runGoal && (
          <div className="tkq-warn">
            Running until: {s.runGoal}
            <br />
            The ship agent {s.runMayMerge ? "may" : "may not"} merge and push, and {s.runMayDeploy ? "may" : "may not"}{" "}
            deploy. “Stop after this one” ends the run.
          </div>
        )}

        {parallel && (
          <div className="tkq-warn">
            Several agents share one working tree and branch, so their changes and commits can mix. Plan the tasks
            (streams get their own branch and worktree), or run one agent at a time.
          </div>
        )}

        <div
          className="tkq-list"
          onDragLeave={(e) => !e.currentTarget.contains(e.relatedTarget as Node) && setDrop(null)}
        >
          {preview.order.length === 0 && <div className="tkq-empty">The queue is empty.</div>}
          {preview.order.map((id, i) => {
            const t = byId.get(id);
            if (!t) return null;
            const group = preview.groups.findIndex((g) => g.includes(id));
            return (
              <div
                key={id}
                className={`tkq-row${drop === i ? " drop-before" : ""}${drop === i + 1 && i === preview.order.length - 1 ? " drop-after" : ""}`}
                draggable
                onDragStart={(e) => {
                  e.dataTransfer.setData(QUEUE_DRAG, id);
                  e.dataTransfer.effectAllowed = "move";
                }}
                onDragOver={(e) => {
                  if (!e.dataTransfer.types.includes(QUEUE_DRAG)) return;
                  e.preventDefault();
                  const r = e.currentTarget.getBoundingClientRect();
                  setDrop(e.clientY > r.top + r.height / 2 ? i + 1 : i);
                }}
                onDrop={(e) => {
                  const r = e.currentTarget.getBoundingClientRect();
                  onDrop(e, e.clientY > r.top + r.height / 2 ? i + 1 : i);
                }}
              >
                <span className="tkq-pos">{i + 1}</span>
                <PriorityIcon priority={t.priority} size={12} />
                <span className="tkq-id">{t.id}</span>
                <span className="tkq-name" title={t.title}>
                  {t.title}
                </span>
                {preview.phases.get(id) && (
                  <Badge>{`Phase ${preview.phases.get(id)!.phase}${preview.phases.get(id)!.after.length ? ` · after ${preview.phases.get(id)!.after.join(", ")}` : ""}`}</Badge>
                )}
                <QueueRunner root={root} task={t} />
                {scheduleOf(t) && <Badge>{scheduleOf(t) === "paused" ? "Paused" : "Scheduled"}</Badge>}
                <span className="sb-spacer" />
                <span className="tkq-why" title={preview.waiting.get(id)}>
                  {group === 0 && !paused
                    ? "Starts now"
                    : group > 0
                      ? `Group ${group + 1}`
                      : (preview.waiting.get(id) ?? "")}
                </span>
                {scheduleOf(t) === "paused" ? (
                  <button
                    className="sb-icon-btn"
                    aria-label={`Continue ${t.id} now`}
                    title="Continue now, outside the time window"
                    onClick={() => void startAgent(root, id)}
                  >
                    <Icon name="play" size={12} />
                  </button>
                ) : (
                  !taskStreamKey(t) && (
                    <button
                      className={`sb-icon-btn${scheduleOf(t) ? " on" : ""}`}
                      aria-label={`Run ${t.id} only in the time window`}
                      aria-pressed={!!scheduleOf(t)}
                      title={scheduleOf(t) ? "Run as soon as there is room" : "Run only in the time window"}
                      onClick={() => void enqueue(root, [id], undefined, !scheduleOf(t), runnerOf(t) || undefined)}
                    >
                      <Icon name="clock" size={12} />
                    </button>
                  )
                )}
                <button
                  className="sb-icon-btn"
                  aria-label={`Remove ${t.id} from the queue`}
                  title="Remove from queue"
                  onClick={() => void stopAgent(root, id)}
                >
                  <Icon name="close" size={12} />
                </button>
              </div>
            );
          })}
        </div>
      </div>

      {addable.length > 0 && (
        <div className="tkq-add">
          <Icon name="plus" size={12} />
          <Select
            ariaLabel="Add a task to the queue"
            title={`Adds the task ${s.pickupPosition === "front" ? "at the front of" : s.pickupPosition === "priority" ? "by priority to" : "at the end of"} the queue`}
            value=""
            onChange={(id) => id && void enqueue(root, [id], undefined, false, runOnRunner(root))}
          >
            <option value="" disabled>
              Add a task to the queue…
            </option>
            {addable.map((g) => (
              <optgroup key={g.col.id} label={g.col.title}>
                {g.tasks.map((t) => (
                  <option key={t.id} value={t.id}>
                    {t.id} · {t.title}
                  </option>
                ))}
              </optgroup>
            ))}
          </Select>
        </div>
      )}

      <div className="tkq-foot">
        {todoIdle.length > 0 && (
          <button
            className="btn small"
            onClick={() => void enqueue(root, todoIdle, "end", false, runOnRunner(root))}
            title="Add every Todo task without an agent to the queue"
          >
            <Icon name="plus" size={12} />
            Queue all Todo ({todoIdle.length})
          </button>
        )}
        <span className="sb-spacer" />
        {confirmStop ? (
          <span className="tkq-confirm">
            Stop {running} running agent{running === 1 ? "" : "s"} now?
            <button
              className="btn small danger"
              onClick={() => {
                setConfirmStop(false);
                void stopAllNow(root);
              }}
            >
              Stop all
            </button>
            <button className="btn small ghost" onClick={() => setConfirmStop(false)}>
              Cancel
            </button>
          </span>
        ) : (
          <>
            {!paused && !s.runGoal && (
              <button className="btn small ghost" onClick={() => setAskGoal(true)} title="Start with end criteria">
                Run to a goal…
              </button>
            )}
            {running > 0 && (
              <button className="btn small ghost" onClick={() => setConfirmStop(true)}>
                Stop all now
              </button>
            )}
            {paused ? (
              <button className="btn small primary" onClick={() => setAskGoal(true)}>
                <Icon name="play" size={12} />
                Start queue
              </button>
            ) : (
              <button className="btn small" onClick={() => void stopAfterCurrent(root)}>
                <Icon name="pause" size={12} />
                Stop after this one
              </button>
            )}
          </>
        )}
      </div>
      {askGoal && <GoalDialog root={root} isolated={s.isolation === "worktree"} onClose={() => setAskGoal(false)} />}
    </div>
  );
}
