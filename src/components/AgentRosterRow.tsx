// Settings → Claude: the roster of role agents (crates/tcon-core/src/tasks/roster.rs).
import { keepSkillInstalled, useIntegration } from "../integration/store";
import { useTheming } from "../theming/store";
import { SettingRow, useSetting } from "./settingsKit";
import { Toggle } from "./ui";

/** Roster of role agents; off unless true. */
export const AGENT_ROSTER_SETTING = "claude.eccAgents";

export function AgentRosterRow() {
  const [on] = useSetting<boolean>(AGENT_ROSTER_SETTING, false);
  const setSetting = useTheming((s) => s.setSetting);
  const roster = useIntegration((s) => s.roster);
  const kept = [...new Set(roster.flatMap((r) => r.kept))];
  const error = roster.find((r) => r.error)?.error;
  // Save first: the backend reads the setting from disk when it installs or removes the files.
  const change = (v: boolean) =>
    void setSetting(AGENT_ROSTER_SETTING, v).then(() => useIntegration.getState().updateAll(keepSkillInstalled()));
  return (
    <SettingRow
      label="Role agents"
      settingKey={AGENT_ROSTER_SETTING}
      keywords="roster ecc role planner architect reviewer security tdd build e2e docs subagent"
      description={
        <>
          Install eight agents (planner, architect, reviewers, test, build and docs specialists, adapted from ECC, MIT)
          that a card can ask for with its Role. Some run on Opus, so they can use more tokens.
          {kept.length > 0 && ` Your own files are kept: ${kept.join(", ")}.`}
          {error && ` Couldn't install: ${error}`}
        </>
      }
    >
      <Toggle checked={on} onChange={change} />
    </SettingRow>
  );
}
