# Managing the queue with `tcon`

When the `tcon` command or the `tcon` MCP tools are available, use them for the run queue, plans and agents, and for creating, moving and commenting on tasks. Edit task files directly only for description and plan text.

- `tcon tasks list --status todo`, `tcon tasks get T-12`, `tcon tasks create "Title"`, `tcon tasks move T-12 review`, `tcon tasks comment T-12 "text"`
- `tcon queue add T-12 T-13 [--position end|front|priority]`, `tcon queue`, `tcon queue pause|resume`
- `tcon plan T-20 T-21` (planner agent), `tcon plan get`, `tcon plan approve <plan id>`
- `tcon agent start|stop|resume T-12`, `tcon agent status`, `tcon settings get|set maxAgents=3`
- Add `--json` for machine output. Queue, plan and agent commands need the tCon app open on the project (exit code 3 otherwise); task commands work without it. Deleting a task needs `--confirm T-12`.
- MCP tool names (the same operations): `tasks_list`, `tasks_get`, `tasks_create`, `tasks_update`, `tasks_move`, `tasks_comment`, `tasks_delete`, `queue_get`, `queue_add`, `queue_remove`, `queue_reorder`, `queue_pause`, `queue_resume`, `queue_stop_after_current`, `plan_create`, `plan_get`, `plan_approve`, `agent_start`, `agent_stop`, `agent_resume`, `agent_status`, `board_settings_get`, `board_settings_set`, `worktrees_list`, `worktrees_clean`, `skill_status`, `skill_update`. `tcon tools` lists them with their scope.
- When a `tcon` call or MCP tool fails or is missing, run `tcon doctor`: it checks the project, the skill version, `tcon` on PATH, the MCP registration and the app socket, and prints the fix for each problem.
- On a headless host (`tcon-host`, a phone or VM setup) the host updates itself: `tcon-host update --check` shows whether a newer release exists, `tcon-host update --apply` installs it and `tcon-host update --rollback` goes back one version (restart the host afterwards). The same over HTTP: RPC `host_update` with `{"action": "check" | "apply" | "rollback"}` and `host_info` (versions, update state); `host.update_available` and `host.updated` events announce it. An update restarts the host, but agents keep running in tmux. Don't apply an update while you are the agent that needs the host mid-task unless asked; with `--auto-update apply` the host waits for idle agents by itself.
