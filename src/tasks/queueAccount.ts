// A board can be pinned to one Claude account: all its agents run on it, whatever the active
// account is, and it never switches. The pin is stored per machine by the backend
// (`tcon queue account` sets it too), so it is read again before every launch.
import { create } from "zustand";
import { invoke } from "../transport";
import { accountEnv, accountForConfigDir, accountLabel, useAccounts } from "../store/accounts";
import { pinnedLaunch, pinProblem } from "./queueAccountLogic.ts";

export interface QueueAccountInfo {
  /** "default", a config dir, or null = follows the active account. */
  account: string | null;
  missing: boolean;
  accounts: string[];
}

export const queueAccountApi = {
  get: (root: string) => invoke<QueueAccountInfo>("queue_account_get", { root }),
  set: (root: string, account: string) => invoke<QueueAccountInfo>("queue_account_set", { root, account }),
  bring: (configDir: string | null, cwd: string, session: string) =>
    invoke<void>("queue_account_bring", { configDir, cwd, session }),
  publish: (dirs: string[]) => invoke<void>("queue_account_publish", { dirs }),
};

/** The pin of each board last read (root → "default", a config dir or null), for the Run queue panel. */
export const useQueuePins = create<{ pins: Record<string, string | null> }>(() => ({ pins: {} }));

export interface BoardAccount {
  pinned: boolean;
  /** tCon's account id; undefined when the pinned one isn't in the app. */
  id: string | undefined;
  dir: string | null;
  /** Goes right before `claude` in an agent's command line. */
  prefix: string;
  env?: Record<string, string>;
  /** Set = start nothing for this board. */
  problem: string | null;
}

/** The account the agents of `root` run on. */
export async function boardAccount(root: string): Promise<BoardAccount> {
  // No backend (browser preview): nothing is pinned.
  const hasApp = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
  let pin: string | null = null;
  let missing = false;
  if (hasApp) {
    try {
      const info = await queueAccountApi.get(root);
      pin = info.account;
      missing = info.missing;
    } catch (e) {
      // Never guess: a pinned board must not start on another account.
      return {
        pinned: true,
        id: undefined,
        dir: null,
        prefix: "",
        problem: `Couldn't read the board's Claude account (${e})`,
      };
    }
  }
  if (useQueuePins.getState().pins[root] !== pin) useQueuePins.setState((s) => ({ pins: { ...s.pins, [root]: pin } }));
  const acc = useAccounts.getState();
  if (pin === null) {
    return {
      pinned: false,
      id: acc.activeId,
      dir: accountEnv().CLAUDE_CONFIG_DIR ?? null,
      prefix: "",
      problem: null,
    };
  }
  const dir = pin === "default" ? null : pin;
  const account = accountForConfigDir(dir);
  const status = account ? acc.status[account.id] : undefined;
  const problem = pinProblem(
    account ? accountLabel(account, status) : pin,
    missing || !account,
    // A failed status check says nothing about the login.
    status && !("error" in status) ? status.loggedIn : undefined,
  );
  return { pinned: true, id: account?.id, dir, ...pinnedLaunch(pin), problem };
}

/** Keep the backend's copy of the app's accounts current (the CLI names them from it). */
export function installQueueAccounts(): () => void {
  if (!("__TAURI_INTERNALS__" in window)) return () => {};
  const publish = () =>
    void queueAccountApi
      .publish(useAccounts.getState().accounts.flatMap((a) => (a.configDir ? [a.configDir] : [])))
      .catch(() => {});
  if (useAccounts.getState().accounts.length > 1) publish();
  return useAccounts.subscribe((s, prev) => {
    if (s.accounts !== prev.accounts) publish();
  });
}
