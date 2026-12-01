// Shown in place of the terminal panel for a project that lives on another tCon (T-44).
// Terminals and Claude sessions run on the host; with the Terminal access level this shows the
// recent output of the host's agents (read-only, refreshed every few seconds).
import { useEffect, useState } from "react";
import "../remote/hosts.css";
import { hostsApi, STATE_LABEL, useHostOf } from "../remote/hosts";
import { remoteAgents } from "../remote/agents";
import { splitRemotePath } from "../remote/paths";
import { useTasks } from "../tasks/store";
import type { Project } from "../types";

const ACTIVE = new Set(["running", "blocked", "planning", "limited"]);
const TAIL_EVERY_MS = 3000;

function AgentOutput({ root, id }: { root: string; id: string }) {
  const [text, setText] = useState("");
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    let alive = true;
    const load = () =>
      remoteAgents
        .tail(root, id, 200)
        .then((r) => alive && (setText(r.text), setError(null)))
        .catch((e) => alive && setError(e instanceof Error ? e.message : String(e)));
    void load();
    const t = window.setInterval(load, TAIL_EVERY_MS);
    return () => {
      alive = false;
      window.clearInterval(t);
    };
  }, [root, id]);
  if (error) return <p style={{ color: "var(--danger)" }}>{error}</p>;
  return <pre className="remote-tail">{text || "(no output yet)"}</pre>;
}

export function RemoteProjectPanel({ project }: { project: Project }) {
  const host = useHostOf(project.rootPath);
  const where = splitRemotePath(project.rootPath)?.path ?? project.rootPath;
  const tasks = useTasks((s) => s.boards[project.rootPath]?.state?.tasks);
  const active = (tasks ?? []).filter((t) => ACTIVE.has(t.agent));
  const [shown, setShown] = useState<string | null>(null);
  const canTail = host?.scope === "terminal" && host.state === "online";

  return (
    <div className="remote-panel">
      <h3>
        <span className={`host-dot ${host?.state ?? "offline"}`} />
        {host ? host.name : "Unknown host"}
        <span className="remote-panel-state">{host ? STATE_LABEL[host.state] : "not paired on this computer"}</span>
      </h3>
      <p>
        <code>{where}</code> lives on another tCon. Files, source control, search and the board work here as if it were
        local. Claude sessions and terminals run on the host and keep running when you close this tab.
      </p>
      <p>
        Not available yet: new terminals on the host, typing into its terminals, git changes, new files, the built-in
        browser reaching the host's <code>localhost</code>, and dropping files into a remote terminal.
        {host?.scope && host.scope !== "terminal" && " Saving files needs the Terminal access level on the host."}
      </p>
      {host?.error && <p style={{ color: "var(--danger)" }}>{host.error}</p>}
      {host && (host.state === "offline" || host.state === "denied" || host.state === "reconnecting") && (
        <button className="btn small primary" onClick={() => void hostsApi.connect(host.id)}>
          Reconnect
        </button>
      )}
      {active.length > 0 && (
        <div className="host-projects">
          <strong>Agents on the host</strong>
          {active.map((t) => (
            <div key={t.id}>
              <button
                className="btn small"
                disabled={!canTail}
                title={canTail ? "Show its recent output" : "Needs the Terminal access level"}
                onClick={() => setShown(shown === t.id ? null : t.id)}
              >
                {t.id} · {t.title} · {t.agent}
              </button>
              {shown === t.id && canTail && <AgentOutput root={project.rootPath} id={t.id} />}
            </div>
          ))}
        </div>
      )}
    </div>
  );
}
