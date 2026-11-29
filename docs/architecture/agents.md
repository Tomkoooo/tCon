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
| Desktop run queue, scheduler, usage reserve | `src/tasks/`, `src/usageBudget.ts`, `src/autoSwitch.ts` |

## Host runner

Each host agent runs in a tmux session named `tcon-<project>-<task id>`. The task's `pane` field is `tmux:<session>`, so the host reaps only agents it started.
Every 30 seconds the host marks agents whose tmux session is gone as `interrupted` (planners: `idle`). On start it adopts sessions that still run.

The desktop run queue (scheduler, limits, reserve, account switching) is still in the frontend. The host starts, stops and resumes agents on request but does not pump a queue yet.

Endpoints: [Host HTTP API](../host-api.md#agents).
