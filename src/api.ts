// Typed wrappers around Tauri commands. All backend access goes through here.
import { Channel } from "@tauri-apps/api/core";
import { invoke } from "./transport";
import type {
  AccountAudit,
  FileBytes,
  AccountLinks,
  AuthStatus,
  FileContent,
  FsEntry,
  FsOpItem,
  FsOpResult,
  GitBranch,
  GitCommit,
  GitCommitDetails,
  GitOp,
  GitStatus,
  GitWorktree,
  KeychainAcl,
  OrphanDir,
  Profile,
  RecentPath,
  SkillReport,
  CliStatus,
  McpResult,
  SocketStatus,
} from "./types";

export interface SpawnOptions {
  paneId: string;
  cwd: string;
  cols: number;
  rows: number;
  env?: Record<string, string>;
  startupCommand?: string | null;
}

export const api = {
  // Security
  securityAudit: (configDirs: (string | null)[]) => invoke<AccountAudit[]>("security_audit", { configDirs }),
  securityFixPermissions: (configDirs: (string | null)[]) => invoke<number>("security_fix_permissions", { configDirs }),
  securityKeychainAcl: () => invoke<KeychainAcl[]>("security_keychain_acl"),
  // PTY
  ptySpawn: (opts: SpawnOptions, onData: (data: Uint8Array) => void) => {
    const ch = new Channel<ArrayBuffer>();
    ch.onmessage = (buf) => onData(new Uint8Array(buf));
    return invoke<void>("pty_spawn", { opts, onData: ch });
  },
  ptyWrite: (paneId: string, data: string) => invoke<void>("pty_write", { paneId, data }),
  ptyResize: (paneId: string, cols: number, rows: number) => invoke<void>("pty_resize", { paneId, cols, rows }),
  ptyKill: (paneId: string) => invoke<void>("pty_kill", { paneId }),
  ptyForeground: (paneId: string) => invoke<string | null>("pty_foreground", { paneId }),

  // Persistence
  recentList: (limit = 20) => invoke<RecentPath[]>("recent_list", { limit }),
  recentTouch: (path: string) => invoke<void>("recent_touch", { path }),
  recentPin: (path: string, pinned: boolean) => invoke<void>("recent_pin", { path, pinned }),
  recentRemove: (path: string) => invoke<void>("recent_remove", { path }),
  profilesList: () => invoke<Profile[]>("profiles_list"),
  profileSave: (profile: Profile) => invoke<void>("profile_save", { profile }),
  profileDelete: (id: string) => invoke<void>("profile_delete", { id }),
  settingGet: (key: string) => invoke<string | null>("setting_get", { key }),
  settingSet: (key: string, value: string) => invoke<void>("setting_set", { key, value }),
  homeDir: () => invoke<string>("home_dir"),
  syncExport: (passphrase: string) => invoke<string>("sync_export", { passphrase }),
  syncImport: (text: string, passphrase: string) =>
    invoke<{
      settings: boolean;
      keybindings: boolean;
      projectsAdded: number;
      profilesAdded: number;
      /** Projects that came with a git remote but whose folder isn't on this device. */
      missing: { path: string; name: string; remote: string }[];
    }>("sync_import", {
      text,
      passphrase,
    }),
  /** Clone a synced project's repository into `<parent>/<repo name>`; returns the new folder. */
  syncCloneProject: (remote: string, parent: string) => invoke<string>("sync_clone_project", { remote, parent }),
  /** Full paths of files copied in Finder (macOS; empty otherwise). */
  clipboardFilePaths: () => invoke<string[]>("clipboard_file_paths"),

  // Git
  gitStatus: (path: string) => invoke<GitStatus>("git_status", { path }),
  gitLog: (path: string, limit = 200, currentOnly = false) =>
    invoke<GitCommit[]>("git_log", { path, limit, currentOnly }),
  gitCommitDetails: (root: string, id: string) => invoke<GitCommitDetails>("git_commit_details", { root, id }),
  gitCommitDiff: (root: string, id: string) => invoke<string>("git_commit_diff", { root, id }),
  gitBranches: (path: string) => invoke<GitBranch[]>("git_branches", { path }),
  gitWorktrees: (path: string) => invoke<GitWorktree[]>("git_worktrees", { path }),
  gitDiff: (path: string, file: string | null, staged: boolean) => invoke<string>("git_diff", { path, file, staged }),
  gitOp: (path: string, op: GitOp) => invoke<string>("git_op", { path, op }),

  // Claude accounts
  claudeAuthStatus: (configDir: string | null) => invoke<AuthStatus>("claude_auth_status", { configDir }),
  claudeAuthLogout: (configDir: string | null) => invoke<void>("claude_auth_logout", { configDir }),
  accountPrepareDir: (dir: string) => invoke<void>("account_prepare_dir", { dir }),
  accountCheckLinks: (dirs: string[]) => invoke<AccountLinks[]>("account_check_links", { dirs }),
  /** Returns the backup paths of real files/folders that were moved aside. */
  accountRepairLinks: (dir: string) => invoke<string[]>("account_repair_links", { dir }),
  accountOrphans: (known: string[]) => invoke<OrphanDir[]>("account_orphans", { known }),
  accountRemoveOrphan: (dir: string, known: string[]) => invoke<void>("account_remove_orphan", { dir, known }),

  // tcon-tasks skill (src-tauri/src/skill.rs)
  integrationCliStatus: () => invoke<CliStatus>("integration_cli_status"),
  integrationInstallCli: () => invoke<CliStatus>("integration_install_cli"),
  integrationInstallMcp: (configDirs: string[]) => invoke<McpResult[]>("integration_install_mcp", { configDirs }),
  integrationSocketStatus: () => invoke<SocketStatus>("integration_socket_status"),
  integrationRestartSocket: () => invoke<SocketStatus>("integration_restart_socket"),
  skillStatus: (configDirs: string[]) => invoke<SkillReport>("skill_status", { configDirs }),
  skillSync: (configDirs: string[], installMissing: boolean) =>
    invoke<SkillReport>("skill_sync", { configDirs, installMissing }),
  /** Copy the skill into <root>/.claude/skills (for cloud sessions on that repo); returns the path. */
  skillInstallRepo: (root: string) => invoke<string>("skill_install_repo", { root }),

  // Theming / config (~/.tcon)
  themesScan: () => invoke<import("./theming/types").ThemeCatalog>("themes_scan"),
  themeLoad: (path: string) => invoke<import("./theming/types").ColorThemeData>("theme_load", { path }),
  iconThemeLoad: (path: string) => invoke<unknown>("icon_theme_load", { path }),
  themeAsset: (path: string) => invoke<string>("theme_asset", { path }),
  configInit: () => invoke<string>("config_init"),
  configRead: (name: string) => invoke<string>("config_read", { name }),
  configWrite: (name: string, content: string) => invoke<void>("config_write", { name, content }),

  // FS
  fsListDir: (path: string, showHidden = false) => invoke<FsEntry[]>("fs_list_dir", { path, showHidden }),
  appSetUnsaved: (count: number) => invoke<void>("app_set_unsaved", { count }),
  fsReadText: (path: string) => invoke<FileContent>("fs_read_text", { path }),
  /** Explorer: create an empty file or a folder in `dir`; never overwrites. Returns the new path. */
  fsCreate: (dir: string, name: string, isDir: boolean) => invoke<string>("fs_create", { dir, name, isDir }),
  /** Explorer: rename in place; refuses a name that exists. Returns the new path. */
  fsRename: (path: string, newName: string) => invoke<string>("fs_rename", { path, newName }),
  /** Explorer: move to the OS Trash, one result per item. */
  fsTrash: (paths: string[]) => invoke<{ done: string[]; errors: string[] }>("fs_trash", { paths }),
  /** A file's bytes for the image and PDF viewers (refused over 50 MB: `tooLarge`). */
  fsReadBytes: (path: string) => invoke<FileBytes>("fs_read_bytes", { path }),
  /** Which absolute paths exist (and may be opened); one answer per path. */
  fsResolvePaths: (paths: string[]) =>
    invoke<({ path: string; isDir: boolean } | null)[]>("fs_resolve_paths", { paths }),
  fsWriteText: (path: string, content: string) => invoke<void>("fs_write_text", { path, content }),
  fsCreateProjectDir: (path: string, gitInit: boolean) => invoke<void>("fs_create_project_dir", { path, gitInit }),
  fsWatch: (root: string) => invoke<void>("fs_watch", { root }),
  fsUnwatch: (root: string) => invoke<void>("fs_unwatch", { root }),
  fsMove: (sources: string[], destDir: string) => invoke<FsOpResult>("fs_move", { sources, destDir }),
  fsCopy: (sources: string[], destDir: string) => invoke<FsOpResult>("fs_copy", { sources, destDir }),
  /** Files from outside the app: always copied. */
  fsImport: (paths: string[], destDir: string) => invoke<FsOpResult>("fs_import", { paths, destDir }),
  fsUndoMove: (items: FsOpItem[]) => invoke<FsOpResult>("fs_undo_move", { items }),
  /** Start a native OS drag so the files can be dropped into Finder or other apps. */
  fsDragOut: (paths: string[]) => invoke<void>("fs_drag_out", { paths }),
};
