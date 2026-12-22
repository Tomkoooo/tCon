// Shared domain types. Mirrors the Rust serde structs (camelCase).

export type SessionState = "idle" | "working" | "blocked" | "done" | "error" | "unknown" | "exited";

export interface ProgramStatus {
  state: string; // idle | working | blocked | done | error | clear
  app?: string | null;
  id?: string | null;
  kind?: string | null; // permission | question | auth
  progress?: number | null;
  title?: string | null;
  msg?: string | null;
}

export interface PaneStatus {
  state: SessionState;
  kind?: string | null;
  progress?: number | null;
  title?: string | null;
  msg?: string | null;
  /** true once the user has looked at a "done"/"blocked" pane */
  seen: boolean;
  at: number;
  /** when the pane entered "blocked" (unchanged while it stays blocked); lets alerts fire once per prompt */
  blockedAt?: number;
  /** set by tCon after you answered a prompt, until Claude sends its next status (T-99) */
  assumed?: boolean;
}

export interface Pane {
  id: string;
  title: string;
  cwd: string;
  isClaude: boolean;
  startupCommand?: string;
  profileId?: string | null;
  lastActivity: number;
  exited?: boolean;
  exitCode?: number | null;
  /** extra env for this pane only (e.g. a login flow for a specific account) */
  env?: Record<string, string>;
  /** not persisted across app restarts (e.g. login terminals) */
  ephemeral?: boolean;
  /** Claude Code session running in this pane (recorded by the SessionStart hook) */
  sessionId?: string;
}

/** Split layout tree inside a terminal tab. */
export type LayoutNode =
  | { type: "terminal"; paneId: string }
  | { type: "split"; id: string; direction: "row" | "column"; children: LayoutNode[]; sizes: number[] };

/** A tab in the terminal panel; holds one or more split terminals. */
export interface TerminalTab {
  id: string;
  layout: LayoutNode;
  /** "agents": a task agent's terminal, shown collapsed under the Agents group in the tab bar */
  group?: "agents";
}

export interface EditorTab {
  id: string;
  path: string;
  /** VS Code-style preview tab: replaced by the next single-click open until pinned. */
  preview?: boolean;
  diff?: { file: string | null; staged: boolean } | null;
  /** non-file editor: "board" = the project's task board (path is virtual), "browser" = a built-in browser page (path = its URL),
   *  "help" = the Help page (path is virtual), "commit" = one commit's changes (path = "git-commit:<full sha>"),
   *  "dashboard" = the cross-project task dashboard (path is virtual) */
  kind?: "board" | "browser" | "help" | "commit" | "dashboard";
}
export interface EditorGroup {
  id: string;
  tabs: EditorTab[];
  activeTabId: string | null;
}

export type PanelPosition = "bottom" | "top" | "left" | "right";

export interface Project {
  id: string;
  name: string;
  rootPath: string;
  color: string;
  profileId?: string | null;
  accountLabel?: string | null;
  /** extra env vars for every terminal in this project (overrides the account / legacy profile) */
  env?: Record<string, string> | null;
  /** Claude model override for new sessions (null = global "claude.model" setting) */
  claudeModel?: string | null;
  /** dev server URL for "Browser: Open Dev Server" (null = the last one a terminal printed) */
  browserUrl?: string | null;
  lastInteracted: number;
  panes: Record<string, Pane>;
  terminalTabs: TerminalTab[];
  activeTerminalTabId: string | null;
  /** last focused terminal pane */
  focusedPaneId?: string | null;
  editorGroups: EditorGroup[];
  activeEditorGroupId: string | null;
  editorGroupSizes: number[];
  /** which area keyboard shortcuts like ⌘W apply to */
  focusArea: "terminal" | "editor";
  panelPosition: PanelPosition;
  /** panel share of the workbench, in percent (when editors are open) */
  panelSize: number;
  panelMaximized: boolean;
  panelHidden: boolean;
  sidebarOpen: boolean;
  sidebarTab: "files" | "git" | "tasks" | "browser";
  sidebarWidth: number;
}

export interface RecentPath {
  path: string;
  lastUsed: number;
  pinned: boolean;
}

export interface Profile {
  id: string;
  name: string;
  color: string;
  env: Record<string, string>;
}

export interface GitFileStatus {
  path: string;
  index: string;
  worktree: string;
}
export interface GitStatus {
  isRepo: boolean;
  root?: string | null;
  branch?: string | null;
  head?: string | null;
  ahead: number;
  behind: number;
  dirty: boolean;
  files: GitFileStatus[];
  upstream?: string | null;
  hasRemote: boolean;
  stashCount: number;
}

export type GitOp =
  | { op: "stage"; files: string[] }
  | { op: "stageAll" }
  | { op: "unstage"; files: string[] }
  | { op: "unstageAll" }
  | { op: "discard"; tracked: string[]; untracked: string[] }
  | { op: "commit"; message: string; amend: boolean }
  | { op: "push" }
  | { op: "pull" }
  | { op: "fetch" }
  | { op: "checkout"; branch: string }
  | { op: "createBranch"; name: string; from?: string | null }
  | { op: "checkoutDetached"; commit: string }
  | { op: "stash" }
  | { op: "stashPop" };

/** A Claude Code login = one CLAUDE_CONFIG_DIR (null = the default ~/.claude). */
export interface Account {
  id: string;
  configDir: string | null;
}

/** Subset of `claude auth status --json`. */
export interface AuthStatus {
  loggedIn: boolean;
  authMethod?: string;
  email?: string;
  orgName?: string;
  subscriptionType?: string;
  planTier?: string;
}
/** The tcon-tasks skill in one Claude config dir (src-tauri/src/skill.rs). */
export type SkillState = "current" | "outdated" | "newer" | "missing";
export interface SkillStatus {
  configDir: string;
  path: string;
  state: SkillState;
  version: string | null;
  /** another config dir whose skills folder this one shares */
  linkedTo: string | null;
  updated: boolean;
  error: string | null;
}
/** Model routing in one Claude config dir (crates/tcon-core/src/tasks/router.rs). */
export interface RouterStatus {
  configDir: string;
  state: "current" | "outdated" | "missing" | "off";
  /** the user's own files with the same name, left untouched */
  kept: string[];
  updated: boolean;
  error: string | null;
}
export interface SkillReport {
  appVersion: string;
  statuses: SkillStatus[];
  router: RouterStatus[];
  /** role agents (`claude.eccAgents`) per config dir */
  roster: RouterStatus[];
}
/** A shared item of an account dir that isn't linked to ~/.claude (src-tauri/src/cli.rs). */
export interface LinkIssue {
  item: string;
  problem: "missing" | "notLinked" | "wrongTarget";
}
export interface AccountLinks {
  dir: string;
  issues: LinkIssue[];
}
export interface OrphanDir {
  dir: string;
  hasCredentials: boolean;
}
export type CommitSync = "outgoing" | "incoming" | "local";
export interface GitCommit {
  id: string;
  shortId: string;
  summary: string;
  author: string;
  time: number;
  parents: string[];
  refs: string[];
  sync?: CommitSync | null;
}
/** git_commit_details: lazily loaded for the graph's hover card. */
export interface GitCommitDetails {
  id: string;
  summary: string;
  body: string;
  author: string;
  authorEmail: string;
  time: number;
  parents: string[];
  filesChanged: number;
  insertions: number;
  deletions: number;
  remoteUrl?: string | null;
}
export interface GitBranch {
  name: string;
  isRemote: boolean;
  isHead: boolean;
  upstream?: string | null;
  target: string;
}
export interface GitWorktree {
  name: string;
  path: string;
  branch?: string | null;
  isMain: boolean;
}

export interface FsEntry {
  name: string;
  path: string;
  isDir: boolean;
  isSymlink: boolean;
  size: number;
  modified: number;
}
export interface FileContent {
  content: string;
  isBinary: boolean;
  tooLarge: boolean;
  size: number;
}

/** A file's bytes for the image and PDF viewers (`fs_read_bytes`). */
export interface FileBytes {
  /** Empty when `tooLarge`. */
  base64: string;
  size: number;
  tooLarge: boolean;
  mime: string;
}

/** Emitted as "fs-changed" by fs_watch. */
export interface FsChangedEvent {
  root: string;
  paths: string[];
  git: boolean;
}

/** One moved/copied item (`from` → `to`) reported by the file operations. */
export interface FsOpItem {
  from: string;
  to: string;
}
export interface FsOpResult {
  done: FsOpItem[];
  errors: string[];
}

// Settings → Security (security_* commands)
export interface Issue {
  severity: "warn" | "info";
  kind: "plaintext-credentials" | "loose-dir" | "loose-file" | "external-symlink" | "shared-credentials" | "missing";
  message: string;
  paths: string[];
  count: number;
  fixable: boolean;
}
export interface AccountAudit {
  configDir: string | null;
  path: string;
  exists: boolean;
  dirMode: string | null;
  keychain: { service: string; present: boolean } | null;
  credentialFiles: string[];
  issues: Issue[];
  scanned: number;
  truncated: boolean;
}
export interface KeychainAcl {
  service: string;
  anyApplication: boolean;
  trustedApps: string[];
  requiresPassword: boolean;
  partitions: string[];
}

/** `~/.local/bin/tcon` and whether it points at this app (src-tauri/src/tool_bridge.rs). */
export interface CliStatus {
  link: string;
  target: string | null;
  exe: string;
  current: boolean;
  blocked: boolean;
  onPath: boolean;
  supported: boolean;
}
export interface SocketStatus {
  state: "listening" | "otherOwner" | "error" | "unsupported";
  message: string | null;
}
export interface McpResult {
  configDir: string;
  ok: boolean;
  message: string;
}
