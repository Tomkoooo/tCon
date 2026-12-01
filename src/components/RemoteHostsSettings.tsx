// Settings → Remote hosts: connect to another tCon and open its projects here (T-44).
// The other side is Settings → Remote on that computer ("Create pairing link"). Connections, keys
// and signing live in Rust (src-tauri/src/remote/client.rs); docs/remote-client.md.
import { useEffect, useState } from "react";
import "../remote/hosts.css";
import {
  hostsApi,
  openRemoteProject,
  refreshHosts,
  STATE_LABEL,
  useHosts,
  type HostProject,
  type PairStarted,
  type RemoteHost,
} from "../remote/hosts";
import { splitRemotePath } from "../remote/paths";
import { useWorkspace } from "../store/workspace";
import { SettingRow, SettingsGroup, SettingsSection } from "./settingsKit";
import { Badge } from "./ui";

const errText = (e: unknown) => (e instanceof Error ? e.message : String(e));

function HostRow({ host }: { host: RemoteHost }) {
  const [projects, setProjects] = useState<HostProject[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const setModal = useWorkspace((s) => s.setModal);
  const show = async () => {
    try {
      setError(null);
      setProjects(await hostsApi.projects(host.id));
    } catch (e) {
      setError(errText(e));
    }
  };
  const open = (p: HostProject) => {
    openRemoteProject(p.root, p.name);
    setModal(null);
  };
  const act = (f: () => Promise<unknown>) => () =>
    void f()
      .catch((e) => setError(errText(e)))
      .finally(refreshHosts);
  const online = host.state === "online";
  const stopped = host.state === "offline" || host.state === "denied";
  return (
    <SettingRow
      label={host.name}
      keywords="remote host connected projects open disconnect forget"
      stacked
      description={
        <>
          <span className={`host-dot ${host.state}`} /> {STATE_LABEL[host.state]}
          {online && host.latencyMs != null && <> · {host.latencyMs} ms</>}
          {host.scope && (
            <>
              {" "}
              · <Badge tone={host.scope === "terminal" ? "warn" : "neutral"}>{host.scope}</Badge>
            </>
          )}
          <>
            {" "}
            · <code>{host.url}</code> · host fingerprint <code>{host.fingerprint}</code>
          </>
          {host.error && <div style={{ color: "var(--danger)" }}>{host.error}</div>}
        </>
      }
    >
      <div className="host-row-actions">
        <button className="btn small primary" disabled={!online} onClick={show}>
          Open project…
        </button>
        {host.state !== "pairing" &&
          (stopped || host.state === "reconnecting" ? (
            <button className="btn small" onClick={act(() => hostsApi.connect(host.id))}>
              Connect
            </button>
          ) : (
            <button className="btn small" onClick={act(() => hostsApi.disconnect(host.id))}>
              Disconnect
            </button>
          ))}
        <button
          className="btn small danger"
          title="Remove this host and this computer's key for it. Revoke the device on the host too."
          onClick={act(() => hostsApi.forget(host.id))}
        >
          {host.state === "pairing" ? "Cancel" : "Forget"}
        </button>
      </div>
      {error && (
        <div className="hint" style={{ color: "var(--danger)" }}>
          {error}
        </div>
      )}
      {projects && (
        <div className="host-projects">
          {projects.length === 0 && <div className="hint">No projects are open on the host. Open one there first.</div>}
          {projects.map((p) => (
            <button
              key={p.root}
              className="btn small"
              style={{ justifyContent: "flex-start" }}
              onClick={() => open(p)}
              title={p.root}
            >
              {p.name} <code>{splitRemotePath(p.root)?.path ?? p.root}</code>
            </button>
          ))}
        </div>
      )}
    </SettingRow>
  );
}

export function RemoteHostsSection() {
  const hosts = useHosts((s) => s.hosts);
  const [link, setLink] = useState("");
  const [address, setAddress] = useState("");
  const [name, setName] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [started, setStarted] = useState<PairStarted | null>(null);

  useEffect(() => {
    void refreshHosts();
  }, []);

  const connect = async () => {
    setBusy(true);
    setError(null);
    try {
      setStarted(await hostsApi.pair(address.trim(), link.trim(), name.trim()));
      setLink("");
    } catch (e) {
      setError(errText(e));
    } finally {
      setBusy(false);
      void refreshHosts();
    }
  };
  const pending = started && hosts.find((h) => h.id === started.hostId);

  return (
    <SettingsSection
      id="remote-hosts"
      title="Remote hosts"
      description="Open a project that lives on another tCon (your main computer, a server) and work in it from here: files, source control, search and the board. Claude sessions and terminals stay on the host."
    >
      <SettingsGroup title="Paired hosts" />
      {hosts.length === 0 && (
        <SettingRow label="No hosts" hideLabel keywords="hosts remote none" description="Not paired with any host yet.">
          {null}
        </SettingRow>
      )}
      {hosts.map((h) => (
        <HostRow key={h.id} host={h} />
      ))}

      <SettingsGroup title="Connect to a host" />
      <SettingRow
        label="Connect to host…"
        keywords="connect pair host remote address link tailscale"
        stacked
        description={
          <>
            On the other computer open Settings → Remote, turn on remote access and press “Create pairing link”. Enter
            its address and the link here, then approve this device there. Choose the Terminal access level there if you
            want to save files from here.
          </>
        }
      >
        <div className="stack">
          <div className="row wrap">
            <input
              className="ui-input mono"
              style={{ width: 220 }}
              placeholder="http://100.64.0.2:7878"
              value={address}
              onChange={(e) => setAddress(e.target.value)}
              aria-label="Host address"
            />
            <input
              className="ui-input"
              style={{ width: 160 }}
              placeholder="This device's name"
              value={name}
              onChange={(e) => setName(e.target.value)}
              aria-label="Name of this device"
            />
          </div>
          <input
            className="ui-input mono"
            placeholder="tcon-pair:v1:…"
            value={link}
            onChange={(e) => setLink(e.target.value)}
            aria-label="Pairing link"
          />
          <div className="row wrap">
            <button
              className="btn small primary"
              disabled={busy || !link.trim() || !address.trim()}
              onClick={() => void connect()}
            >
              {busy ? "Connecting…" : "Connect"}
            </button>
          </div>
          {error && (
            <div className="hint" style={{ color: "var(--danger)" }}>
              {error}
            </div>
          )}
          {started && pending?.state === "pairing" && (
            <div className="hint">
              Waiting for approval on the host. Check that its dialog shows this device's fingerprint{" "}
              <code>{started.deviceFingerprint}</code>, and that Settings → Remote there shows the host fingerprint{" "}
              <code>{started.hostFingerprint}</code>.
            </div>
          )}
          {started && pending && pending.state !== "pairing" && pending.state !== "denied" && (
            <div className="hint">Paired. The host appears above.</div>
          )}
        </div>
      </SettingRow>
    </SettingsSection>
  );
}
