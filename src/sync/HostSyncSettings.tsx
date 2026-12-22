// Settings → Sync → "Board sync with a host" (T-104): connect to a tcon-host and keep the boards
// of the open projects in step with it, live. The token goes to Rust once and is never read back.
import { useEffect, useState } from "react";
import { SettingRow, SettingsGroup, useSetting } from "../components/settingsKit";
import { Badge, Toggle } from "../components/ui";
import { boardSyncApi, type ProjectSyncState } from "./api";
import { SYNC_LIVE_KEY, SYNC_REGISTER_KEY, setSnapshot, useBoardSync } from "./live";
import { WorkspaceSync } from "./WorkspaceSync";
import "./sync.css";

const TONE: Record<ProjectSyncState, "neutral" | "ok" | "warn" | "accent"> = {
  waiting: "neutral",
  syncing: "accent",
  "in-sync": "ok",
  pending: "accent",
  conflicts: "warn",
  offline: "warn",
  "not-on-host": "neutral",
  error: "warn",
};

const base = (p: string) => p.split("/").filter(Boolean).pop() ?? p;

export function HostSyncGroup() {
  const snap = useBoardSync((s) => s.snap);
  const [live, setLive] = useSetting(SYNC_LIVE_KEY, true);
  const [register, setRegister] = useSetting(SYNC_REGISTER_KEY, true);
  const [url, setUrl] = useState("");
  const [token, setToken] = useState("");
  const [msg, setMsg] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    void boardSyncApi
      .status()
      .then(setSnapshot)
      .catch(() => {});
  }, []);
  useEffect(() => {
    if (snap?.url) setUrl((u) => u || snap.url);
  }, [snap?.url]);

  const run = async (f: () => Promise<string>) => {
    setBusy(true);
    setMsg(null);
    try {
      setMsg(await f());
    } catch (e) {
      setMsg(String(e));
    } finally {
      setBusy(false);
    }
  };
  const connect = () =>
    run(async () => {
      setSnapshot(await boardSyncApi.connect(url, token));
      setToken("");
      return "Connected. The open projects sync now.";
    });
  const disconnect = () =>
    run(async () => {
      setSnapshot(await boardSyncApi.disconnect());
      return "Disconnected. The boards stay as they are.";
    });

  return (
    <>
      <SettingsGroup title="Board sync with a host" />
      <SettingRow
        label="Host"
        keywords="sync host tcon-host board tasks url token https tailscale"
        description={
          snap?.configured
            ? `Connected to ${snap.url}${snap.connected ? " (live)" : snap.error ? ` — ${snap.error}` : ""}.`
            : "The host's address (the one the phone app opens, e.g. https://<machine>.<tailnet>.ts.net) and its token (`tcon-host token` on the host). Task cards, plans and reviews sync both ways; Claude sessions, credentials and .env files never do."
        }
        stacked
      >
        <div className="sync-host-form">
          <input
            type="url"
            value={url}
            placeholder="https://host.tailnet.ts.net"
            onChange={(e) => setUrl(e.target.value)}
            aria-label="Host URL"
          />
          <input
            type="password"
            value={token}
            placeholder={snap?.configured ? "Token (saved; paste to change)" : "Token"}
            onChange={(e) => setToken(e.target.value)}
            autoComplete="off"
            aria-label="Host token"
          />
          <button className="btn small" disabled={busy || !url || !token} onClick={connect}>
            Connect
          </button>
          {snap?.configured && (
            <button className="btn small" disabled={busy} onClick={disconnect}>
              Disconnect
            </button>
          )}
        </div>
        {msg && <div className="setting-desc">{msg}</div>}
      </SettingRow>
      <SettingRow
        label="Live sync"
        settingKey={SYNC_LIVE_KEY}
        keywords="sync live background automatic board host"
        description="Sync a project's board a moment after it changes here or on the host, so the host and the phone app show your work live. Off: sync only with `tcon sync now`."
      >
        <Toggle checked={live} onChange={setLive} />
      </SettingRow>
      <SettingRow
        label="Add new projects to the host"
        settingKey={SYNC_REGISTER_KEY}
        keywords="sync register new project host git remote"
        description="An open project that has a board and a git remote, but isn't on the host yet, is registered there. The host clones it (with its own git credentials) when an agent first runs."
      >
        <Toggle checked={register} onChange={setRegister} />
      </SettingRow>
      {snap?.configured && snap.projects.length > 0 && (
        <SettingRow label="Projects" keywords="sync status conflicts offline" stacked>
          <div className="sync-projects">
            {snap.projects.map((p) => (
              <div key={p.root} className="sync-project" title={p.error || p.root}>
                <span className="sync-project-name">{base(p.root)}</span>
                <Badge tone={TONE[p.state]}>{p.state}</Badge>
                {p.workspace && <WorkspaceSync root={p.root} onHost={p.state !== "not-on-host"} />}
                {p.state === "not-on-host" && !p.workspace && (
                  <span className="setting-desc">it needs a git remote (or run `tcon sync now --by-name` once)</span>
                )}
                {p.conflicts.length > 0 && (
                  <span className="setting-desc">
                    {p.conflicts.map((c) => base(c)).join(", ")}: `tcon sync resolve &lt;id&gt; mine|theirs|both`
                  </span>
                )}
              </div>
            ))}
            <button className="btn small" disabled={!live} onClick={() => void boardSyncApi.now()}>
              Sync now
            </button>
          </div>
        </SettingRow>
      )}
    </>
  );
}
