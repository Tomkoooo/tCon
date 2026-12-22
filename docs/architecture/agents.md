# Agents

**What you'll get:** how a task agent is started, what state it can be in, and who writes which field of a task file.

An agent is a Claude Code session with a prompt that follows the task protocol (`.tcon/PROTOCOL.md`). It runs in a terminal pane on the desktop or in a tmux session on a host.

## States

The task's `agent` field:

| State | Meaning |
| --- | --- |
| `idle` | No agent |
| `queued` | Waiting in the run queue |
| `planning` | A triage agent is writing a plan |
| `running` | An agent is implementing |
| `blocked` | The agent asked you a question |
| `interrupted` | The app or host restarted while it ran. The session can be resumed |
| `limited` | The account hit a usage limit. tCon resumes it after the reset |
| `done` | Finished, ready for review |
| `failed` | The agent gave up. The log says why |

```
idle -> queued -> planning | running -> blocked <-> running -> done
                        \-> limited / interrupted -> (resume) running
                        \-> failed
```

The `status` field (inbox, todo, in-progress, review, done) is the board column. The agent moves a card to `review`, you move it to `done`.

## Who writes what

| Field | Writer |
| --- | --- |
| `title`, description, `priority`, `labels` | You |
| `## Plan`, `## Progress log`, `## Verification`, `commits` | The agent, by editing the file |
| `status`, `agent`, `updated`, `branch` | The agent as the protocol says, and the engine when it reaps or resumes |
| `session`, `pane`, `worktree` | The engine that starts the agent (tCon or `tcon-host`) |

## Where the code is

| Part | Path |
| --- | --- |
| Prompts for work, plan and review agents | `crates/tcon-core/src/agent/prompt.rs` |
| Task parse and write | `crates/tcon-core/src/tasks/` |
| Git worktrees for agents | `crates/tcon-core/src/agent_worktree.rs` |
| Usage-limit and status parsing | `crates/tcon-core/src/limits.rs`, `osc.rs` |
| Session ids, transcript copy between accounts | `crates/tcon-core/src/sessions.rs` |
| Host runner (tmux, reaper, resume) | `crates/tcon-host/src/runner.rs` |
| Run-queue scheduler (modes, dependencies, file conflicts, streams) | `crates/tcon-core/src/agent/schedule.rs` |
| PTY sessions (ring buffers, event sink) | `crates/tcon-core/src/pty/` |
| Desktop engine commands | `src-tauri/src/agent_engine.rs` |
| Desktop run queue (launching), usage reserve | `src/tasks/`, `src/usageBudget.ts`, `src/autoSwitch.ts` |

## Host runner

Each host agent runs in a tmux session named `tcon-<project>-<task id>`. The task's `pane` field is `tmux:<session>`, so the host reaps only agents it started.
Every 30 seconds the host marks agents whose tmux session is gone as `interrupted` (planners: `idle`). On start it adopts sessions that still run.

The scheduling rules live in `tcon-core` (`agent::schedule`, the desktop asks it through the `agent_schedule*` commands; `scheduler.ts` is gone). The host pumps the run queue itself (`queue_pump`, plus after every queue change). Limits, reserve and account switching are still in the frontend.

Endpoints: [Host HTTP API](../host-api.md#agents).

## Moving the engine into the core (T-64)

Target: one engine in `tcon-core` that the desktop, `tcon-host` and the phone all drive. The window only renders and sends commands.

Engine-owned state per project: the run queue (ordered task ids), the settings (max agents, run mode, batch size, paused), and for each live agent its session id, terminal handle and worktree.

### Events

The engine emits these on the event stream (desktop: Tauri events, host: SSE):

| Event | When |
| --- | --- |
| `queue.changed` | Queue order, pause state or settings changed |
| `agent.state` | A task's `agent` value changed (carries task id, old and new state, reason) |
| `agent.started` / `agent.exited` | A terminal for an agent opened or closed |
| `agent.limited` / `agent.resumed` | A usage limit was hit, or the reset time passed and the session resumed |
| `agent.output` | Terminal output (ring buffer replay on subscribe) |
| `waiting.changed` | The "why isn't it starting" texts of queued tasks changed |
| `review.started` / `review.landed` / `review.landing_failed` | The review agent started on an integration card, landed it, or failed to land |
| `account.switched` | The host moved to the next Claude account after a limit |
| `stream.started` | The agent session of an approved plan's stream started (key `<plan>-<stream>`) |
| `queue.held` / `queue.released` | The usage reserve holds the queue back (reason, reset time, whether it continues by itself) / no longer does |

### Port order and status

| Step | Status |
| --- | --- |
| Prompts | Done in Rust (`agent/prompt.rs`) |
| Scheduler (`scheduler.ts`) | Ported (`agent/schedule.rs`, parity tests). The TS copy stays until the pump moves, because `agent.ts` still calls it |
| Queue pump, reaper, resume | Done for the host: `agent/pump.rs` (launcher and event-sink traits, tested with a fake) drives `schedule.rs`; `tcon-host` pumps after queue changes and every 30 s, emits `queue.changed`, `waiting.changed`, `agent.state`, `agent.started`, `agent.exited`, reaps and adopts on start. Plan streams too (`agent/plans.rs`, `StreamRef`; `pump.rs` runs `schedule_streams`, `AgentLauncher::start_stream`, and the next card of a stream takes over the open terminal). Open: desktop still uses `agent.ts`/`scheduler.ts` |
| Usage limits, reserve, account switch | Done for the host: `agent/limit_machine.rs` (hit, pause, resume), `tcon-host/src/limits.rs` (terminal scan, resume). `agent/budget.rs` is the pure port of `usageBudget.ts` and the rotation in `accountRotation.ts`, with tests. `agent/usage.rs` applies the reserve on the host: terminal usage warnings are remembered, `pump_gated` holds the queue ("next only" goes through) from the board's and global `agents.usageReserve*` settings. The host confirms a limit hit against Claude's transcript (`session_limit_state`). Account switch on the host: the desktop's accounts live in its own store, so the host has its own list, `agents.accounts` in `~/.tcon/settings.json` (Claude config dirs; the default account is always first). With the board's `autoSwitchAccount` on, a confirmed limit hit marks the active account limited, `next_account` picks the next one, new agents get `CLAUDE_CONFIG_DIR` of it, and limited agents continue there (`copy_session` + `claude --resume`; event `account.switched`). Not done: login checks for `usable`, waking at the earliest reset when every account is limited (they wait for the reset as before), and sharing the desktop's account list for rotation. A board pinned to an account (`agent/accounts.rs`, `~/.tcon/queue-accounts.json`, per machine) never rotates; usage warnings and limits are kept per account, and `bring_session` copies a session to the board's account before it is resumed. The desktop applies pins in `src/tasks/queueAccount.ts` and publishes its accounts to `~/.tcon/desktop-accounts.json` |
| Session tracking | `sessions.rs` is in Rust. Host agents get their session id from `--session-id`, so they need no tracker. `claudeSessionTracker.ts` (panes in the desktop) is open |
| Restore after restart | Done for the host: `agent/restore.rs` and `AppState::restore` (adopt, reap, resume with `resumeInterrupted: auto`). Desktop `store/workspace.ts` is open |
| Review agent (`review.ts`) | Done for the host: `agent/review.rs` (candidates, card, prompts, landing, waking, auto mode and review runs with the 20 s collection delay; `agent/ship.rs` for the round limit (`reviewRound` frontmatter), run end and the ship agent; `ReviewOps` trait, fake in tests), driven by `AppState::pump`; events `review.started`, `review.landed`, `review.landing_failed`. Open: watching an opened pull request until it merges (`landing.ts`), desktop still uses `review.ts` |
| PTY session manager with `EventSink` and ring buffers | Open |

Host model: `agent/model.rs` reads `claude.model` and `claude.projectModels` (`{"<project root>": "opus"}`) from `~/.tcon/settings.json`; host agents (work, stream, review, resume) start with `--model <x>` unless it is `default`.
| Scheduler (`scheduler.ts`) | Done: `agent/schedule.rs` (parity tests); `scheduler.ts` is deleted and the desktop calls `agent_schedule`, `agent_queue_preview`, `agent_schedule_streams`, `agent_plan_meta`, `agent_insert_queue` |
| Queue pump, reaper, resume | Done for the host: `agent/pump.rs` (launcher and event-sink traits, tested with a fake) drives `schedule.rs`; `tcon-host` pumps after queue changes and every 30 s, emits `queue.changed`, `waiting.changed`, `agent.state`, `agent.started`, `agent.exited`, reaps and adopts on start. Open: plan streams on the host. The desktop `pumpQueue` (`agent.ts`) still launches agents in its own terminals, but every start decision comes from the engine |
| Usage limits, reserve, account switch | Done for the host: `agent/limit_machine.rs` (hit, pause, resume), `tcon-host/src/limits.rs` (terminal scan, resume). `agent/budget.rs` is the pure port of `usageBudget.ts` and the rotation in `accountRotation.ts`, with tests, but nothing calls it yet: the host has no accounts. `autoSwitch.ts` (switching the active account) is open |
| Session tracking | `sessions.rs` is in Rust. Host agents get their session id from `--session-id`, so they need no tracker. `claudeSessionTracker.ts` (panes in the desktop) is open |
| Restore after restart | Done for the host: `agent/restore.rs` and `AppState::restore` (adopt, reap, resume with `resumeInterrupted: auto`). Desktop: `agent.ts` `offerResume` keeps its own flow (it also handles interrupted cards without a session, which `restorable` skips) |
| Review agent (`review.ts`) | Open |
| PTY session manager with `EventSink` and ring buffers | Done: `tcon-core/src/pty` (`PtyManager`, `PtySink`, `Ring`); the desktop plugs Tauri events and a channel into it. The host still uses tmux (optional backend), no host launcher on `PtyManager` yet |
