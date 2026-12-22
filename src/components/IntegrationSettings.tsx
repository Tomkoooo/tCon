// Settings → Claude integration: the tcon-tasks skill in every Claude account (version, update,
// install), the shared links of extra accounts, leftover account folders, and copying the skill
// into a repo for cloud sessions, and the `tcon` command and MCP server for Claude sessions.
import { useEffect, useState } from "react";
import { ask } from "@tauri-apps/plugin-dialog";
import { api } from "../api";
import { accountLabel, useAccounts } from "../store/accounts";
import { useWorkspace } from "../store/workspace";
import { KEEP_SKILL_SETTING, integrationNeedsAttention, useIntegration } from "../integration/store";
import type { CliStatus, LinkIssue, McpResult, SkillStatus } from "../types";
import { SettingRow, SettingsGroup, SettingsSection, useSetting } from "./settingsKit";
import { SocketStatusRow } from "./SocketStatusRow";
import { Badge, Toggle } from "./ui";

const tilde = (p: string) => p.replace(/^\/Users\/[^/]+/, "~").replace(/^\/home\/[^/]+/, "~");

function skillBadge(s: SkillStatus) {
  if (s.error)
    return (
      <Badge tone="warn" title={s.error}>
        Error
      </Badge>
    );
  switch (s.state) {
    case "current":
      return <Badge tone="ok">✓ {s.version}</Badge>;
    case "newer":
      return (
        <Badge tone="accent" title="Installed by a newer tCon build; left as is">
          ↑ {s.version}
        </Badge>
      );
    case "outdated":
      return (
        <Badge tone="warn" title="Older than this tCon version">
          ⚠ {s.version ?? "old"}
        </Badge>
      );
    default:
      return <Badge tone="warn">✗ Missing</Badge>;
  }
}

const PROBLEM: Record<LinkIssue["problem"], string> = {
  missing: "not linked",
  notLinked: "own copy (not shared)",
  wrongTarget: "links elsewhere",
};

export function IntegrationSection() {
  const [keep, setKeep] = useSetting<boolean>(KEEP_SKILL_SETTING, true);
  const st = useIntegration();
  const accounts = useAccounts((s) => s.accounts);
  const status = useAccounts((s) => s.status);
  const order = useWorkspace((s) => s.order);
  const projectMap = useWorkspace((s) => s.projects);
  const projects = order.map((id) => projectMap[id]).filter(Boolean);
  const [note, setNote] = useState<{ text: string; error?: boolean } | null>(null);
  const [cli, setCli] = useState<CliStatus | null>(null);
  const [mcp, setMcp] = useState<McpResult[]>([]);
  useEffect(() => void useIntegration.getState().check(), []);
  useEffect(() => void api.integrationCliStatus().then(setCli, () => {}), []);

  const labelFor = (dir: string) => {
    const a =
      accounts.find((x) => (x.configDir ?? "") === dir) ??
      (dir.endsWith("/.claude") ? accounts.find((x) => !x.configDir) : undefined);
    return a ? accountLabel(a, status[a.id]) : tilde(dir);
  };
  const run = async (fn: () => Promise<string>) => {
    try {
      const text = await fn();
      setNote(text ? { text, error: text.startsWith("Couldn't") } : null);
    } catch (e) {
      setNote({ text: String(e), error: true });
    }
  };
  const installCli = () =>
    run(async () => {
      setCli(await api.integrationInstallCli());
      return "The tcon command is installed.";
    });
  const installMcp = () =>
    run(async () => {
      const dirs = ["", ...accounts.map((a) => a.configDir).filter((d): d is string => !!d)];
      const results = await api.integrationInstallMcp(dirs);
      setMcp(results);
      setCli(await api.integrationCliStatus());
      return results.every((r) => r.ok)
        ? "Added the tcon MCP server to every account."
        : "Couldn't add the MCP server to every account.";
    });
  const brokenLinks = Object.values(st.links).some((l) => l.length > 0);
  const attention = integrationNeedsAttention(st);

  const updateAll = () => run(async () => (await st.updateAll(true)) || "Everything is up to date.");
  const repair = () =>
    run(async () => {
      const ok = await ask(
        "Re-link the shared items (skills, CLAUDE.md, settings…) of every account to ~/.claude?\n\nA real file or folder in the way is renamed to <name>.tcon-backup-<time>, not deleted.",
        { title: "Repair account links", kind: "warning" },
      );
      if (!ok) return "";
      const backups = await st.repairLinks();
      return backups.length ? `Links repaired. Moved aside: ${backups.map(tilde).join(", ")}` : "Links repaired.";
    });
  const removeOrphan = (dir: string) =>
    run(async () => {
      const auth = await api.claudeAuthStatus(dir).catch(() => null);
      if (auth?.loggedIn) {
        if (
          !(await ask(
            `${tilde(dir)} is still logged in${auth.email ? ` as ${auth.email}` : ""}.\n\nLog it out and remove the folder?`,
            { title: "Remove account folder", kind: "warning" },
          ))
        )
          return "";
        await api.claudeAuthLogout(dir);
      } else if (
        !(await ask(
          `Remove ${tilde(dir)}?\n\nIt isn't used by any account in tCon. Links inside it are removed, not what they point to.`,
          { title: "Remove account folder", kind: "warning" },
        ))
      ) {
        return "";
      }
      await st.removeOrphan(dir);
      return `Removed ${tilde(dir)}.`;
    });
  const copyToRepo = (root: string, name: string) =>
    run(async () => {
      const ok = await ask(
        `Copy the tcon-tasks skill into ${name}/.claude/skills?\n\nCommit it only if this repository may contain it (it is visible to anyone who can read the repo). Cloud Claude sessions on the repo then know the task protocol.`,
        { title: "Add skill to repository", kind: "info" },
      );
      if (!ok) return "";
      return `Copied to ${tilde(await api.skillInstallRepo(root))}. Commit it to use it in cloud sessions.`;
    });

  return (
    <SettingsSection
      id="integration"
      title="Claude integration"
      description="tCon installs the tcon-tasks skill into every Claude account so any Claude session can work the task board. It is checked when tCon starts, so an app update updates every copy."
    >
      <SettingRow
        label="tcon-tasks skill"
        keywords="skill update version install account claude integration status check"
        stacked
        hideLabel
        modified={false}
      >
        <div className="account-cards">
          {st.skills.map((s) => {
            const issues = st.links[s.configDir] ?? [];
            return (
              <div key={s.configDir} className="account-card">
                <div className="account-card-main">
                  <div className="account-card-title">
                    <span className="account-card-name">{labelFor(s.configDir)}</span>
                    {skillBadge(s)}
                    {s.linkedTo && <Badge title={`Shares the skills folder of ${tilde(s.linkedTo)}`}>↗ shared</Badge>}
                  </div>
                  <div className="account-card-sub">
                    <code title={s.path}>{tilde(s.configDir)}</code>
                  </div>
                  {issues.length > 0 && (
                    <div className="account-card-sub">
                      <span className="state-dot warn" />
                      {issues.map((i) => `${i.item}: ${PROBLEM[i.problem]}`).join(" · ")}
                    </div>
                  )}
                  {s.error && <div className="settings-error">{s.error}</div>}
                </div>
              </div>
            );
          })}
          <div className="row wrap account-actions">
            <button
              className={`btn small${attention ? " primary" : ""}`}
              disabled={st.checking}
              onClick={() => void updateAll()}
            >
              Update all
            </button>
            {brokenLinks && (
              <button className="btn small" disabled={st.checking} onClick={() => void repair()}>
                Repair links
              </button>
            )}
            <button className="btn small ghost" disabled={st.checking} onClick={() => void st.check()}>
              {st.checking ? "Checking…" : "Check now"}
            </button>
          </div>
          <p className="hint">
            tCon {st.appVersion ?? "…"} bundles the skill. Older copies are replaced, copies from a newer tCon build are
            left alone.
            {!keep && " Accounts without the skill only get it from Update all."}
          </p>
          {note && <div className={note.error ? "settings-error" : "hint"}>{note.text}</div>}
          {st.error && <div className="settings-error">{st.error}</div>}
        </div>
      </SettingRow>
      <SettingRow
        label="Keep the tcon-tasks skill installed"
        settingKey={KEEP_SKILL_SETTING}
        keywords="skill auto install update every account"
        description="Install the skill into accounts that don't have it when tCon starts. Off: only copies that already exist are updated."
      >
        <Toggle checked={keep} onChange={setKeep} />
      </SettingRow>

      <SettingsGroup title="tcon command and MCP server" />
      <SettingRow
        label="tcon command"
        stacked
        modified={false}
        keywords="cli command terminal tcon queue agents"
        description="Lets any Claude session or terminal manage tasks, the run queue, plans and agents (tcon tasks list, tcon queue add T-12, tcon agent status). Task commands work without tCon open; queue, plan and agent commands need it running."
      >
        <div className="account-cards">
          {cli && !cli.supported && <div className="hint">Not available on this system yet.</div>}
          {cli?.supported && (
            <div className="account-card-sub">
              <code title={cli.target ?? cli.link}>{tilde(cli.link)}</code>{" "}
              {cli.current ? (
                <Badge tone="ok">✓ installed</Badge>
              ) : cli.blocked ? (
                <Badge tone="warn" title="A file that isn't a link to tCon is in the way">
                  ⚠ in the way
                </Badge>
              ) : cli.target ? (
                <Badge tone="warn" title={`Points at ${cli.target}`}>
                  ⚠ points elsewhere
                </Badge>
              ) : (
                <Badge tone="warn">✗ not installed</Badge>
              )}
            </div>
          )}
          {cli?.supported && !cli.onPath && (
            <div className="hint">~/.local/bin isn't on your PATH yet; add it to use `tcon` in a terminal.</div>
          )}
          <div className="row wrap account-actions">
            <button className="btn small" disabled={!cli?.supported || cli.blocked} onClick={() => void installCli()}>
              {cli?.current ? "Reinstall" : "Install"}
            </button>
            <button className="btn small" disabled={!cli?.supported || cli.blocked} onClick={() => void installMcp()}>
              Add MCP server to Claude
            </button>
          </div>
          {mcp.map((r) => (
            <div key={r.configDir} className={r.ok ? "hint" : "settings-error"}>
              {r.configDir ? labelFor(r.configDir) : "Default account"}: {r.message}
            </div>
          ))}
          <p className="hint">
            The MCP server runs `tcon mcp` and is added with `claude mcp add --scope user` for the default account and
            every account listed above.
          </p>
        </div>
      </SettingRow>
      <SocketStatusRow />

      {st.orphans.length > 0 && (
        <>
          <SettingsGroup title="Leftover account folders" />
          <SettingRow
            label="Leftover account folders"
            hideLabel
            stacked
            modified={false}
            keywords="orphan account folder remove cleanup claude-accounts"
            description="Folders in ~/.claude-accounts that no account in tCon uses (an account was removed)."
          >
            <div className="account-cards">
              {st.orphans.map((o) => (
                <div key={o.dir} className="account-card">
                  <div className="account-card-main">
                    <div className="account-card-sub">
                      <code>{tilde(o.dir)}</code>
                    </div>
                    {o.hasCredentials && (
                      <div className="hint">Holds a saved login file; log it out with Claude Code first.</div>
                    )}
                  </div>
                  <div className="account-card-actions">
                    <button
                      className="btn small ghost"
                      disabled={o.hasCredentials || st.checking}
                      onClick={() => void removeOrphan(o.dir)}
                    >
                      Remove
                    </button>
                  </div>
                </div>
              ))}
            </div>
          </SettingRow>
        </>
      )}

      {projects.length > 0 && (
        <>
          <SettingsGroup title="Cloud sessions" />
          <SettingRow
            label="Add the skill to a repository"
            stacked
            modified={false}
            keywords="cloud web claude.ai code session repo repository skill copy .claude/skills"
            description="Cloud sessions (claude.ai/code) don't see your local accounts. Copy the skill into a project's .claude/skills and commit it, or upload it to your claude.ai account's skills."
          >
            <div className="row wrap">
              {projects.map((p) => (
                <button
                  key={p.id}
                  className="btn small"
                  title={tilde(p.rootPath)}
                  onClick={() => void copyToRepo(p.rootPath, p.name)}
                >
                  {p.name}
                </button>
              ))}
            </div>
          </SettingRow>
        </>
      )}
    </SettingsSection>
  );
}
