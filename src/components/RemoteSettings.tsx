// Settings → Remote: let another device (phone, another tCon, a web page) control this tCon.
// The server is tcon-host embedded in the app (src-tauri/src/remote/host.rs); pairing and the
// security model are in docs/remote-security.md. Off by default.
import { useEffect, useState } from "react";
import {
  DEFAULT_REMOTE_PORT,
  REMOTE_BIND_KEY,
  REMOTE_ENABLED_KEY,
  REMOTE_KEEP_AWAKE_KEY,
  REMOTE_PORT_KEY,
  refreshRemote,
  useRemote,
} from "../remote/bridge";
import { remoteApi, type PairOffer, type PendingPairing, type RemoteBind, type RemoteScope } from "../remote/api";
import { SettingRow, SettingsGroup, SettingsSection, useSetting } from "./settingsKit";
import { Badge, CommitInput, Segmented, Select, Toggle } from "./ui";

const SCOPE_HELP: Record<RemoteScope, string> = {
  view: "boards and agent status",
  tasks: "also create, queue and update tasks",
  terminal: "also type into terminals (runs commands as you)",
};

function ago(unix: number): string {
  if (!unix) return "never";
  const s = Math.max(0, Math.round(Date.now() / 1000 - unix));
  if (s < 60) return "just now";
  if (s < 3600) return `${Math.round(s / 60)} min ago`;
  if (s < 86400) return `${Math.round(s / 3600)} h ago`;
  return `${Math.round(s / 86400)} d ago`;
}

function Pending({ p }: { p: PendingPairing }) {
  const [scope, setScope] = useState<RemoteScope>("view");
  const [code, setCode] = useState("");
  const [error, setError] = useState<string | null>(null);
  const approve = async () => {
    try {
      await remoteApi.pairConfirm(p.id, scope, scope === "terminal" ? code : undefined);
      setError(null);
    } catch (e) {
      setError(String(e));
    }
    void refreshRemote();
  };
  return (
    <div className="setting-row stacked">
      <div className="setting-text">
        <div className="setting-label">Pair “{p.name}”?</div>
        <div className="setting-desc">
          Device fingerprint <code>{p.fingerprint}</code>. Approve only a device you just scanned the code with.
        </div>
      </div>
      <div className="setting-control">
        <div className="row wrap">
          <Select value={scope} onChange={(v) => setScope(v as RemoteScope)} ariaLabel="Access level">
            {(Object.keys(SCOPE_HELP) as RemoteScope[]).map((s) => (
              <option key={s} value={s}>
                {s[0].toUpperCase() + s.slice(1)}: {SCOPE_HELP[s]}
              </option>
            ))}
          </Select>
          {scope === "terminal" && (
            <input
              className="ui-input mono"
              style={{ width: 110 }}
              placeholder={p.terminalCode}
              inputMode="numeric"
              value={code}
              onChange={(e) => setCode(e.target.value)}
              title={`Type ${p.terminalCode} to allow terminal access`}
            />
          )}
          <button className="btn small primary" onClick={approve}>
            Approve
          </button>
          <button className="btn small" onClick={() => remoteApi.pairReject(p.id).then(refreshRemote)}>
            Decline
          </button>
        </div>
        {scope === "terminal" && (
          <div className="hint">
            Terminal access runs commands as you. Type <code>{p.terminalCode}</code> to confirm.
          </div>
        )}
        {error && (
          <div className="hint" style={{ color: "var(--danger)" }}>
            {error}
          </div>
        )}
      </div>
    </div>
  );
}

function TokenRow({ listening, address, web }: { listening: boolean; address: string | null; web: boolean }) {
  const [copied, setCopied] = useState(false);
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(await remoteApi.token());
      setCopied(true);
      window.setTimeout(() => setCopied(false), 2000);
    } catch {
      /* clipboard refused */
    }
  };
  return (
    <SettingRow
      label="Phone web app"
      keywords="pwa phone web app token sign in browser"
      description={
        !listening ? (
          "Turn on remote control first."
        ) : web ? (
          <>
            Open <code>{address}</code> on the device and sign in with the access token. The token has full access, like
            this computer: share it only with your own devices.
          </>
        ) : (
          <>
            This build has no phone web app files, so <code>{address}</code> serves the API only (
            <code>docs/host-api.md</code>). The access token has full access.
          </>
        )
      }
    >
      <button className="btn small" disabled={!listening} onClick={copy}>
        {copied ? "Copied" : "Copy access token"}
      </button>
    </SettingRow>
  );
}

export function RemoteSection() {
  const [enabled, setEnabled] = useSetting<boolean>(REMOTE_ENABLED_KEY, false);
  const [bind, setBind] = useSetting<string>(REMOTE_BIND_KEY, "loopback");
  const [port, setPort] = useSetting<number>(REMOTE_PORT_KEY, DEFAULT_REMOTE_PORT);
  const [keepAwake, setKeepAwake] = useSetting<boolean>(REMOTE_KEEP_AWAKE_KEY, false);
  const status = useRemote((s) => s.status);
  const [offer, setOffer] = useState<PairOffer | null>(null);
  const [pairError, setPairError] = useState<string | null>(null);

  useEffect(() => {
    void refreshRemote();
    // Pending approvals expire and devices show up; the bridge refreshes on events, this covers the rest.
    const t = window.setInterval(() => void refreshRemote(), 5000);
    return () => window.clearInterval(t);
  }, []);
  useEffect(() => {
    if (!enabled) setOffer(null);
  }, [enabled]);

  const startPairing = async () => {
    try {
      setPairError(null);
      setOffer(await remoteApi.pairStart());
    } catch (e) {
      setPairError(String(e));
    }
  };
  const live = status?.devices.filter((d) => !d.revoked) ?? [];
  const revoked = status?.devices.filter((d) => d.revoked) ?? [];
  const connected = new Set(status?.connected.map((c) => c.who));

  return (
    <SettingsSection
      id="remote"
      title="Remote"
      description="Leave tCon running on this computer and start tasks from your phone, another tCon or a web page. Nothing listens until you turn it on, and every device is approved here once."
    >
      <SettingRow
        label="Allow remote control"
        settingKey={REMOTE_ENABLED_KEY}
        keywords="remote host server phone pwa websocket listen"
        description={
          status?.error ? (
            <span style={{ color: "var(--danger)" }}>{status.error}</span>
          ) : status?.listening ? (
            <>
              Listening on <code>{status.address}</code>
              {status.fingerprint && (
                <>
                  {" "}
                  · host fingerprint <code>{status.fingerprint}</code>
                </>
              )}
            </>
          ) : (
            "Off. This computer doesn't accept connections."
          )
        }
      >
        <Toggle checked={enabled} onChange={setEnabled} />
      </SettingRow>

      <SettingRow
        label="Reachable from"
        settingKey={REMOTE_BIND_KEY}
        keywords="bind interface loopback tailnet tailscale lan address"
        description="Loopback: only this computer (for tunnels and testing). Tailnet: your Tailscale network, which is already encrypted. LAN needs the end-to-end encrypted channel and isn't available yet."
      >
        <Segmented<RemoteBind>
          value={(["loopback", "tailnet", "lan"].includes(bind) ? bind : "loopback") as RemoteBind}
          onChange={setBind}
          ariaLabel="Reachable from"
          options={[
            { value: "loopback", label: "This computer" },
            { value: "tailnet", label: "Tailnet" },
            { value: "lan", label: "LAN", title: "Not available yet: needs the encrypted channel" },
          ]}
        />
      </SettingRow>

      <SettingRow label="Port" settingKey={REMOTE_PORT_KEY} keywords="port tcp" description="1024 or higher.">
        <CommitInput
          type="number"
          mono
          width={90}
          min={1024}
          max={65535}
          value={String(port)}
          onCommit={(v) => {
            const n = Math.round(Number(v));
            if (n >= 1024 && n <= 65535) setPort(n);
          }}
        />
      </SettingRow>

      <SettingRow
        label="Keep this computer awake while agents work"
        settingKey={REMOTE_KEEP_AWAKE_KEY}
        keywords="sleep caffeinate inhibit awake power lid"
        description="A sleeping computer can't be reached. This stops idle sleep while agents run; a closed laptop lid still sleeps."
      >
        <Toggle checked={keepAwake} onChange={setKeepAwake} />
      </SettingRow>

      <TokenRow listening={!!status?.listening} address={status?.address ?? null} web={!!status?.web} />

      <SettingsGroup title="Pair a device" />
      {status?.pending.map((p) => (
        <Pending key={p.id} p={p} />
      ))}
      <SettingRow
        label="Pair a new device"
        keywords="pair qr code link phone add"
        stacked
        description="Creates a one-time link, valid for two minutes. Enter it on the other device, then approve it here."
      >
        <div className="row wrap">
          <button className="btn small primary" disabled={!status?.listening} onClick={startPairing}>
            Create pairing link
          </button>
          {offer && (
            <button
              className="btn small"
              onClick={() => {
                void remoteApi.pairCancel();
                setOffer(null);
              }}
            >
              Cancel
            </button>
          )}
          {!status?.listening && <span className="hint">Turn on remote control first.</span>}
        </div>
        {pairError && (
          <div className="hint" style={{ color: "var(--danger)" }}>
            {pairError}
          </div>
        )}
        {offer && (
          <div className="stack" style={{ marginTop: "var(--sp-2)" }}>
            <div className="hint">
              On the device, connect to <code>{offer.url}</code> and pair with this link:
            </div>
            <input className="ui-input mono" readOnly value={offer.link} onFocus={(e) => e.currentTarget.select()} />
            <div className="hint">
              Host fingerprint <code>{offer.fingerprint}</code>. It should match on the device.
            </div>
          </div>
        )}
      </SettingRow>

      <SettingsGroup title="Paired devices" />
      {live.length === 0 && (
        <SettingRow label="No devices" hideLabel keywords="devices paired list" description="No device is paired yet.">
          {null}
        </SettingRow>
      )}
      {live.map((d) => (
        <SettingRow
          key={d.id}
          label={d.name}
          keywords="device paired revoke"
          description={
            <>
              <Badge tone={d.scope === "terminal" ? "warn" : "neutral"} title={SCOPE_HELP[d.scope]}>
                {d.scope}
              </Badge>{" "}
              {connected.has(d.id) ? <Badge tone="ok">connected</Badge> : <>last seen {ago(d.lastSeen)}</>}
              {d.expiresAt ? <> · expires {new Date(d.expiresAt * 1000).toLocaleDateString()}</> : null}
            </>
          }
        >
          <button className="btn small danger" onClick={() => remoteApi.revoke(d.id).then(refreshRemote)}>
            Revoke
          </button>
        </SettingRow>
      ))}
      {revoked.map((d) => (
        <SettingRow
          key={d.id}
          label={d.name}
          keywords="device revoked forget"
          description={
            <>
              <Badge tone="neutral">revoked</Badge> last seen {ago(d.lastSeen)}
            </>
          }
        >
          <button className="btn small" onClick={() => remoteApi.forget(d.id).then(refreshRemote)}>
            Forget
          </button>
        </SettingRow>
      ))}
      {(live.length > 0 || (status?.connected.length ?? 0) > 0) && (
        <SettingRow
          label="Disconnect all"
          keywords="kill switch revoke all disconnect"
          description="Revokes every paired device and closes every open connection at once, including ones signed in with the access token."
        >
          <button className="btn small danger" onClick={() => remoteApi.disconnectAll().then(refreshRemote)}>
            Disconnect all
          </button>
        </SettingRow>
      )}
    </SettingsSection>
  );
}
