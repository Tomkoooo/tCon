// Settings → Remote hosts: connect to another tCon and open its projects here (T-44).
// The other side is Settings → Remote on that computer ("Create pairing link"). Connections, keys
// and signing live in Rust (src-tauri/src/remote/client.rs); docs/remote-client.md.
import { useEffect, useState } from "react";
import "../remote/hosts.css";
import { hostsApi, openRemoteProject, refreshHosts, STATE_LABEL, useHosts, type RemoteHost } from "../remote/hosts";
import { useWorkspace } from "../store/workspace";
import { splitRemotePath } from "../remote/paths";
import { SettingRow, SettingsGroup, SettingsSection } from "./settingsKit";
import { Badge } from "./ui";

function HostRow({ host }: { host: RemoteHost }) {
  const [projects, setProjects] = useState<string[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const setModal = useWorkspace((s) => s.setModal);
  const show = async () => {
    try {
      setError(null);
      setProjects(await hostsApi.projects(host.id));
    } catch (e) {
      setError(String(e));
    }
  };
  const open = (p: string) => {
    openRemoteProject(p, splitRemotePath(p)?.path.split("/").filter(Boolean).pop());
    setModal(null);
  };
  const online = host.state === "online";
  return (
    <SettingRow
      label={host.name}
      keywords="remote host connected projects open disconnect forget"
      stacked
      description={<>
        <span className={`host-dot ${host.state}`} /> {STATE_LABEL[host.state]}
        {online && host.latencyMs != null && <> · {host.latencyMs} ms</>}
        {host.scope && <> · <Badge tone={host.scope === "terminal" ? "warn" : "neutral"}>{host.scope}</Badge></>}
        <> · <code>{host.url.replace(/^ws:\/\//, "").replace(/\/ws$/, "")}</code> · fingerprint <code>{host.fingerprint}</code></>
        {host.error && <div style={{ color: "var(--danger)" }}>{host.error}</div>}
      </>}
    >
      <div className="host-row-actions">
        <button className="btn small primary" disabled={!online} onClick={show}>Open project…</button>
        {host.state === "offline" || host.state === "denied" || host.state === "reconnecting"
          ? <button className="btn small" onClick={() => hostsApi.connect(host.id)}>Connect</button>
          : <button className="btn small" onClick={() => hostsApi.disconnect(host.id)}>Disconnect</button>}
        <button className="btn small danger" title="Remove this host and this computer's key for it. Revoke the device on the host too." onClick={() => hostsApi.forget(host.id).then(refreshHosts)}>Forget</button>
      </div>
      {error && <div className="hint" style={{ color: "var(--danger)" }}>{error}</div>}
      {projects && (
        <div className="host-projects">
          {projects.length === 0 && <div className="hint">This host shares no projects yet. Open one on the host first.</div>}
          {projects.map((p) => (
            <button key={p} className="btn small" style={{ justifyContent: "flex-start" }} onClick={() => open(p)} title={p}>
              <code>{splitRemotePath(p)?.path ?? p}</code>
            </button>
          ))}
        </div>
      )}
    </SettingRow>
  );
}

export function RemoteHostsSection() {
  const { hosts, pairing } = useHosts();
  const [link, setLink] = useState("");
  const [address, setAddress] = useState("");
  const [name, setName] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [started, setStarted] = useState<{ code: string; fingerprint: string } | null>(null);

  useEffect(() => {
    void refreshHosts();
    const t = window.setInterval(() => void refreshHosts(), 3000);
    return () => window.clearInterval(t);
  }, []);

  const connect = async () => {
    setBusy(true);
    setError(null);
    try {
      setStarted(await hostsApi.pair(link.trim(), address.trim(), name.trim()));
      setLink("");
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
      void refreshHosts();
    }
  };
  const waiting = pairing?.state === "waiting";

  return (
    <SettingsSection
      id="remote-hosts"
      title="Remote hosts"
      description="Open a project that lives on another tCon (your main computer, a server) and work in it from here: files, source control, search and the board. Claude sessions stay on the host."
    >
      <SettingsGroup title="Paired hosts" />
      {hosts.length === 0 && <SettingRow label="No hosts" hideLabel keywords="hosts remote none" description="Not paired with any host yet." children={null} />}
      {hosts.map((h) => <HostRow key={h.id} host={h} />)}

      <SettingsGroup title="Connect to a host" />
      <SettingRow
        label="Connect to host…"
        keywords="connect pair host remote address link code tailscale"
        stacked
        description={<>On the other computer open Settings → Remote, turn on remote control and press “Create pairing link”. Enter its address (a Tailscale or LAN address with the port) and the link here, then approve this device there.</>}
      >
        <div className="stack">
          <div className="row wrap">
            <input className="ui-input mono" style={{ width: 200 }} placeholder="100.64.0.2:7878" value={address} onChange={(e) => setAddress(e.target.value)} aria-label="Host address" />
            <input className="ui-input" style={{ width: 160 }} placeholder="Name (optional)" value={name} onChange={(e) => setName(e.target.value)} aria-label="Name of this device" />
          </div>
          <input className="ui-input mono" placeholder="tcon-pair:v1:…" value={link} onChange={(e) => setLink(e.target.value)} aria-label="Pairing link" />
          <div className="row wrap">
            <button className="btn small primary" disabled={busy || waiting || !link.trim() || !address.trim()} onClick={connect}>{busy ? "Connecting…" : "Connect"}</button>
            {waiting && <button className="btn small" onClick={() => hostsApi.pairCancel().then(refreshHosts)}>Cancel</button>}
          </div>
          {error && <div className="hint" style={{ color: "var(--danger)" }}>{error}</div>}
          {waiting && (
            <div className="hint">
              Waiting for approval on the host. Check that it shows device fingerprint <code>{started?.fingerprint ?? ""}</code>…
              {" "}If you want Terminal access (saving files, git changes), type this code there: <code>{pairing?.code}</code>
            </div>
          )}
          {pairing?.state === "approved" && <div className="hint">Paired. The host appears above.</div>}
          {(pairing?.state === "rejected" || pairing?.state === "error") && <div className="hint" style={{ color: "var(--danger)" }}>{pairing.error}</div>}
        </div>
      </SettingRow>
    </SettingsSection>
  );
}
