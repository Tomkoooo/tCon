// Content of the Help page (tab kind "help"). Keep it short, specific and in sentence case.
// `command` ids must exist in src/commands.ts; their current shortcut is shown next to the item.
// The "Keyboard shortcuts" section is not listed here: HelpView generates it from the live bindings.

export interface HelpAction {
  label: string;
  /** run a command from COMMANDS */
  command?: string;
  args?: unknown;
  /** open Settings at this section id (see ProfilesModal SECTIONS) */
  settings?: string;
  /** open a URL in the browser */
  url?: string;
}

export interface HelpItem {
  title: string;
  /** one line: how to do it */
  how: string;
  /** commands whose shortcut is shown on the item */
  commands?: string[];
  action?: HelpAction;
}

export interface HelpSection {
  id: string;
  title: string;
  intro?: string;
  /** guide page under docs/ with the long version of this section, e.g. "guide/git.md" (checked by npm run check:docs) */
  guide?: string;
  items: HelpItem[];
}

/** Where the guides live; a section's `guide` is appended to this. */
export const GUIDE_BASE_URL = "https://github.com/Tomkoooo/tCon/blob/main/docs/";

export const SHORTCUTS_SECTION_ID = "shortcuts";

export const HELP_SECTIONS: HelpSection[] = [
  {
    id: "start",
    title: "Getting started",
    guide: "guide/getting-started.md",
    intro: "tCon runs Claude Code sessions next to an editor, git and a task board. Each open folder is a project tab.",
    items: [
      {
        title: "Requirements",
        how: "Install Claude Code (the claude command) and git, and make sure both are on your shell's PATH.",
      },
      {
        title: "Open a project",
        how: "Pick a folder (or create one). It opens as a tab with its own terminals, editors and layout.",
        commands: ["tcon.newProject"],
        action: { label: "Open project", command: "tcon.newProject" },
      },
      {
        title: "Start Claude",
        how: "Start a Claude Code terminal in the current project.",
        commands: ["terminal.newClaude"],
        action: { label: "New Claude terminal", command: "terminal.newClaude" },
      },
      {
        title: "Sign in",
        how: "The first Claude session asks you to log in. Add more accounts later in Settings → Accounts.",
        action: { label: "Accounts", settings: "accounts" },
      },
      {
        title: "Go to a file",
        how: "Fuzzy-find any file in the project by name. It respects .gitignore and skips node_modules and build folders.",
        commands: ["search.quickOpen"],
        action: { label: "Go to file", command: "search.quickOpen" },
      },
      {
        title: "Find in files",
        how: "Search the project's text with match case, whole word and regex toggles. Picking a result opens the file at that line.",
        commands: ["search.findInFiles"],
        action: { label: "Find in files", command: "search.findInFiles" },
      },
      {
        title: "Switch project",
        how: "One list of open and recently used projects. ↵ switches to an open one or reopens a closed one, ⌘↵ opens it with Claude.",
        commands: ["search.switchProject"],
        action: { label: "Switch project", command: "search.switchProject" },
      },
      {
        title: "Run any command",
        how: "Every command has a keyboard shortcut you can change; see Keyboard shortcuts below.",
      },
      {
        title: "Open this page",
        how: "Press the ? at the bottom of the activity bar, or use Help → tCon Help in the menu bar.",
        commands: ["tcon.help"],
      },
    ],
  },
  {
    id: "whatsnew",
    title: "What's new",
    intro: "Highlights of the latest versions. The full list of changes is in the release notes.",
    items: [
      {
        title: "tCon Brand theme and new icon",
        how: "A theme built from the logo colors (Settings → Appearance → tCon Brand) and a new app icon. The old icon stays available as Previous under App icon.",
        action: { label: "Appearance", settings: "appearance" },
      },
      {
        title: "Shift+Enter in terminals",
        how: "Shift+Enter starts a new line in Claude Code again instead of sending the prompt.",
      },
      {
        title: "5-hour usage always visible",
        how: 'The account chip shows the 5-hour usage with its reset time ("5h 62% · resets 15:00") and, optionally, the weekly usage.',
      },
      {
        title: "Usage reserve",
        how: "Keep part of your 5-hour and weekly limit free: the run queue starts no new agents once usage gets within the reserve.",
      },
      {
        title: "Phased plans and review agent",
        how: "Planning several tasks splits them into phases with Conflicts-with lines; the review agent merges finished task branches, checks them and lands them as a pull request or a push.",
      },
      {
        title: "Agents that need you",
        how: 'An in-app banner ("T-12 is asking for permission") stays until you act, also in Focus mode. Agents pause while offline and resume after you quit and reopen tCon.',
      },
      {
        title: "Pinned web apps and bookmark folders",
        how: "Pin browser pages to the activity bar, and group project tabs into named folders in the tab bar.",
      },
      {
        title: "Release notes",
        how: "Every version's changes, newest first.",
        action: { label: "Open releases", url: "https://github.com/Tomkoooo/tCon/releases" },
      },
    ],
  },
  {
    id: "projects",
    title: "Projects & terminals",
    guide: "guide/projects-and-terminals.md",
    items: [
      {
        title: "Switch projects",
        how: "Click a tab, or jump by number. Tabs and layouts are restored on relaunch.",
        commands: ["tcon.selectProject", "tcon.previousProject", "tcon.nextProject"],
      },
      {
        title: "Project settings",
        how: "Right-click a project tab → Project Settings… for name, colour, account, Claude model, dev server URL and environment variables.",
      },
      {
        title: "Rename or close a project",
        how: "Right-click its tab → Rename… or Close Project. Closing asks first if sessions are still running.",
      },
      {
        title: "Project colors",
        how: "Each project tab is tinted with its project's color and the active one has a bold name. Set the color in Project Settings.",
      },
      {
        title: "Inactive projects",
        how: "A tab moves under Inactive when nothing has been done in its project for 30 minutes: typing in a terminal, editing a file, a Claude session starting or finishing, a git change or a new terminal. Just looking at it and terminal output don't count.",
      },
      {
        title: "Bookmark folders",
        how: 'Group projects in the tab bar under a name such as "Clients": right-click a project tab → Add to New Folder… or Add to "…", or drop the tab onto a folder. Click a folder to pick a project (it opens if it isn\'t open); right-click or double-click a folder to rename or delete it. Saved in settings.json under projects.folders.',
      },
      {
        title: "Reorder tabs",
        how: "Drag a project, terminal or editor tab; a line shows where it lands and Esc cancels.",
      },
      {
        title: "New terminal",
        how: "Open a plain shell terminal in the project.",
        commands: ["terminal.new"],
        action: { label: "New terminal", command: "terminal.new" },
      },
      {
        title: "Split a terminal",
        how: "Split the focused terminal side by side or stacked; move between splits with the arrow shortcuts.",
        commands: ["terminal.splitRight", "terminal.splitDown", "tcon.focusNextPane"],
      },
      {
        title: "Terminal panel",
        how: "Show, hide or maximize the panel. Use the Layout button at the bottom of the activity bar to dock it bottom, top, left or right.",
        commands: ["workbench.action.togglePanel", "workbench.action.toggleMaximizedPanel"],
      },
      {
        title: "Clear or close",
        how: "Clear the focused terminal, or close whatever has focus (editor or terminal).",
        commands: ["terminal.clear", "tcon.close"],
      },
      {
        title: "Links and file paths",
        how: "Links Claude prints open in your browser. File paths and file names are underlined: ⌘-click opens the file in the editor (at its line), also files in Claude's temp folder and paths broken over several lines.",
      },
      {
        title: "Find in a terminal",
        how: "⌘F in a terminal searches its scrollback: ↵ next, ⇧↵ previous, Esc closes. ⌘P goes to a file, ⇧⌘F finds in all files.",
        commands: ["terminal.find", "search.quickOpen", "search.findInFiles"],
      },
      {
        title: "Terminal look",
        how: "Font, size, line height, cursor and scrollback are in Settings → Terminal.",
        action: { label: "Terminal settings", settings: "terminal" },
      },
      {
        title: "Per-project environment",
        how: "Add KEY=value lines in Project Settings → Environment variables. They apply to new terminals.",
      },
    ],
  },
  {
    id: "claude",
    title: "Claude sessions & status",
    guide: "guide/claude-and-accounts.md",
    items: [
      {
        title: "Model routing",
        how: "Claude hands broad searches and mechanical edits to Haiku agents and asks before using Opus for heavy work, to save tokens. The session's own model doesn't change. On by default: Settings → Claude → Model routing.",
      },
      {
        title: "Role agents",
        how: "Settings → Claude → Role agents installs eight specialists (adapted from ECC, MIT). Set a card's Role in its drawer and its agent hands that part of the work to the matching one. Off by default; some run on Opus, so expect more tokens.",
      },
      {
        title: "Code graph",
        how: "Project Settings → Code graph: Claude looks code up in a local graph (graphify) instead of reading through the project. Off by default, per project; the same place shows token use with and without it.",
      },
      {
        title: "Session status",
        how: "Claude tabs show working, needs you, done or error. The same state appears in the status bar and on the Dock badge.",
      },
      {
        title: "Jump to the session that needs you",
        how: "Goes to a blocked session first, then to unseen done or error ones.",
        commands: ["tcon.jumpToAttention"],
        action: { label: "Jump now", command: "tcon.jumpToAttention" },
      },
      { title: "New line in a prompt", how: "Shift+Enter starts a new line in Claude Code; Enter sends the prompt." },
      {
        title: "Drop or paste files",
        how: "Drop files from Finder onto a terminal, or paste files copied in Finder, to insert their full paths. Claude Code attaches dropped images.",
      },
      {
        title: "Notifications",
        how: "When a Claude session needs you, finishes or fails out of view, tCon sends a desktop notification, and the session's tab and terminal pulse until you answer. Click a notification to jump to its project and terminal (or the task card, if the terminal is closed). Choose which events notify in Settings → Notifications. Allow tCon in System Settings → Notifications.",
        action: { label: "Notifications", settings: "notifications" },
      },
      {
        title: "Agent banner",
        how: 'A task agent that needs you, or asks for a permission, shows a banner inside tCon ("T-12 needs you", with Open terminal) until you act on it, even in macOS Focus mode. Turn it off with In-app banner when an agent needs you in Settings → Notifications (notifications.inApp).',
      },
      {
        title: "Sessions survive restarts",
        how: "Every Claude terminal resumes its own conversation after a restart (claude --resume <its session>).",
      },
      {
        title: "Choose a model",
        how: "Set the default Claude model in Settings → Claude, or override it per project in Project Settings.",
        action: { label: "Claude settings", settings: "claude" },
      },
      {
        title: "How status works",
        how: "Claude Code writes a status escape sequence (OSC 7501) to its terminal. tCon reads and strips it; no plugin or API key is needed.",
      },
    ],
  },
  {
    id: "accounts",
    title: "Accounts",
    guide: "guide/claude-and-accounts.md",
    items: [
      {
        title: "Add an account",
        how: "Settings → Accounts → Add account. The login runs in a terminal of the current project.",
        commands: ["tcon.manageAccounts"],
        action: { label: "Manage accounts", command: "tcon.manageAccounts" },
      },
      {
        title: "Switch accounts",
        how: "Click the account chip in the tab bar and pick another account, or use Switch in Settings → Accounts. New sessions use it; tCon offers to restart idle ones. A moved session continues its conversation on the new account without asking, also in another organization.",
      },
      {
        title: "Usage and limits",
        how: 'While a 5-hour window runs, the account chip in the header shows its usage and reset time ("5h 62% · resets 15:00"), with the weekly usage next to it. The switch menu and Settings → Accounts show both for each account. Hover the chip for when each value was last seen. tCon only knows what Claude Code prints, so numbers appear once Claude warns about them.',
        action: { label: "Accounts", settings: "accounts" },
      },
      {
        title: "Show weekly usage",
        how: "Settings → Claude → Show weekly usage (usage.showWeekly). Off, the weekly usage only appears while no 5-hour window is running.",
        action: { label: "Claude settings", settings: "claude" },
      },
      {
        title: "Switch accounts on usage limit",
        how: "Account chip → Auto-Switch on Usage Limit, or Settings → Accounts, for all sessions; or a board's Run queue → Switch accounts on usage limit for its agents only. tCon moves to the next account that isn't limited and resumes the session there. When every account is limited it stops, and switches to the account whose limit resets first at that time.",
        action: { label: "Accounts", settings: "accounts" },
      },
      { title: "Per-project account", how: "Pin a project to one account in Project Settings." },
      {
        title: "Account for a run queue",
        how: "Queue panel → Claude account ties that board's agents to one account while other projects use the active one. It never switches: at a limit the queue waits for the reset. From a terminal or on tcon-host: tcon queue account <name>.",
      },
      {
        title: "What is shared",
        how: "settings.json, CLAUDE.md, commands, agents, skills, plugins and project history are shared. Only the login is separate.",
      },
      {
        title: "Where logins live",
        how: "Each account has its own CLAUDE_CONFIG_DIR under ~/.claude-accounts/. The default account uses ~/.claude.",
      },
    ],
  },
  {
    id: "editor",
    title: "Editor",
    guide: "guide/projects-and-terminals.md",
    items: [
      {
        title: "Open a file",
        how: "Click a file in the Explorer for a preview tab; double-click or edit it to keep it open.",
        commands: ["workbench.view.explorer"],
        action: { label: "Show Explorer", command: "workbench.view.explorer" },
      },
      {
        title: "Select and act on files",
        how: "⌘-click adds a row to the selection, ⇧-click selects a range. Right-click for New File, New Folder, Rename (F2), Duplicate, Move to Trash (⌘⌫), Copy Path and Reveal in Finder.",
      },
      {
        title: "Move files",
        how: "Drag a file or folder onto a folder in the Explorer to move it (hold ⌥ to copy). Pause over a closed folder to open it. Undo is in the notice at the bottom.",
      },
      {
        title: "Drop files in",
        how: "Drop files or folders from Finder onto a folder in the Explorer to copy them there. Dropping onto a terminal pastes their paths.",
      },
      {
        title: "Drag files out",
        how: "Drag Explorer rows (the whole selection) out of the tCon window into Finder, Mail or another app. Drop them on a terminal to paste their paths, so Claude reads the files.",
      },
      {
        title: "Split the editor",
        how: "Move the active tab to a new group on the right, or drag a tab onto the right edge. Up to 4 groups.",
        commands: ["workbench.action.splitEditor"],
      },
      {
        title: "Switch tabs",
        how: "Cycle through editor and terminal tabs.",
        commands: ["workbench.action.nextTab", "workbench.action.previousTab"],
      },
      {
        title: "Syntax colors",
        how: "Code is colored by your color theme: JavaScript/TypeScript, Python, Rust, Go, Java, C/C++, PHP, SQL, YAML, TOML, shell, Dockerfile and many more. The bar under the editor shows line, column, indentation and language.",
      },
      {
        title: "Edit code",
        how: "Tab / ⇧Tab indent and outdent, ⌘/ toggles comments, ⌘F finds and replaces, ⌘D selects the next occurrence, ⌥↑ / ⌥↓ move a line. Indentation is detected per file. Press Esc, then Tab, to leave the editor.",
      },
      { title: "Markdown", how: "Markdown files have edit, split and preview modes in the editor header." },
      {
        title: "Images and PDFs",
        how: "Images and PDFs open in a viewer: Fit or zoom (⌘-scroll), PDF pages with selectable text. SVG files have edit, split and preview modes. Other binary files show their size and type with Reveal in Finder.",
      },
      {
        title: "Outside changes",
        how: "When Claude or another tool rewrites an open file, tCon reloads it, or asks first if you have unsaved edits. Unsaved edits stay while you switch projects or move tabs; quitting with unsaved files asks first.",
        commands: ["tcon.refresh"],
      },
      {
        title: "Fonts",
        how: "Editor font family, size and line height are in Settings → Appearance.",
        action: { label: "Appearance", settings: "appearance" },
      },
    ],
  },
  {
    id: "git",
    title: "Git",
    guide: "guide/git.md",
    items: [
      {
        title: "Source Control",
        how: "Open the git view from the activity bar.",
        commands: ["workbench.view.scm"],
        action: { label: "Show Source Control", command: "workbench.view.scm" },
      },
      {
        title: "Stage and commit",
        how: "Hover a file for stage, unstage, discard and open. Type a message and press ⌘↵; ⇧⌘↵ commits and pushes. The arrow next to Commit has Amend.",
      },
      { title: "View a diff", how: "Click a changed file, or the diff icon on Changes for the whole working tree." },
      {
        title: "Branches",
        how: "Click the branch name for the switcher, new branch, stash and pop stash. Double-click a branch in Branches to check it out.",
      },
      {
        title: "Sync",
        how: "Fetch, pull and push from the header or the Graph toolbar. A branch without upstream shows Publish.",
      },
      {
        title: "Commit graph",
        how: "The current commit is a hollow circle and merges are rings. Auto shows the current branch and its upstream; switch to All branches in the Graph header.",
      },
      {
        title: "Commit details",
        how: "Hover a commit for author, full message, stats and actions; right-click for the same actions as a menu. Double-click opens its changes.",
      },
      {
        title: "Sync colours",
        how: "A thin left bar marks commits to push (orange), to pull (blue, dashed dot) and only on unpushed branches (purple).",
      },
      { title: "Open on GitHub", how: "Shown in the commit card when the remote is on GitHub, GitLab or Bitbucket." },
    ],
  },
  {
    id: "tasks",
    title: "Tasks & agents",
    guide: "guide/tasks-and-agents.md",
    items: [
      {
        title: "Quick-add a task",
        how: "Type a line and press Enter. Good for capturing issues during a meeting.",
        commands: ["tasks.quickAdd"],
        action: { label: "Add task", command: "tasks.quickAdd" },
      },
      {
        title: "Task board",
        how: "Inbox → Todo → In Progress → Review → Done, with drag and drop.",
        commands: ["tasks.openBoard", "tasks.showView"],
        action: { label: "Open board", command: "tasks.openBoard" },
      },
      {
        title: "Dashboard (all projects)",
        how: "Task figures for every project and a list of what needs attention. Open it with the Dashboard button in the activity bar; its badge counts the tasks that need attention. Right-click the button to move or hide it.",
        commands: ["tasks.openDashboard"],
        action: { label: "Open dashboard", command: "tasks.openDashboard" },
      },
      {
        title: "Let Claude work on a task",
        how: "Open a task and press Start agent. The agent plans, implements, verifies, commits and moves the card.",
      },
      {
        title: "Notifications on your phone",
        how: "Open the phone app's menu → Notifications → Notify me on this device. You get a notification when an agent needs you, finishes, fails, hits a usage limit or the queue stops, even with the phone locked (iPhone: add the app to the Home Screen first). Tapping it opens the card.",
      },
      {
        title: "Run queue and terminals on your phone",
        how: "In the phone app, the queue icon on a board shows what starts next and why it waits: move tasks up or down, start one now, keep one for the time window, remove it, add one from any column (or every Todo card), stop all agents, and stop, resume or set how many agents work at once (those three need the Terminal scope). In a terminal, swipe up or down to read back through the output.",
      },
      {
        title: "Agent state",
        how: "Cards show Working, Needs you, Blocked, Interrupted, Usage limit or Failed, the current phase (Planning, Implementing, Verifying…), plus the plan, progress log, checks and commits. Once you answer an agent that needs you and it carries on, its card goes back to Working.",
      },
      {
        title: "Quick-add tokens",
        how: "Type #label and !high (or !urgent, !medium, !low) in a task title to set labels and priority.",
      },
      {
        title: "Plan with Claude",
        how: "A planning agent reads the task and the code, writes a plan with the files it will touch and its dependencies, and moves the card to Todo without changing code.",
        commands: ["tasks.planInbox"],
      },
      {
        title: "Select several cards",
        how: "⌘-click or Ctrl-click to add a card, ⇧-click for a range, ⌘A for a whole column, or the column's checkbox. The bar at the bottom plans, starts, queues, moves, re-prioritizes or deletes them. Esc clears.",
      },
      {
        title: "Run the queue until a goal",
        how: "Queue panel → Start queue (or Run to a goal…; on the phone too) and write what counts as done. The queue works through the tasks, the review agent integrates them, and a ship agent checks the result against your text. Cards stay in Review until it confirms, then move to Done. Tick whether it may merge and push, and deploy; without a tick it never does. Stop after this one ends the run. After a few rounds of fixes it stops and asks you. On a headless host, pull requests you merge yourself aren't watched: tick merge, or set Land verified work to Push to base.",
      },
      {
        title: "Run queue",
        how: "Board header → Queue: choose what happens when a task enters Todo (nothing, ask, queue it), the run mode (rolling, batches, parallel-safe) and the agent limit, add a task with the picker below the list or remove one with ✕, and drag to reorder. Tasks wait for their depends: tasks to reach Review or Done. Stop after current lets running agents finish. Plans with every task in Review or Done are folded under Finished plans. Esc or a click outside closes the panel.",
        commands: ["tasks.stopAfterCurrent", "tasks.resumeQueue"],
      },
      {
        title: "Scheduled tasks",
        how: "For work that can wait: set a time window under Board header → Queue → Scheduled tasks run, then use Schedule in the task drawer, Queue for the Time Window on the card menu, or the clock on a queue row. When the window closes agents are told to save, then stopped, and their sessions continue next time. The clock is the machine that runs the queue; a sleeping computer runs nothing.",
      },
      {
        title: "Which machine runs a task",
        how: "On a board synced with a host, Queue → Run on picks this computer or the host for the tasks you add, and Automation runs on picks which of them picks up, plans, reviews and ships. Cards, queue rows and the dashboard say where each task runs. Send to host moves queued or running tasks there with their branch: a running agent commits and stops first, and the host continues from the progress log. A task another machine is working is left alone; starting it asks to take it over, for a machine that can't finish it.",
      },
      {
        title: "Add to queue",
        how: "While the board's agents are busy, the card menu offers Add to Agent Queue and the task drawer Add to queue, so the task waits its turn. Remove it with Remove from Agent Queue or the ✕ in the Queue panel.",
      },
      {
        title: "Import notes",
        how: "Paste meeting notes or a memo and Claude splits them into Inbox cards, for this project or spread over your open projects.",
        commands: ["tasks.importNotes"],
        action: { label: "Import notes", command: "tasks.importNotes" },
      },
      {
        title: "Phased plans",
        how: 'Planning several tasks together splits them into phases, marks tasks that change the same files with Conflicts-with: and writes an overview to .tcon/plans/. The queue runs phase 1 before phase 2, never runs conflicting tasks together, and shows a "Phase 2 · after T-9" badge. Reinstall the tcon-tasks skill to get the new instructions.',
      },
      {
        title: "Worktree per task",
        how: "Queue panel → isolation Worktree per task: each agent works on its own branch tcon/T-n in ~/.tcon/worktrees/. A task that depends on another starts from that task's branch. The drawer has Merge (refuses to land a task before its dependencies), Open PR and Remove worktree.",
      },
      {
        title: "Review agent",
        how: "Queue panel → Review agent: Manual or Auto. Select Review cards and choose Integrate with review agent: tCon merges their tcon/T-n branches, an agent reviews the diffs and runs the checks, sends failing tasks back to Todo (or creates fix tasks), and tCon lands the result as a pull request or with Push to base (never forced). Start review (the ▶ on the Review column) keeps going until every card is Done or sent back, including cards that arrive meanwhile; Review rounds limits how often a task may fail. Ship (the ✓ on the Done column, or Ship after review) starts an agent that checks everything together once no card is in progress or in review and follows GitHub; it never pushes, merges or releases by itself. Auto mode and Start review do one final review, once no task is queued or being worked on; the top of the Review column and each card say what it waits for, and Waiting for merge means its pull request is open.",
      },
      {
        title: "Usage reserve",
        how: 'Settings → Claude → Usage reserve (5-hour and weekly), or per project in the Run queue panel: once usage gets within the reserve, no new agents start and running ones finish. With Continue after the reset the queue restarts by itself; the panel shows "Paused for the usage reserve · resumes 15:00".',
        action: { label: "Claude settings", settings: "claude" },
      },
      {
        title: "Usage limits and interruptions",
        how: 'An agent that hits a usage limit shows Usage limit and continues after the reset, or right away on another account. Quitting tCon marks working agents Interrupted and the next start resumes them. A card whose agent process died turns Interrupted by itself within a few minutes. Without a connection agents wait and the status bar shows "offline, paused".',
      },
      {
        title: "Agents tab and chat",
        how: "Agent terminals open in the background under one Agents tab and close when their task is done (Close finished agent terminals in Settings → Claude). Open chat in the drawer, or Open Agent Chat on the card, reopens the conversation that worked on the task.",
      },
      {
        title: "Live agent status",
        how: "The status bar counts running, planning, waiting and queued agents across projects; click it for each agent's phase and Stop / Open terminal.",
        commands: ["tasks.stopAllQueues", "tasks.resumeAllQueues"],
      },
      {
        title: "Share the board",
        how: "Tasks are Markdown files in .tcon/tasks/, kept out of git by default. Board menu → Share Board via Git to commit them.",
      },
      {
        title: "Use tasks from any Claude session",
        how: "tCon installs the tcon-tasks skill into every Claude account and updates it when tCon starts. Settings → Claude integration shows each account's skill version, with Update all, Repair links and a copy for cloud sessions.",
        commands: ["tcon.updateClaudeIntegration"],
      },
      {
        title: "Board sync with a host",
        how: "Settings → Sync → Board sync with a host: enter the host's address (the phone app's https:// one) and token, then Connect. Open projects' boards sync by themselves a moment after a change here or on the host; the status bar shows Synced, Syncing…, Host offline or Sync conflicts. A new project with a board and a git remote is added to the host by itself. Start on host on a card runs its agent there, and you are notified about the host's agents and when the host stops answering. The host keeps each project's code current with git (fast-forward only, every 15 minutes and before an agent starts); when it can't (uncommitted or unpushed work, failed fetch, not a git repository) you are notified, and `tcon code` on the host or the phone app's Projects screen says why.",
      },
      {
        title: "Folders without git on a host",
        how: "A project that isn't a git repository can't be cloned by the host. Settings → Sync marks it and offers Check size, Push files and Pull new files (or `tcon sync workspace status|push|pull`). Nothing is overwritten: a differing file arrives as a .sync-conflict- copy. Nested repositories are cloned on the host from their remote, and .env files, keys, node_modules and .gitignore'd files stay behind.",
      },
      {
        title: "If the tcon command can't reach tCon",
        how: "The app repairs its CLI socket within a few seconds. Settings → Claude integration shows its state and has Restart socket; tcon doctor checks it from a terminal.",
      },
    ],
  },
  {
    id: "browser",
    title: "Browser",
    guide: "guide/browser.md",
    items: [
      {
        title: "Open a URL",
        how: "Type a URL, localhost:3000 or just a port number.",
        commands: ["browser.openUrl"],
        action: { label: "Open URL", command: "browser.openUrl" },
      },
      {
        title: "Open the dev server",
        how: "Opens the project's dev server URL, or the latest local URL a terminal printed.",
        commands: ["browser.openDevServer"],
        action: { label: "Open dev server", command: "browser.openDevServer" },
      },
      {
        title: "Built-in pages",
        how: "Open as editor tabs with back, forward, address bar and Web Inspector. Cookies and logins persist.",
      },
      {
        title: "tCon Chrome",
        how: "Real Chrome on its own persistent profile, with DevTools and extensions. Choose the engine in Settings → Browser.",
        action: { label: "Browser settings", settings: "browser" },
      },
      {
        title: "Pinned web apps",
        how: "Pin a page (a self-hosted MongoDB Compass web, Adminer, pgweb, Grafana…) to the activity bar with its own icon and color: More menu → Pin to Sidebar… in a browser tab. Click it to open or focus it; right-click to edit, reorder or unpin. Logins are kept by the built-in browser.",
        commands: ["browser.pinPage"],
        action: { label: "Pin a page", command: "browser.pinPage" },
      },
      {
        title: "Import sessions",
        how: "Settings → Browser → Import sessions copies logins from Chrome, Brave, Edge or Chromium.",
      },
      {
        title: "Clear browsing data",
        how: "Settings → Browser → Clear browsing data deletes cookies, storage and cache of the built-in browser.",
      },
      {
        title: "Use with Claude",
        how: "The Browser view's Use with Claude helper gives the chrome-devtools-mcp setup for the tCon Chrome profile.",
        commands: ["browser.showView"],
      },
    ],
  },
  {
    id: "customize",
    title: "Customization",
    guide: "guide/settings-and-themes.md",
    intro: "Config lives in ~/.tcon/. Every file reloads live when you save it, in tCon or any other editor.",
    items: [
      {
        title: "Color theme",
        how: "Pick one in Settings → Appearance: the built-in themes, including tCon Brand (navy, orange, crimson and sky blue from the logo), plus themes installed in VS Code, Cursor, VSCodium and Windsurf, and any in ~/.tcon/themes.",
        action: { label: "Appearance", settings: "appearance" },
      },
      {
        title: "Light, dark or system",
        how: "Follow system appearance switches between your light and dark theme automatically.",
      },
      {
        title: "Rescan themes",
        how: "Run after installing a theme in VS Code.",
        commands: ["workbench.action.reloadThemes"],
        action: { label: "Rescan", command: "workbench.action.reloadThemes" },
      },
      {
        title: "settings.json",
        how: "Keys: workbench.colorTheme, workbench.preferredDarkColorTheme, workbench.preferredLightColorTheme, window.autoDetectColorScheme, workbench.iconTheme, workbench.colorCustomizations, editor.tokenColorCustomizations, workbench.fontSize, editor.fontFamily, editor.fontSize, editor.lineHeight, terminal.integrated.* (fontFamily, fontSize, lineHeight, cursorBlink, cursorStyle, scrollback), claude.model, claude.modelRouter, claude.eccAgents, browser.defaultEngine, browser.chromePath, browser.chromeDebugPort, browser.pinnedApps, projects.folders, claude.accountAutoSwitch, tasks.closeAgentTerminals, agents.usageReserve5h, agents.usageReserveWeekly, agents.usageResumeAfterReset, usage.showWeekly, notifications.claude, notifications.tasks, notifications.whenFocused, notifications.inApp, update.autoCheck, app.launchAtLogin, app.keepRunningInBackground, app.showTrayIcon, tcon.customCss, app.icon.",
        commands: ["tcon.openSettingsJson"],
        action: { label: "Open settings.json", command: "tcon.openSettingsJson" },
      },
      {
        title: "keybindings.json",
        how: 'VS Code syntax: [{ "key": "cmd+e", "command": "terminal.new" }]. Prefix a command with - to remove a default; when supports editorFocus, terminalFocus, !, && and ||.',
        commands: ["tcon.openKeybindingsJson"],
        action: { label: "Open keybindings.json", command: "tcon.openKeybindingsJson" },
      },
      {
        title: "custom.css",
        how: 'Set "tcon.customCss": true and put CSS in ~/.tcon/custom.css. Theme tokens like --accent and --sidebar-bg can be overridden there.',
      },
      {
        title: "Color overrides",
        how: 'workbench.colorCustomizations accepts VS Code color ids, globally or per theme in a "[Theme Name]" block. tcon.<token> keys set tCon-only tokens.',
      },
      {
        title: "App icon",
        how: "Settings → Appearance → App icon: Default (the navy folder), Previous (the old icon), Classic, Light, Graphite, or your own image.",
        action: { label: "Appearance", settings: "appearance" },
      },
      {
        title: "Remote control",
        how: "Settings → Remote lets your phone or another computer use this tCon over loopback or your tailnet. Off by default. Pair a device once and pick View, Tasks or Terminal; Revoke or Disconnect all at any time. Keys: remote.enabled, remote.bind, remote.port, remote.keepAwake.",
        action: { label: "Remote", settings: "remote" },
      },
      {
        title: "Remote hosts",
        how: "Settings → Remote hosts opens a project that lives on another tCon: pair with its pairing link, then Open project…. Files, git, search and the board work here; Claude sessions and terminals stay on the host.",
        commands: ["tcon.connectRemoteHost"],
        action: { label: "Remote hosts", settings: "remote-hosts" },
      },
    ],
  },
  {
    id: "security",
    title: "Security",
    guide: "architecture/security.md",
    items: [
      {
        title: "Credential check",
        how: "Settings → Security audits each account: Keychain or plaintext login, file permissions and shared credential files. Fix permissions in one click.",
        action: { label: "Security", settings: "security" },
      },
      {
        title: "Keychain access",
        how: "Shows which programs can read each Claude login from the Keychain without asking. No secret is decrypted.",
      },
      {
        title: "What can call tCon",
        how: "Only tCon's own UI can call its internal commands. Browser pages can't, and file commands refuse credential and ~/.ssh paths.",
      },
      {
        title: "Threat model",
        how: "SECURITY.md in the repository describes what tCon protects against and what it doesn't.",
        action: { label: "Open SECURITY.md", url: "https://github.com/Tomkoooo/tCon/blob/main/SECURITY.md" },
      },
    ],
  },
  {
    id: "updates",
    title: "Updates & versions",
    guide: "guide/settings-and-themes.md",
    items: [
      {
        title: "Auto-updates",
        how: "tCon checks GitHub releases shortly after launch and every 6 hours, and shows a notice when a new version is out. Downloads are signature-checked before they install.",
        action: { label: "Update settings", settings: "updates" },
      },
      {
        title: "Check for updates",
        how: "Look for a new version now. Also in the tCon menu and Settings → Updates.",
        commands: ["tcon.checkForUpdates"],
        action: { label: "Check for updates", command: "tcon.checkForUpdates" },
      },
      {
        title: "Versions",
        how: "Before 1.0 every release is an alpha (0.1.0-alpha.1, …) and is delivered as a normal update.",
      },
      {
        title: "Release notes",
        how: "Each version is a GitHub release with its changes.",
        action: { label: "Open releases", url: "https://github.com/Tomkoooo/tCon/releases" },
      },
    ],
  },
  { id: SHORTCUTS_SECTION_ID, title: "Keyboard shortcuts", guide: "guide/shortcuts.md", items: [] },
  {
    id: "troubleshooting",
    title: "Troubleshooting",
    items: [
      {
        title: "claude: command not found",
        how: "Terminals start a login shell. Make sure the shell profile (~/.zprofile or ~/.zshrc) adds Claude Code's install folder to PATH, then open a new terminal.",
      },
      {
        title: "Login doesn't stick",
        how: "Each account has its own login. Check Settings → Accounts; press Log in on any account that shows signed out.",
        action: { label: "Accounts", settings: "accounts" },
      },
      {
        title: "Keychain prompts",
        how: "macOS asks when a new program reads a Claude login. Choose Always Allow for claude; Settings → Security → Keychain access shows who has access.",
        action: { label: "Security", settings: "security" },
      },
      {
        title: "Permission errors",
        how: "Settings → Security → Credential check fixes loose permissions on account folders.",
      },
      {
        title: "Notifications don't show",
        how: "Allow tCon in System Settings → Notifications. In macOS Focus mode, also add tCon under Focus → Allowed Apps. A task agent that needs you also shows a banner inside tCon, which Focus mode can't hide.",
      },
      {
        title: "Agents don't start",
        how: 'Check the Run queue panel: it says why the queue waits, e.g. "Paused for the usage reserve", a usage limit, Stop after current, or tasks waiting for their dependencies. The status bar shows "offline, paused" while there is no connection.',
      },
      {
        title: "Shift+Enter sends the prompt",
        how: "Fixed in the current version: Shift+Enter in a terminal inserts a new line in Claude Code. Check for updates if it still sends.",
      },
      {
        title: "tCon Chrome won't start",
        how: "Set the Chrome path in Settings → Browser, or pick another debugging port if it's in use. Quit other Chrome windows using the tCon profile.",
        action: { label: "Browser settings", settings: "browser" },
      },
      {
        title: "Git view is empty",
        how: "The project folder must be inside a git repository. Refresh files and git status after changing it outside tCon.",
        commands: ["tcon.refresh"],
        action: { label: "Refresh", command: "tcon.refresh" },
      },
      {
        title: "A config file has an error",
        how: "Settings shows the parse error for settings.json or keybindings.json; tCon keeps the last good version until you fix it.",
      },
    ],
  },
];
