# Managing the queue with `tcon`

When the `tcon` command or the `tcon` MCP tools are available, use them for the run queue, plans and agents, and for creating, moving and commenting on tasks. Edit task files directly only for description and plan text.

- `tcon tasks list --status todo`, `tcon tasks get T-12`, `tcon tasks create "Title"`, `tcon tasks move T-12 review`, `tcon tasks comment T-12 "text"`
- `tcon dashboard [ROOT...]`: the cross-project overview (counts per column, what needs the user, running agents, attention list, paused/limited state, recent activity), the same data as the app's Dashboard and the web app's home screen
- `tcon queue add T-12 T-13 [--position end|front|priority]`, `tcon queue`, `tcon queue pause|resume`
- `tcon plan T-20 T-21` (planner agent), `tcon plan get`, `tcon plan approve <plan id>`
- `tcon agent start|stop|resume T-12`, `tcon agent status`, `tcon settings get|set maxAgents=3`
- `tcon notify` (which notifications the host sends), `tcon notify set agentFinished=false queueDrained=false`, `tcon notify test`. Agents blocked on a decision notify the user on their phone and desktop by themselves: set `agent: blocked` and ask; don't message the user another way.
- Heavy jobs: `tcon job [--label TEXT] -- <command…>` runs a build, test suite or install when a machine-wide slot is free (board setting `heavyJobs`, `tcon-host --max-heavy-jobs N`; 0 = no limit). It prints `waiting for build slot (held by T-12: cargo test)` while it waits and exits with the command's exit code. `tcon job status` (tool `jobs_status`) shows who holds the slots and who waits. `minFreeMemMb` keeps the queue from starting an agent when little memory is free (0 = automatic, -1 = off).
- Add `--json` for machine output. Queue, plan and agent commands need the tCon app open on the project (exit code 3 otherwise); task commands work without it. Deleting a task needs `--confirm T-12`.
- MCP tool names (the same operations): `tasks_list`, `dashboard_get`, `tasks_get`, `tasks_create`, `tasks_update`, `tasks_move`, `tasks_comment`, `tasks_delete`, `queue_get`, `queue_add`, `queue_remove`, `queue_reorder`, `queue_pause`, `queue_resume`, `queue_stop_after_current`, `plan_create`, `plan_get`, `plan_approve`, `agent_start`, `agent_stop`, `agent_resume`, `agent_status`, `board_settings_get`, `board_settings_set`, `worktrees_list`, `worktrees_clean`, `jobs_status`, `skill_status`, `skill_update`, `notify_settings_get`, `notify_settings_set`, `notify_test`. `tcon tools` lists them with their scope.
- When a `tcon` call or MCP tool fails or is missing, run `tcon doctor`: it checks the project, the skill version, `tcon` on PATH, the MCP registration and the app socket, and prints the fix for each problem.
