import { jumpToAttention } from "../commands";
import { useWorkspace } from "../store/workspace";
import { useTheming } from "../theming/store";
import { MODEL_SETTING, modelLabel, normalizeModel } from "../claudeModel";
import { ClaudeMark, Icon } from "./icons";
import { AgentStatusItem } from "./tasks/AgentStatus";
import { useRemote } from "../remote/bridge";
import "../remote/hosts.css";
import { STATE_LABEL, useHostOf } from "../remote/hosts";
import { splitRemotePath } from "../remote/paths";

export function StatusBar() {
  const project = useWorkspace((s) => (s.activeProjectId ? s.projects[s.activeProjectId] : null));
  const git = useWorkspace((s) => (s.activeProjectId ? s.gitStatus[s.activeProjectId] : null));
  const counts = useWorkspace((s) => {
    const c = { working: 0, blocked: 0, done: 0 };
    for (const st of Object.values(s.statuses)) {
      if (st.state === "working") c.working++;
      else if (st.state === "blocked") c.blocked++;
      else if (st.state === "done" && !st.seen) c.done++;
    }
    return `${c.working}/${c.blocked}/${c.done}`;
  });
  const [working, blocked, done] = counts.split("/").map(Number);
  const updateProject = useWorkspace((s) => s.updateProject);
  const setModal = useWorkspace((s) => s.setModal);
  const globalModel = useTheming((s) => normalizeModel(s.settings[MODEL_SETTING]));
  const override = project?.claudeModel ? normalizeModel(project.claudeModel) : null;
  const model = override ?? globalModel;
  const remote = useRemote((s) => s.status);
  const remoteHost = useHostOf(project?.rootPath);
  const remoteConnected = remote?.connected.length ?? 0;
  const remotePending = remote?.pending.length ?? 0;

  return (
    <div className="statusbar">
      {project && (
        <>
          <span className="sb-item path" title={project.rootPath}>{(splitRemotePath(project.rootPath)?.path ?? project.rootPath).replace(/^\/Users\/[^/]+/, "~")}</span>
          {remoteHost && (
            <button className="sb-item clickable" title={`Remote host ${remoteHost.name}: ${STATE_LABEL[remoteHost.state]}${remoteHost.error ? ` (${remoteHost.error})` : ""}`} onClick={() => setModal({ kind: "profiles", section: "remote-hosts" })}>
              <span className={`host-dot ${remoteHost.state}`} />
              {remoteHost.name}{remoteHost.state === "online" ? (remoteHost.latencyMs != null ? ` · ${remoteHost.latencyMs} ms` : "") : ` · ${STATE_LABEL[remoteHost.state]}`}
            </button>
          )}
          {git?.isRepo && (
            <button className="sb-item clickable" title="Source Control (⇧⌘G)" onClick={() => updateProject(project.id, { sidebarOpen: true, sidebarTab: "git" })}>
              <Icon name="branch" size={12} />
              {git.branch ?? git.head ?? "detached"}
              {git.dirty && <span className="sb-sep">· {git.files.length} changed</span>}
              {git.ahead > 0 && <span className="sb-sync" title={`${git.ahead} to push`}><Icon name="arrowUp" size={12} />{git.ahead}</span>}
              {git.behind > 0 && <span className="sb-sync" title={`${git.behind} to pull`}><Icon name="arrowDown" size={12} />{git.behind}</span>}
            </button>
          )}
        </>
      )}
      <span className="spacer" />
      {remote?.listening && (remoteConnected > 0 || remotePending > 0) && (
        <button
          className={`sb-item clickable${remotePending ? " attn" : ""}`}
          title={remotePending ? "A device asks to pair: open Remote settings" : `Controlled from: ${remote.connected.map((c) => c.name).join(", ")}`}
          onClick={() => setModal({ kind: "profiles", section: "remote" })}
        >
          <Icon name="globe" size={12} />
          {remotePending ? "Pairing request" : remoteConnected === 1 ? remote.connected[0].name : `${remoteConnected} devices`}
        </button>
      )}
      <AgentStatusItem />
      {working > 0 && <span className="sb-item"><span className="sb-pip working" />{working} working</span>}
      {blocked > 0 && <button className="sb-item clickable attn" onClick={jumpToAttention} title="Jump to it (⌘J)"><span className="sb-pip" />{blocked} need{blocked === 1 ? "s" : ""} you</button>}
      {done > 0 && <button className="sb-item clickable ok" onClick={jumpToAttention} title="Jump to it (⌘J)"><Icon name="check" size={12} />{done} done</button>}
      {project && (
        <button
          className="sb-item clickable"
          title={override ? "Claude model for this project" : "Default Claude model for new sessions"}
          onClick={() => setModal(override ? { kind: "projectSettings", projectId: project.id } : { kind: "profiles", section: "claude" })}
        >
          <ClaudeMark size={11} />
          {modelLabel(model)}
          {override && <span className="sb-sep">· project</span>}
        </button>
      )}
    </div>
  );
}
