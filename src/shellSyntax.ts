// Commands tCon types into a terminal pane are built here, in the syntax of the pane's shell:
// POSIX (sh/zsh/bash) on macOS and Linux, PowerShell on Windows (pwsh 7 or Windows PowerShell 5.1,
// so no `&&`). The backend picks the Windows shell (src-tauri pty.rs, platform::default_shell);
// cmd.exe is a last resort that can't run these agent commands.

export const isWindows = typeof navigator !== "undefined" && /windows/i.test(navigator.userAgent);

/** Quote one word. */
export function shq(s: string, win = isWindows): string {
  return win ? `'${s.replace(/'/g, "''")}'` : `'${s.replace(/'/g, `'\\''`)}'`;
}

/** Separator between steps that must all succeed. */
export const AND = isWindows ? "; " : " && ";

/** Run a user-written snippet (worktree setup) as one step. */
export const group = (cmd: string, win = isWindows) => (win ? `& { ${cmd} }` : `{ ${cmd} ; }`);

/** `cd` into `dir`, or into `fallback` when it no longer exists. */
export function cdOrElse(dir: string, fallback: string, win = isWindows): string {
  return win
    ? `if (Test-Path -LiteralPath ${shq(dir, true)}) { cd ${shq(dir, true)} } else { cd ${shq(fallback, true)} }`
    : `{ cd ${shq(dir)} 2>/dev/null || cd ${shq(fallback)}; }`;
}

/** Prefix that sets (or clears) CLAUDE_CONFIG_DIR for the next `claude …` in the line. */
export function claudeEnvPrefix(configDir: string | null | undefined, win = isWindows): string {
  if (win) {
    return configDir
      ? `$env:CLAUDE_CONFIG_DIR=${shq(configDir, true)}; `
      : "Remove-Item Env:CLAUDE_CONFIG_DIR -ErrorAction SilentlyContinue; ";
  }
  return configDir ? `CLAUDE_CONFIG_DIR=${shq(configDir)} ` : "env -u CLAUDE_CONFIG_DIR ";
}

/** `… && exit` that only closes the pane when the command worked. */
export const exitIfOk = (win = isWindows) => (win ? "; if ($?) { exit }" : " && exit");

/** Reference to the settings file tCon writes for Claude's SessionStart hook (pty.rs sets the variable). */
export const SESSION_SETTINGS_REF = isWindows ? "$env:TCON_SESSION_SETTINGS" : '"$TCON_SESSION_SETTINGS"';
