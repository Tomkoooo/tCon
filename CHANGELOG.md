# Changelog

All notable changes to tCon are listed here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and tCon uses
[Semantic Versioning](https://semver.org/) with `-alpha.N`, `-beta.N` and `-rc.N` prereleases.
Each release's section becomes its GitHub release notes.

## [Unreleased]

### Added

- **Phone app, run queue:** stop all running agents, queue every idle Todo card, add a card from any column at
  the end, the front or by priority, start or continue a waiting task now, and keep a task for the time window.

### Fixed

- **Phone app, run queue:** a device without the Terminal scope no longer shows buttons that only failed, and the
  reorder and remove buttons are spaced apart.

### Changed

- **New boards run through to the main branch by default:** the review agent is on `auto`, verified work is
  pushed to the base branch instead of opening a pull request, and the ship agent runs afterwards. Boards
  that already have these settings saved keep them. Change them in the Run queue settings.

## [0.4.0-alpha.8] - 2026-12-22

Queues that run by themselves: give a run a goal, follow the final review, hand tasks to your host and tie a
project to one Claude account. Update the desktop app and `tcon-host` together: both need this release.

### Added

- **Role agents** (Settings → Claude, off by default): eight specialist agents adapted from ECC (MIT), such as
  security reviewer, test-first and docs. Give a card a **Role** (drawer, or `tcon tasks update ID --role security`)
  and its agent hands that part of the work to the matching specialist. Some run on Opus and use more tokens.
- **Run the queue until a goal**: Start queue (desktop and phone) takes an optional "Done when…" text. The queue,
  the review agent and a ship agent run until it is met; cards stay in Review until the ship agent confirms, then
  move to Done. Two ticks, off by default, let the ship agent merge and push, and deploy.
- **Send to host** moves queued or running tasks to the host with their branches, without pushing to your git
  remote (`tcon agent send`). A running agent commits and stops first.
- Cards, queue rows, the task drawer, the dashboard and the phone app show whether a task runs on the host or on your
  computer.
- Boards synced with a host have a **Run on** choice (this computer or the host) in the Run queue, `tcon queue add --runner host`, and a **Take over** confirmation for work stuck on a dead machine.
- Workspace sync for projects that aren't git repositories: `tcon sync workspace status|push|pull` (and buttons in
  Settings → Sync) copy their files to your host and bring back what it created, without overwriting anything.
  Nested repositories are cloned on the host from their remote, and unpushed work in them is reported.
- The host keeps your projects' code current: it fetches them every 15 minutes (`--fetch-every`) and before an agent
  starts, and fast-forwards them. Uncommitted or unpushed work is never touched; you get a notification when a project
  can't be updated or fetched, and `tcon code` on the host and the phone app's Projects screen say why.
- Settings → Claude integration shows the state of the CLI socket, with a **Restart socket** button.
- Phone app: a **Run queue** screen per project shows what starts next and why it waits. Move tasks up
  or down, remove or add them, stop after the current ones or resume, start just the next one, and set
  how many agents work at a time.
- **Tie a run queue to one Claude account**: pick **Claude account** in a project's Run queue and all its agents run on it, while other projects keep using the active account. A pinned board never switches accounts; at a usage limit, or when the account is logged out, its queue waits. On `tcon-host` (and from any terminal) use `tcon queue account <name>` or the `queue_account_set` tool.
- You can follow the review: the top of the Review column and each card there say what happens next (which tasks
  the review waits for, in review, waiting for fixes, waiting for merge, or which review card holds it). Agents
  read the same with `tcon review status`.
- A button on a board card opens the chat of its running or review agent. When a card says it is working but has
  no terminal here, the card's details say where it runs, or offer Resume.

### Changed

- Updated bundled libraries (encryption, hashing, randomness, the web server and Tauri 2.13). Sync files
  exported by earlier versions still open.
- Model routing: the heavy-work agent (`tcon-heavy`) now runs Opus at `xhigh` effort instead of the model's default.
- A project without a git remote now matches the host's folder of the same name by itself; `--by-name` is no
  longer needed. A folder that isn't a git repository says so instead of just showing `not-on-host`.
- Automatic review and Start review now do one final review, once no task is queued or being worked on, instead
  of one per batch of finished tasks. Its card is titled "Final review" and sits at the top of In Progress.

### Fixed

- Starting tCon again while it is already running now shows its window instead of opening a second app.
- `tcon review start|stop` and `tcon ship` now run, instead of opening a second app or failing with "unknown command".
- A task queued for the host no longer also starts on your computer, and opening the app while the host works a queue no
  longer starts a second one. Each queued or running card belongs to one machine, and auto-pickup, inbox planning, review
  and ship run on one machine only. Update the host to the same release as the app.
- Project search works with git older than 2.38 (it failed with "unknown option max-count").
- `tcon job -- <command>` passes the command's own options through instead of failing with "needs a value".
- The "run queue finished" notification no longer arrives while cards of a plan (or cards waiting for a usage
  limit) are still to be worked on, or when a single agent finishes and nothing had been waiting in the queue.
- Agents whose process died (an app or host restart) no longer stay "running": the card turns "interrupted" within a few minutes and can be resumed.
- On a machine running `tcon-host`, `tcon agent resume` and the other agent and queue commands (also over MCP) work instead of failing with "needs-app".
- The `tcon` command and MCP server no longer lose their connection to the open app. A mistyped `tcon` command, a bare `tcon` in a terminal or a second tCon window used to take over the app's socket and leave it dead until you restarted the app. Unknown commands now print an error, a second window leaves the socket alone, and the socket repairs itself within a few seconds.
- Phone app: swiping in a terminal now scrolls back through its output (needs the updated host).
- A review card whose pull request is open now reads "Waiting for merge", not "Waiting for fixes".
- The desktop app no longer starts its own review on a project that lives on a host.

### Security

- Updated a bundled JSON library with three known vulnerabilities (serde_json 1.0.157).

## [0.4.0-alpha.7] - 2026-12-19

### Added

- The editor colors many more languages (Go, Java, C/C++, PHP, SQL, YAML, TOML, shell, Dockerfile, Swift,
  Kotlin, Ruby, Vue and others, plus code blocks in Markdown) using your color theme.
- Coding comforts in the editor: Tab indents, indentation is detected per file and shown with guides, and
  a status bar shows line, column, indentation and language.
- **Start on host**: a button on a card (and `tcon sync start T-12`) syncs the board and runs the agent on your host, warning about unpushed work.
- New projects with a board and a git remote are added to the connected host by themselves (Settings → Sync).
- The desktop now notifies you about agents running on the host, and when the host stops answering.
- Phone app: a bottom navigation bar, and **Done** / **Move all to Done** for cards in Review.
- Code graph, off by default and switched on per project under Project Settings: Claude looks code up
  in a local graph (built by graphify, no LLM) and only reads through the project when that isn't
  enough. The same place compares tokens per session with and without it.
- Scheduled tasks: set a time window (days and hours) and queue less important tasks for it. When the window
  closes, agents are told to commit and note their progress, then stopped; the same sessions continue in the
  next window. Agents use `tcon queue add --scheduled`. A project on a host follows the host's clock (update
  the host too).
- Start review on the Review column: one run that checks every finished card, sends failures back to Todo
  and keeps going, including cards that arrive meanwhile, until each is Done or sent back. Agents start it
  with `tcon review start`.
- Ship agent: once no card is in progress or in review, it checks everything together and follows GitHub
  (Ship on the Done column, `tcon ship`, or the Ship after review setting). It never pushes or releases by itself.
- Review rounds setting (default 3): a task that keeps failing review is blocked for you.
- Model routing to save tokens: Claude sessions hand broad searches and mechanical edits to Haiku
  agents, keep normal work on the current model, ask before using Opus for heavy work, and let agents
  pass long results through files. On by default; turn it off under Settings → Claude → Model routing.
- Clicking a desktop notification brings tCon forward at the project it came from and opens the
  terminal that needs you, or the task’s card when that terminal is no longer open.

### Changed

- "Needs you" now means blocked or failed agents only. Cards in Review are counted apart, and old review and inbox cards no longer show as needing attention.
- Phone app home screen redesigned: what waits for you first, quiet projects folded away.
- A project tab moves under **Inactive** 30 minutes after the last thing done in it: typing in a
  terminal, editing a file, a Claude session starting or finishing, a commit or other git change, or a new
  terminal. Opening or switching to a project and terminal output no longer count. A finished session you
  haven't looked at no longer keeps its project listed.

### Fixed

- Unsaved editor changes are no longer lost when you switch project or move a tab to another group:
  the text, undo history, cursor and scroll position stay. Quitting or installing an update with
  unsaved files now asks first.
- Board sync missed boards created after their project was opened, and projects you had closed.
- The phone app did not show projects added to the host while it was open.
- The review agent checks each task against its own text, tries the change and adds tests, not only the diff.
- Review and ship agent terminals, and those of cards a review moved to Done, close even while you're viewing them.
- Tasks the review agent sends back to Todo are now restarted automatically like its fix tasks.
- Sessions moved to another Claude account no longer stop at "This session belongs to another account".
  With two or more accounts they continue on the new one, so automatic account switching works unattended
  again. Restart terminals that are already open to pick this up.
- ⌘-click in terminals now also opens file names without a folder (`README.md`, `App.tsx:12`).
- ⌘-click on a relative path from a task agent finds the file in the agent's worktree, not only in the
  main checkout.

### Fixed

- The Run queue panel now closes when you click outside it.
- Plans with nothing left to do (every task in Review or Done) are folded under **Finished plans** in
  the Run queue panel, and can no longer be approved by mistake.
- A card moved to Done while queued no longer shows in the run queue or its count.

## [0.4.0-alpha.6] - 2026-12-06

### Fixed
- **tCon crashed on launch** when a terminal printed a web link right after a symbol such as `⧉` (Claude Code's IDE marker). Restored Claude terminals redrew that text on every start, so the app could not be opened. Fixed.

## [0.4.0-alpha.5] - 2026-12-04

### Added
- **Live board sync with a host.** Settings → Sync → Board sync with a host connects this tCon to a `tcon-host` (address and token are checked first). From then on the boards of your open projects sync by themselves: a change here reaches the host and the phone app within seconds, and changes made by the host's agents show up here right away. The status bar shows whether the boards are in sync, syncing, offline or have conflicts, and the settings list each project with **Sync now**. Turn it off with **Live sync**.
- **Clickable file paths in terminals.** ⌘-click a path Claude prints to open it in the editor (at its line), also files in Claude's temp folder and long paths broken over several lines.
- **Select several files in the Explorer and act on them.** ⌘-click and ⇧-click select, and the right-click menu has New File, New Folder, Rename (F2), Duplicate, Move to Trash (⌘⌫), Copy Path, Copy Relative Path and Reveal in Finder. Dragging a selected row drags the whole selection into a folder, onto a terminal or out to other apps.
- **Images and PDFs open in the editor.** Images show in a viewer with fit and zoom, PDFs page by page with selectable text, and SVG files get a preview next to their text. Other binary files show their size and type with Reveal in Finder instead of "not shown".
- **Find in a terminal** with ⌘F (next, previous, match case, regular expressions).

### Changed
- **Board sync works over HTTPS.** `tcon sync connect` now takes the host's `https://` address, the same one the phone app opens (for example Tailscale Serve's), so no extra plain-HTTP port is needed. `http://` addresses keep working.

### Fixed
- Terminals in the phone app no longer swap places when two were opened in the same second.
- **Links from Claude open.** Clicking a link Claude printed asked "are you sure" and then did nothing; web links now open in your browser right away.
- **Agent cards no longer stay on "Needs you" or "Blocked" after you answer.** Answering a permission prompt or a question in the agent's terminal (Enter, or a number on a permission prompt) clears "Needs you" right away, and a card the agent marked Blocked goes back to running as soon as Claude reports it is working again, even when its reply is short. Failed and usage-limited agents you continue by hand in their terminal show as running again; the queue's usage-limit pause still lasts until the reset.

## [0.4.0-alpha.4] - 2026-12-01

### Added
- **Host mode: control this tCon from another device** (alpha). Settings → Remote lets your phone, another computer or a web page use this tCon over loopback or your Tailscale network (LAN stays off until tCon's own encrypted channel exists). It is the same server as `tcon-host`, run inside the app: devices see the projects open in the window, and tasks they start run in this window's run queue and terminals. Pair a device once with a one-time link and pick what it may do (view boards, manage tasks, or follow and type into agent terminals); revoke it or **Disconnect all** any time. The status bar shows who is connected, the phone web app can sign in with the access token, and an option keeps the computer awake while agents work. Off by default.
- **Pair the phone app with this tCon** (alpha). The phone web app can now sign in by pairing: scan the QR code from Settings → Remote with the camera (or paste the link), approve the device on the computer, and the phone keeps its own key, so no token is typed or stored. It asks again only if you revoke the device. Pairing needs the page to be served over HTTPS (`tailscale serve`).
- **Answer a blocked agent from the phone.** The "Needs you" cards have Yes / No / a typed message next to the last terminal lines. Needs a device paired with the Terminal scope and the desktop app running that agent's terminal.
- **Remote workspace: open a project that lives on another tCon** (alpha). Settings → Remote hosts (or "Remote: Connect to Host…") pairs this computer with a tCon in host mode; then **Open project…** opens one of its projects in a tab here. Files, source control, search and the board work as if the project were local, and starting or stopping a task runs the agent on the host. Claude sessions and terminals stay on the host: with Terminal access you see its agents' recent output and can save files. The tab and status bar show the host, its connection state and latency; a lost connection reconnects by itself. Not yet: new terminals on the host, git changes and new files from here, and the built-in browser reaching the host's `localhost`.
- **Notifications from host agents on your phone, web app and desktop.** When an agent on the host needs you, finishes, fails, is interrupted, hits a usage limit or the reserve, or the run queue stops or empties, the phone app (and the same app in a desktop browser) shows a notification, even with the phone locked and the app closed (Web Push; on iPhone the app must be on the Home Screen). Tapping it opens the card. Turn it on in the phone menu → Notifications; choose the kinds and quiet hours per device. The wording and kinds are the same as the desktop's, and each kind can now be switched off in Settings → Notifications. Agents can read and change the host defaults with `tcon notify` and send a test with `tcon notify test`.
- Small-host mode: `tcon job -- <command>` runs builds, tests and installs one at a time across all agents and projects on a machine (board setting "Heavy jobs at a time", host flag `tcon-host serve --max-heavy-jobs N`). Agents on a limited host start with low CPU priority and a smaller build and Node memory footprint, and the queue starts no new agent while little memory is free ("Memory guard"). `tcon job status` shows who holds a slot and who waits. The host ships a `tcon` command for its agents.
- **Dashboard on the phone and in the browser.** The web app now opens on the cross-project dashboard: what needs you, agents working, what needs attention, a card per project with its cards per column, and recent activity. Every figure is a link to the cards it counts. It shows the same numbers as the desktop Dashboard, because both now come from one implementation. Agents get it as `dashboard_get` (`tcon dashboard`).
- **Themes on the phone**: the web app has a Settings screen (menu → Settings) with the desktop's built-in themes and **System**, which follows the phone's light/dark mode. The choice is saved per device; until you pick one, the phone uses the host's desktop theme. The browser and status bar color follow the theme. New read-only `GET /api/appearance` on `tcon-host`.
- **Command palette** (⇧⌘P): search every tCon command by name and run it; each row shows its keyboard shortcut, recently used commands come first.
- **The host and the phone app update themselves.** Releases now include `tcon-host` for Linux (x86_64, arm64) and macOS and the phone app, with checksums. `tcon-host serve --auto-update notify|apply` (default `notify`) checks every 6 hours; with `apply` it installs inside `--update-window` (say `03:00-05:00`) once no agent is working, keeps the old version, and restarts, while agents keep running in tmux. `tcon-host update --check|--apply|--rollback` does it by hand, and the host API has `host_info`, `host_update` and `GET /api/info`. The installed phone app notices a newer version on the host and reloads itself (or offers a **New version** banner while you are typing). New `deploy/host` installers set the host up on a Mac or a Linux VM without Docker.
- **Two-way board sync between a local tCon and a host.** `tcon sync connect http://host:8787` once, then `tcon sync now` (or the `sync_now` tool) keeps tasks, plans, reviews and the column order the same on both sides without copying files. Cards edited on both sides are merged key by key and the progress logs are combined; if both sides changed the same text, both versions stay on the card between visible markers (`tcon sync resolve T-12 mine|theirs|both`). Task numbers created while offline are renumbered when they clash with the host's, and `depends` follows. Projects are matched by git remote, so different folders on each machine are fine. `.env` files, credentials, Claude sessions and build output are never sent, and a terminal pane, worktree or session id stays on its own machine. `tcon sync` shows in-sync / pending / conflicts / offline. (The desktop sync chip and background sync are not part of this release yet.)
- `tcon-host`: `sync_manifest`, `sync_pull`, `sync_push`, `sync_status` and `projects_match` commands.
- **Full remote control from the phone app.** Open a shell or start a Claude session (continue an earlier one, pick the model and account) in any project on your host, with a real terminal in the browser and a key bar for Esc, Tab, Ctrl, arrows, Shift+Enter and paste. Terminals live in tmux, so closing the page never stops them and any device can reopen the same one. A card's Open terminal button and the Terminals screen of each project work without ttyd. When an agent asks for permission, the card and Needs you show Allow and Deny buttons, plus a box to answer or send a follow-up.
- `tcon-host`: `term_open`, `term_list`, `term_close`, `term_send`, `agent_prompt` and `agent_answer` commands and a terminal WebSocket (`/api/term/ws`); idle terminals are closed after 24 hours; `--no-terminals` turns it all off.

- **Servers can run agents on a project from your account without keeping a copy.** `tcon projects add https://github.com/org/repo` on a `tcon-host` machine serves the repository: tCon clones it when an agent starts, the agent pushes its work, and the clone is deleted 30 minutes after the last agent ended (`--checkout-ttl`). A clone with uncommitted, unpushed or stashed work is never deleted, and the board stays on the server. `tcon checkouts` shows each clone and why it is kept. Settings → Sync now carries each project's git remote and offers to clone projects missing on another device.

### Changed
- The desktop Dashboard now gets its numbers from `tcon-core` (the same code the host and `tcon dashboard` use) instead of computing them in the window.
- **The phone app feels live.** Changes from other devices and agents appear within a second without reloading, and after a dead spot, airplane mode or a locked phone the app catches up on what it missed by itself. Moving, editing and adding cards and starting or stopping agents show on screen at once and are undone with a message if the host refuses. A dot in the header shows the connection (live, reconnecting, offline since …), the last boards open instantly from the phone's cache, and a running agent's card streams its output and shows how long it has been running.
- `tcon-host`: events now carry ids and the host replays missed ones when a client reconnects with `Last-Event-ID` or `?since=` (or sends `resync`); new `agent_watch` command and `agent.output` event for live agent output.
- On `tcon-host`, planning agents now count against "Agents at a time" like work agents.
- The phone/web app has its own icon, the tCon mark with an orange "remote" badge, and is named "tCon Remote", so on a Dock, home screen or browser tab you can tell it apart from the desktop app. It also gets a maskable icon for Android home screens and a proper Apple touch icon. Installed copies pick it up after the next reload (reinstall if the old icon stays).
- **Dashboard in the activity bar**: a Dashboard button opens the cross-project dashboard (or brings back its tab) from any project, with a badge counting the tasks that need attention (orange when one is urgent). Press **⇧⌘H** to open it from the keyboard. Right-click the button to move it among your pinned web apps or hide it; show it again from the Layout menu or Settings → Dashboard. An open dashboard tab comes back after a restart like any other tab.

## [0.4.0-alpha.3] - 2026-11-29

### Changed
- `tcon-host` now runs approved plan streams (one agent session and worktree per stream, phase by phase), holds the queue while your usage reserve is exceeded, and only treats a limit message as a real limit when Claude's transcript confirms it. It also runs the review agent (integrates tasks in Review, lands verified work), starts agents with the model from `claude.model` / `claude.projectModels` in `~/.tcon/settings.json`, and can switch to the next account listed in `agents.accounts` when a board has automatic account switching on.
- The run queue now asks the same engine that runs on `tcon-host` which tasks and plan streams start, and why the others wait. Behavior in the app is unchanged. Terminals moved to the shared core with a scrollback buffer per session, a step towards agents that keep running with no window open.

## [0.4.0-alpha.2] - 2026-11-29

### Added
- **`tcon` command-line tool and MCP server**: Claude sessions can manage tasks, the queue and agents. `tcon tasks list`, `tcon queue add T-12`, `tcon plan T-1 T-2`, `tcon agent status` and the MCP tools work from any terminal or Claude session. Install the command and add the MCP server to every Claude account in Settings → Claude integration. Task commands also work while tCon is closed; queue, plan and agent commands need the app. Every call is logged to `~/.tcon/agent-actions.log`.
- **Windows builds** (alpha): an NSIS installer that updates itself like the other platforms. Terminals start PowerShell 7, Windows PowerShell or `cmd.exe` (or the shell in the `terminal.shell` setting), agents and worktrees use PowerShell syntax, and node_modules is shared into worktrees with a directory junction. The installer is unsigned, so SmartScreen asks for "More info, Run anyway".

### Changed
- Claude's session hook now runs `tcon --hook session-start` from a settings file instead of a shell one-liner, so session tracking works on every OS.
- **`tcon doctor`**: checks that the project, the tcon-tasks skill, the `tcon` command, the MCP registration and the app are reachable for Claude, and prints the fix for anything that isn't.
- `tcon-host` now runs the agent queue: tasks you queue start by themselves as the board's agent limit, run mode, dependencies and pause allow, also when no window is open (new `queue_pump` command). When an agent hits a Claude usage limit the host pauses the queue and continues the agent after the reset; after a restart it adopts running agents and resumes interrupted ones if the board is set to resume automatically.

## [0.4.0-alpha.1] - 2026-11-29

### Added
- **Sync (settings, keybindings, project list, profile names)** in Settings → Sync: export an encrypted text with a passphrase and import it on another device. No server or account; Claude sessions, credentials and profile environment values are never included.
- **Phone web app (experimental).** A mobile-first web app (PWA) for `tcon-host`: browse your projects, work the board one column at a time (swipe or tap), read cards with their plan, log and verification, create and edit cards, start, stop and resume agents with a live view of their last terminal lines, and see everything that needs you (blocked agents, cards in Review) in one place. Install it to the home screen; cards move live as agents work. Build it with `npm run build:pwa` and serve it with `tcon-host serve --web dist-pwa`. Sign-in is the host token for now, stored only on that device.
- **Headless host (experimental).** `tcon-host serve` runs without the desktop app (for example in a container) and lets other devices work your boards over HTTP: list projects, create, edit and move cards, and start, stop and resume Claude agents, which run in tmux sessions and keep going when nobody is connected. Changes are pushed live as Server-Sent Events. Access needs the token from `tcon-host token`; keep the server on localhost or Tailscale. See `docs/host-api.md`.
- **Dashboard across all projects** (Tasks: Open Dashboard, or "Dashboard" in the ⌘O project switcher): open tasks, agents working, stuck agents, throughput per week and median cycle time, plus a list of what needs attention (blocked or failed agents, stale in-progress tasks, cards waiting for review, an untriaged inbox). Click a row to jump to the card. Open and recent projects are included; the "stale after" days are in Settings → Dashboard.
- **Drag and drop in the file tree:** drag files and folders onto a folder to move them (⌥ to copy, with Undo), drop files from Finder into a folder to copy them in, and drag rows out of the window into Finder or other apps. Dragging a row onto a terminal pastes its path. Nothing is ever overwritten: a name clash becomes "name copy".
- **tCon Brand theme**, built from the new logo colors (navy, orange, crimson and sky blue). Pick it in Settings → Appearance.
- A container image for running tCon's agent tools (Claude, git, Rust, Node) on a server, reachable over Tailscale from a phone. See `deploy/devbox/README.md`.
- **Claude integration panel** (Settings → Claude integration): the tcon-tasks skill version for every Claude account (✓ current, ⚠ old, ✗ missing), with **Update all**, **Check now** and **Repair links** for accounts whose shared folders (skills, CLAUDE.md, settings…) aren't linked to `~/.claude`. It also lists leftover account folders you can remove, and copies the skill into a project's `.claude/skills` for cloud sessions. The status bar shows "Skill update" when something needs attention; the command palette has **tCon: Update Claude Integration**.
- The devbox image now runs `tcon-host` and the phone web app behind `tailscale serve` (app on `/`, terminal on `/term`), restarts the host if it dies, and lets the app's "Open terminal" attach to an agent's tmux session. The host and web app can be updated from the box without rebuilding the image.

### Changed
- Agents start with much shorter prompts and read only the protocol file for their job (work, plan, review) instead of the whole protocol, saving input tokens on every launch. Reinstall the skill from the board menu to get the new files.
- The Help page (F1) is up to date: a new **What's new** section, and help for usage reserve and the 5-hour usage chip, phased plans, the review agent, worktrees per task, adding tasks to the queue, pinned web apps, bookmark folders, the agent banner, offline pause, the tCon Brand theme and the app icon choices, with the correct setting names.
- **Branches & worktrees view** (board ⋯ → Branches & Worktrees…). Lists every task worktree and `tcon/*` branch of the project, locally and on GitHub, with its size, whether it is merged, uncommitted changes and the last commit. **Clean merged** removes merged work in one click (worktree, local branch and the branch on GitHub) and never touches unmerged or uncommitted work. Removing unmerged work asks you to type the branch name. Leftover folders from older versions show up there too. If your CI runs on a push to every branch, the view warns you.
- **Planning groups tasks into phases and streams.** Planning several tasks at once now produces a plan: phases that run one after another, and inside each phase streams that can run in parallel. Each stream is one branch and one git worktree, worked by one agent session that does its tasks in order, in one go, so related work stays in one small pull request instead of many branches merged afterwards. Approve the plan in the Run queue panel to queue it. Run mode, batch size and the isolation switch are gone from the Run queue panel for planned work (a stream always gets its own worktree); boards that still use an old run mode keep it for tasks without a plan.
- Agent worktrees take far less disk space. With **Share dependencies** on (Run queue panel, renamed from "Share node_modules"), pnpm projects install from the pnpm store (fast, almost no extra space), other projects link the main checkout's `node_modules` as before, and Rust builds share one build folder per project in `~/.tcon/cache` instead of a full `target/` in each worktree.
- tCon's own CI runs once per change: on pushes to `main` and on pull requests (drafts once they're ready for review). Before, every pushed branch with a pull request ran it twice. Changes that only touch docs or the task board don't run CI.
- New app icon: the navy folder with the orange tab and the crimson prompt. It is the default in the app bundle, the Dock and the README. The old icon stays available as "Previous" in Settings → Appearance → App icon.
- The Classic, Light and Graphite app icon variants, the menu bar (tray) icon and the window favicon now use the new logo too.
- Same look and wording on the desktop and the phone app: shared design tokens, one set of agent status labels (a blocked agent is now "Needs you" everywhere) and hover texts on the phone's status badges.
- Renamed: "Start Claude" on a task is now "Start agent" ("Run Claude again" → "Run agent again", "Start Claude on T-1?" → "Start the agent on T-1?"), "Stop after current" → "Stop after this one", and the phone's "Start" / "Stop" / "Resume" are "Start agent" / "Stop agent" / "Resume agent". See `docs/guide/glossary.md`.
- The phone app uses the same type and spacing scale as the desktop, and animations are switched off everywhere when the system asks for reduced motion.

### Fixed
- Switching Claude accounts no longer empties the moved sessions' conversations; they resume where they left off. A session whose conversation is missing now falls back to continuing the folder's latest one instead of opening blank.
- The review agent no longer reviews the same tasks again and again when it lands work as a pull request. The review card now stays in Review until the pull request is merged, which moves its tasks to Done, or closed. While it is open, auto review doesn't start another integration, and auto review never takes a task that a review already verified or that was reviewed twice without landing. The Integrate button can still review such a task again.
- The tcon-tasks skill is now installed for every Claude account and kept up to date: tCon checks it at every start (so after each app update), replaces older copies and leaves copies from newer builds alone. Turn off **Keep the tcon-tasks skill installed** to only update existing copies. New accounts always share `~/.claude/skills`.
- Agents working in their own git worktree are now told to delete the builds they make for testing (`target/`, `dist/`, …) once their checks have run, so worktrees no longer fill the disk. Reinstall the tcon-tasks skill to pick up the instruction there too.
- Agents are no longer marked as usage-limited, and the run queue no longer stops, because limit text appeared in a terminal (an agent reading code, logs or a task about usage limits). tCon now only reacts to Claude Code's own limit notices and checks the session's transcript to confirm the conversation really stopped before it pauses or switches accounts. A limited agent whose terminal is still working is not sent "Continue" again.
- The usage reserve no longer holds the queue back on usage figures tCon misread from such text (e.g. "Weekly 92%" while 19% was left). Limit and usage records saved by earlier versions are cleared once. The Run queue panel shows the current usage reading next to the reserve, or "No reading yet" when Claude hasn't printed a usage warning and the reserve can't act.
- ⌘O (Switch Project) no longer turns the window blank with no way out except quitting; it opens the project switcher. "Tasks: Import Notes…" had the same problem and is fixed too.
- Escape now closes the ⌘P / ⇧⌘F / ⌘O pickers even when the terminal or editor still has focus, and a picker that fails closes itself instead of blanking the app.
- A task card no longer stays on Needs you / Blocked after you answer the agent and it carries on.
- Shift+Enter in a terminal starts a new line in Claude Code again instead of sending the prompt.
- **Task worktrees and branches are removed after their pull request is merged.** tCon now watches the pull request a task or review agent opened (every 2 minutes and on start). When it merges, the cards move to Done, the main checkout's branch is fast-forwarded (if it has no uncommitted changes), and the worktrees and the local and remote `tcon/*` branches are deleted. A pull request closed without merging blocks its cards. Turn this off with **Clean up merged task branches** (Settings → Claude); it also cleans up merged worktrees left over from before when a board loads.
- **Remove worktree** no longer says a branch "isn't merged" when it was merged on GitHub but your local branch is behind: tCon fetches first and also recognizes squash merges.
- Color swatches and the custom color picker have labels for screen readers; the status bar's agent stop button is labelled "Stop agent".
- Modal backdrops, commit avatars and editor badges use theme colors instead of fixed black and white.

## [0.3.0-alpha.2] - 2026-11-28

### Added
- **5-hour usage always visible.** The account chip in the header now shows the 5-hour usage together with its reset time ("5h 62% · resets 15:00") whenever a 5-hour window is running. The weekly usage is shown next to it, or on its own while no 5-hour window has started; turn the weekly part off with **Show weekly usage** (Settings → Tasks, next to the usage reserve). The tooltip says when each value was last seen.
- **Usage reserve for automation.** Set how much of your Claude 5-hour and weekly limit the run queue may use (Settings → Tasks, or per project in the Run queue panel): once usage gets within the reserve (e.g. keep 20% free), no new agents start and running ones finish, so you keep something for yourself. With **Continue after the reset** the queue starts again by itself when the limit resets; the Run queue panel shows "Paused for the usage reserve · resumes 15:00". It relies on the usage warnings Claude prints, so nothing is held back until one has been seen.
- **Phased plans for several agents.** When you plan several tasks together, Claude now splits them into phases (what runs in parallel, what waits for what), marks tasks that change the same component with `Conflicts-with:` and proposes a branching strategy, and writes an overview to `.tcon/plans/`. The run queue starts phase 1 before phase 2, never runs conflicting tasks together in Parallel-safe mode, and shows a "Phase 2 · after T-9" badge on each queued task. Reinstall the tcon-tasks skill to pick up the new instructions.
- **Review agent** for tasks done in their own worktree. Turn it on in the Run queue panel (Review agent: Manual or Auto). Select Review cards and choose **Integrate with review agent** (or let Auto start it when tasks arrive in Review): tCon merges their `tcon/T-n` branches into one integration branch, and a Claude agent reviews the diffs and runs the project's checks. If something fails it creates fix tasks (or puts the original task back in Todo), optionally starts them automatically, waits for them to come back to Review, then continues. When everything passes, tCon lands the result as a pull request or, if you chose **Push to base**, pushes it to the base branch (never forced) and moves the tasks to Done. The agent itself never pushes.

### Fixed
- **Run queue settings scroll.** In a small window the Run queue panel can now be scrolled, so every setting is reachable; the header and the footer buttons stay in place.
- A task that depends on another task now starts from that task's branch. Before, an agent working in its own worktree started from the main branch, so code from a dependency that was still in Review was missing and the agent got stuck. With several dependencies they are merged together (a conflict between them is reported and the task doesn't start). **Merge** now refuses to land a task before the tasks it depends on and tells you which one to merge first. Reinstall the tcon-tasks skill for the updated instructions.
- Task descriptions no longer eat the space or line break you just typed when you pause for a moment. The autosave stores the text trimmed and the drawer used to reload that trimmed copy into the editor, which caused typos like "wordnext". The editor now keeps your text as typed.
- Task agents survive losing the network and quitting tCon. Quitting the app now marks the agents that were working as interrupted ("App closed — will resume"), so the next start continues their Claude sessions exactly where they stopped, even if the terminals were never saved. When Claude exits because the connection dropped, the agent no longer counts it as a failure or burns its retries: it waits, the run queue starts nothing new (the status bar shows "offline, paused"), and everything continues on its own as soon as the connection is back.
- A task agent asking for permission (for example to use the browser) now alerts you. The in-app banner used to react only to questions the agent wrote into the task file, so a live permission prompt in a hidden terminal went unnoticed until it had timed out. The banner now follows the terminal's own state: it reads "T-12 is asking for permission", shows the prompt text, and disappears as soon as the prompt is answered or expires. The desktop notification says what is asked too.
- Task agents that need you are no longer easy to miss. A banner inside tCon ("T-12 needs you", with **Open terminal**) stays until you act on it, even in macOS Focus mode, and the desktop notification now also appears while tCon is focused if the agent's terminal is hidden in the Agents group. The Agents menu lists agents that need you first. Turn the banner off with `notifications.inApp`.

## [0.3.0-alpha.1] - 2026-11-28

### Added
- **Pinned web apps**: pin any built-in browser page to the activity bar with its own icon (database, server, dashboard, the site's icon…) and color, for every project or just one. Handy for a self-hosted database viewer such as MongoDB Compass web, Adminer, pgweb or CloudBeaver: one click opens it next to your code, or brings back its open tab, and the built-in browser keeps you logged in. Pin from a browser tab's More menu or **Browser: Pin Page to Sidebar…**; right-click a pin to edit, reorder or unpin it. Pins are saved in `settings.json` under `browser.pinnedApps`.
- Tasks: add single tasks to the run queue while agents work. The Queue panel has an **Add a task to the queue…** picker for any open task, and while the board's agents are busy the card menu offers **Add to Agent Queue** and the task drawer **Add to queue**, so a task waits its turn instead of starting in a free slot. Remove a task with the ✕ in the Queue panel or **Remove from Agent Queue**.
- **Bookmark folders** in the tab bar: group projects under a name such as "SIRONIC". Click a folder to see its projects; picking one brings it to the first tab, opening it first if it isn't open. Add a project from its tab's right-click menu (**Add to "…"** / **Add to New Folder…**), by dropping its tab onto a folder, or with **Add "…"** in the folder's dropdown. Right-click or double-click a folder to rename or delete it. Folders are saved in `settings.json` under `projects.folders`.
- **Switch accounts on usage limit**: when a Claude session hits its 5-hour or weekly limit, tCon can switch to your next Claude account that isn't limited and continue the session (or the task agent) there. It never goes in circles: when every account is limited it stops and switches to the account whose limit resets first, at that time. Turn it on for all sessions from the account chip or Settings → Accounts (`claude.accountAutoSwitch`), or for one board's agents in its Run queue panel.
- Usage per account: the account chip, its switch menu and Settings → Accounts show the 5-hour and weekly usage Claude Code reports (for example "5h 85% · Week 40%") and, once an account is limited, when its limit resets. tCon only sees what Claude Code prints in the terminal, so the numbers appear once Claude warns about them.
- Tasks: **Open chat** on a task (drawer button and card menu **Open Agent Chat**) opens the Claude conversation that worked on it, even after its terminal closed, so you can read what it did or ask follow-up questions. While the agent still runs it shows its terminal.

### Changed
- Task agents no longer flood your terminals: their terminals open in the background, without switching tabs, and are grouped under one **Agents** tab that shows how many there are and whether one needs you. Click it to look at one, or to close the finished ones. When a task is done its agent's terminal closes on its own (not while you're looking at it); turn this off with **Close finished agent terminals** in the Run queue panel or Settings → Claude (`tasks.closeAgentTerminals`).
- Project tabs are easier to tell apart: each tab is tinted with its project's color and has a full-width color bar, and the active project stands out with a bold name. Terminal and editor tabs inside a project no longer use the project color. Their active tab is marked in a neutral color, so color only tells you which project you're in.

### Fixed
- Drag and drop works again in the tab bars: drag a project tab, a terminal tab or an editor tab to reorder it (a line shows where it will land, Esc cancels). Editor tabs can still be dragged into another group or to the right edge of a group to split, and project tabs onto a bookmark folder.
- Task agents and planners with a long prompt (long task titles, several tasks at once) no longer get stuck at the shell's `quote>` prompt without starting Claude. Long startup commands are now handed to the shell through a short-lived private script instead of being typed in, which the macOS terminal cut off after 1024 bytes.

## [0.2.0-alpha.1] - 2026-11-27

### Added
- **Go to File** (⌘P): fuzzy-find any file in the project by name and open it. It respects `.gitignore` and skips `node_modules` and build folders.
- **Find in Files** (⇧⌘F): search the project's text, with match case, whole word and regex toggles. Picking a result opens the file at that line.
- **Switch Project** (⌘O): one list of open and recently used projects. ↵ switches to an open project or reopens a closed one, ⌘↵ opens it with Claude.
- **Tasks: Import Notes…** (command palette and board menu): paste meeting notes or a memo and Claude splits them into Inbox cards, keeping each item's original text. Send everything to the active project or let Claude distribute the items over your open projects (it asks when unsure), and optionally plan them right after.
- Task agents survive interruptions. Each agent runs with its own Claude session id; when tCon closes or the Mac restarts, the card shows **Interrupted** and tCon offers to resume it where it stopped (or resumes automatically, Queue panel setting). An agent that exits with an error is resumed up to 3 times with growing pauses before it's marked failed.
- Usage limits: when Claude reports a usage limit in an agent's terminal, the card shows **Usage limit**, the board's queue stops so new agents don't fail too, and the agent continues a minute after the reset time, or right away when you switch to another account (its conversation is copied to that account).
- Tasks: **Worktree per task** isolation (Queue panel). Each agent works on its own branch `tcon/T-n` in a git worktree under `~/.tcon/worktrees/`, so parallel agents don't mix changes or commits. Optional setup command (e.g. `npm ci`) and shared `node_modules`. In the task drawer: **Merge** into the current branch, **Open PR** (GitHub CLI) and **Remove worktree** (refuses unmerged or dirty worktrees unless you confirm).
- Live agent status: the status bar shows how many task agents are running, planning, need you or are queued, across every project; click it for each agent's task, phase (Planning, Implementing, Verifying…), time and what Claude is doing, with Open terminal / Stop buttons and Stop all / Resume all. Boards show a strip of their active agents, and cards show the phase. Agents that get blocked, fail or finish send a desktop notification while tCon is in the background.
- Tasks: select several cards (⌘/Ctrl-click, ⇧-click for a range, ⌘A or the column checkbox for a whole column) on the board or in the Tasks sidebar, then plan them with Claude, start Claude, add them to the queue, set their priority, move or delete them at once. **Tasks: Plan Inbox with Claude** plans every Inbox card.
- Tasks: a **run queue** per board (Queue button in the board header). Reorder it by dragging, see why each task waits and which tasks start together, and pick a run mode: **Rolling** (keep the agent limit busy), **Batches** (start N, wait for all, then the next N) or **Parallel-safe** (start tasks together whose plans touch different files; tasks without a plan run alone). Tasks wait for their `depends:` tasks to reach Review or Done.
- Tasks: **Stop after current** lets running agents finish while no new ones start; then **Resume**, or **Next only** to start exactly one. **Stop all now** stops every agent of the board. Also in the command palette, for one board or all of them.
- Tasks: **Plan with Claude** (card menu and task drawer) starts a planning agent that reads the task and the code, writes a plan with the files it will touch, whether it can run in parallel and what it depends on, sets priority and labels, and moves the card to Todo, without changing any code. Several cards are split across up to the board's agent limit.
- The `tcon-tasks` skill has a new Triage (plan only) section; installed copies of the skill are updated automatically when tCon updates.
- Notifications settings: choose whether Claude sessions notify for every state change, only when they need you, or never; optionally also for the visible session while tCon is in the background; and whether task agents notify.
- A Claude session that needs you now pulses on its terminal, its terminal tab and its project tab until you answer.
- Quick panel: drag it by its top edge, project bar or footer to move it. It reopens where you left it; double-click the handle to centre it again.

### Changed
- Tasks: auto-pickup has three modes for tasks entering Todo: do nothing, ask, or queue them automatically, and you choose whether they join the queue at the end, the front or by priority. Boards that had "Auto-pickup" on keep asking. New Inbox cards can optionally get a planning agent right away.
- Git graph: rows with branch or tag badges show a 20-character subject, and long badge names are shortened in the middle (`origin/fe…rect-loop`), so every badge fits. Hover for the full names.

### Fixed
- Claude sessions: every Claude terminal now resumes its own conversation after a restart (`claude --resume <its session>`), not just one per project. When you switch accounts, each session's conversation is copied to the new account and continues there; busy sessions move as soon as they finish their turn. Before, `--continue` on the new account found no conversation.
- Terminals: dropping files from Finder onto a terminal now inserts their paths (Claude Code attaches dropped images), and pasting files copied in Finder (⌘C, ⌘V) inserts their full paths instead of just the file names.
- Tasks: `#label` and `!priority` in a task title now work in the Tasks sidebar box and the board's inline add too, not only in the quick panel.
- Board: adding several cards in a row (⇧↵) no longer scrolls the column to the new card, so the input stays in view.

## [0.1.0-alpha.2] - 2026-11-27

### Changed
- Git graph: each row is only as wide as the lanes it draws, so commit messages and branch badges sit right next to the graph, as in VS Code.
- Git graph: rows show a shortened commit subject so branch badges stay readable; hover a commit for the full message.

### Fixed
- macOS: the app bundle is now signed (ad-hoc when no Developer ID is configured). The alpha.1 download only had a linker signature on the executable, so Apple Silicon Macs reported the app as damaged and refused to open it.

## [0.1.0-alpha.1] - 2026-11-27

The first public alpha. macOS (Apple Silicon and Intel) and Linux.

### Added

- **Workspace:** projects open as tabs, each with its own terminals, editors, layout and color, restored on relaunch.
- **VS Code-style workbench:** editor groups and splits, preview and pinned tabs, a terminal panel at the bottom or side that can be maximized, Material file icons.
- **Terminals:** tabs with horizontal and vertical splits, GPU rendering, links, and one-key Claude Code sessions (⇧⌘C).
- **Claude session status:** every session shows whether it's working, needs you, is done or hit an error, on its tab, in the status bar and on the Dock badge, with a notification when a hidden session needs you. ⌘J jumps to it.
- **Claude accounts:** add several Claude Code accounts, each with its own login, and switch between them in one click. tCon offers to restart idle sessions on the new account.
- **Claude model preference:** a default model (Opus, Sonnet, Haiku or any model ID), overridable per project.
- **Editor:** CodeMirror 6 with syntax highlighting for common languages, and Markdown edit / split / preview.
- **File watching:** files rewritten outside tCon (by Claude, a formatter or another editor) reload automatically, or ask first when you have unsaved edits. Refresh on focus and with ⇧⌘R.
- **Git:** stage, unstage, discard, commit, amend, commit & push, fetch, pull, publish and stash; branches and worktrees; diffs; git decorations in the file tree.
- **Git graph:** commits colored by sync state (to push, to pull, only on an unpushed branch).
- **Task board:** a kanban board per workspace (Inbox, Todo, In Progress, Review, Done) stored as Markdown in `.tcon/tasks/`, with quick capture (⇧⌘A).
- **Task agents:** "Let Claude work on this" starts a Claude Code agent that plans, implements, verifies and commits, and updates the card live. Optional auto-pickup with a concurrency limit, and a `tcon-tasks` skill for any Claude session.
- **Browser:** built-in browser tabs next to your code with persistent logins and Web Inspector, or a managed Chrome profile with DevTools and extensions. Dev servers are detected from terminal output; sessions can be imported from Chrome, Brave, Edge or Chromium.
- **Theming:** your installed VS Code color and icon themes, light/dark/system, and `settings.json`, `keybindings.json` and `custom.css` in `~/.tcon/`, all reloaded live.
- **Settings:** a searchable settings view with Accounts, Claude, Appearance, Terminal, Browser, Keyboard Shortcuts, Security, Updates and Advanced sections.
- **App icon:** the tCon logo, with built-in variants (Classic, Light, Graphite) or your own image.
- **Security:** Settings → Security audits where each account's login is stored and fixes loose file permissions. Strict Content Security Policy, internal commands callable only from tCon's own window, and file commands that refuse credential and `~/.ssh` paths.
- **Auto-update:** tCon checks GitHub for signed updates on launch and every 6 hours, shows a notice with the release notes, and installs and restarts when you choose. "Check for Updates…" is in the app menu and in Settings → Updates.
- **Releases and CI:** signed updater bundles, typecheck, build, tests, clippy, `npm audit` and `cargo audit` on every push.

[Unreleased]: https://github.com/Tomkoooo/tCon/compare/v0.4.0-alpha.8...HEAD
[0.4.0-alpha.8]: https://github.com/Tomkoooo/tCon/compare/v0.4.0-alpha.7...v0.4.0-alpha.8
[0.4.0-alpha.7]: https://github.com/Tomkoooo/tCon/compare/v0.4.0-alpha.6...v0.4.0-alpha.7
[0.4.0-alpha.6]: https://github.com/Tomkoooo/tCon/compare/v0.4.0-alpha.5...v0.4.0-alpha.6
[0.4.0-alpha.5]: https://github.com/Tomkoooo/tCon/compare/v0.4.0-alpha.4...v0.4.0-alpha.5
[0.4.0-alpha.4]: https://github.com/Tomkoooo/tCon/compare/v0.4.0-alpha.3...v0.4.0-alpha.4
[0.4.0-alpha.3]: https://github.com/Tomkoooo/tCon/compare/v0.4.0-alpha.2...v0.4.0-alpha.3
[0.4.0-alpha.2]: https://github.com/Tomkoooo/tCon/compare/v0.4.0-alpha.1...v0.4.0-alpha.2
[0.4.0-alpha.1]: https://github.com/Tomkoooo/tCon/compare/v0.3.0-alpha.2...v0.4.0-alpha.1
[0.3.0-alpha.2]: https://github.com/Tomkoooo/tCon/compare/v0.3.0-alpha.1...v0.3.0-alpha.2
[0.3.0-alpha.1]: https://github.com/Tomkoooo/tCon/compare/v0.2.0-alpha.1...v0.3.0-alpha.1
[0.2.0-alpha.1]: https://github.com/Tomkoooo/tCon/compare/v0.1.0-alpha.2...v0.2.0-alpha.1
[0.1.0-alpha.2]: https://github.com/Tomkoooo/tCon/compare/v0.1.0-alpha.1...v0.1.0-alpha.2
[0.1.0-alpha.1]: https://github.com/Tomkoooo/tCon/releases/tag/v0.1.0-alpha.1
