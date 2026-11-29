# Managing the queue with `tcon`

When the `tcon` command or the `tcon` MCP tools are available, use them for the run queue, plans and agents, and for creating, moving and commenting on tasks. Edit task files directly only for description and plan text.

- `tcon tasks list --status todo`, `tcon tasks get T-12`, `tcon tasks create "Title"`, `tcon tasks move T-12 review`, `tcon tasks comment T-12 "text"`
- `tcon queue add T-12 T-13 [--position end|front|priority]`, `tcon queue`, `tcon queue pause|resume`
- `tcon plan T-20 T-21` (planner agent), `tcon plan get`, `tcon plan approve <plan id>`
- `tcon agent start|stop|resume T-12`, `tcon agent status`, `tcon settings get|set maxAgents=3`
- Add `--json` for machine output. Queue, plan and agent commands need the tCon app open on the project (exit code 3 otherwise); task commands work without it. Deleting a task needs `--confirm T-12`.
