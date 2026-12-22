// The Run queue's "Claude account" row: tie this board's agents to one account.
import { pumpQueue } from "../../tasks/agent";
import { boardAccount, queueAccountApi } from "../../tasks/queueAccount";
import { useTasks } from "../../tasks/store";
import { accountLabel, useAccounts } from "../../store/accounts";
import { Select } from "../ui";

export function QueueAccountRow({
  root,
  pin,
  reading,
}: {
  root: string;
  /** "default", a config dir, or null = follows the active account. */
  pin: string | null;
  reading: { short: string; long: string } | null | undefined;
}) {
  const accounts = useAccounts((a) => a.accounts);
  const status = useAccounts((a) => a.status);
  const value = (dir: string | null) => dir ?? "default";
  const known = pin === null || accounts.some((a) => value(a.configDir) === pin);
  const pick = async (v: string) => {
    try {
      await queueAccountApi.set(root, v);
    } catch (e) {
      useTasks.getState().setNotice(`Couldn't set the Claude account: ${e}`, true);
    }
    await boardAccount(root);
    void pumpQueue(root);
  };
  return (
    <>
      <span
        className="tkq-label"
        title="Run every agent of this board on one account, whatever the active account is. At a usage limit the queue waits for that account's reset."
      >
        Claude account
      </span>
      <Select ariaLabel="Claude account" value={pin ?? ""} onChange={(v) => void pick(v)}>
        <option value="">Active account (follows switching)</option>
        {accounts.map((a) => (
          <option key={a.id} value={value(a.configDir)}>
            {accountLabel(a, status[a.id])}
            {status[a.id]?.loggedIn === false ? " (logged out)" : ""}
          </option>
        ))}
        {!known && <option value={pin!}>{pin} (not in tCon)</option>}
      </Select>
      {pin !== null && (
        <>
          <span className="tkq-label">Its usage</span>
          <span className="tkq-sub" title={reading?.long}>
            {reading ? reading.short : "No reading yet"}
          </span>
        </>
      )}
    </>
  );
}
