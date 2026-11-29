// Shown in place of the terminal panel for a project that lives on another tCon (T-44).
import "../remote/hosts.css";
import { hostsApi, STATE_LABEL, useHostOf } from "../remote/hosts";
import { splitRemotePath } from "../remote/paths";
import type { Project } from "../types";

export function RemoteProjectPanel({ project }: { project: Project }) {
  const host = useHostOf(project.rootPath);
  const where = splitRemotePath(project.rootPath)?.path ?? project.rootPath;
  return (
    <div className="remote-panel">
      <h3>
        <span className={`host-dot ${host?.state ?? "offline"}`} />
        {host ? host.name : "Unknown host"}
        <span style={{ color: "var(--fg-dim)", fontWeight: 400 }}>{host ? STATE_LABEL[host.state] : "not paired on this computer"}</span>
      </h3>
      <p>
        <code>{where}</code> lives on another tCon. Files, source control, search and the board work here as if it were local.
        Claude sessions and terminals run on the host and keep running when you close this tab.
      </p>
      <p>
        Not available yet: new terminals on the host, the built-in browser reaching the host's <code>localhost</code>, and dropping files into a remote terminal.
        {host && host.scope !== "terminal" && " This device may read" + (host.scope === "tasks" ? " and manage tasks only: saving files and git changes need the Terminal access level." : " only: saving files and git changes need the Terminal access level.")}
      </p>
      {host?.error && <p style={{ color: "var(--danger)" }}>{host.error}</p>}
      {host && host.state !== "online" && host.state !== "connecting" && (
        <button className="btn small primary" onClick={() => void hostsApi.connect(host.id)}>Reconnect</button>
      )}
    </div>
  );
}
