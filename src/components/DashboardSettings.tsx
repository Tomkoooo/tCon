// Settings → Dashboard: when the cross-project dashboard flags a task (src/tasks/overview.ts).
import { SettingRow, SettingsSection, useSetting } from "./settingsKit";
import { CommitInput, Toggle } from "./ui";
import { DASH_BAR_SETTING } from "../browser/barOrder";
import { DASH_INBOX, DASH_REVIEW, DASH_STALE } from "./tasks/Dashboard";
import { DEFAULT_THRESHOLDS } from "../tasks/overview";

function Days({ settingKey, fallback }: { settingKey: string; fallback: number }) {
  const [value, setValue] = useSetting<number>(settingKey, fallback);
  return (
    <CommitInput
      type="number"
      min={1}
      max={365}
      width={72}
      value={String(value)}
      onCommit={(v) => {
        const n = Math.round(Number(v));
        if (Number.isFinite(n) && n >= 1 && n <= 365) setValue(n);
      }}
    />
  );
}

function ShowInBar() {
  const [on, setOn] = useSetting<boolean>(DASH_BAR_SETTING, true);
  return <Toggle checked={on} onChange={setOn} />;
}

export function DashboardSection() {
  return (
    <SettingsSection
      id="dashboard"
      title="Dashboard"
      description="The Tasks: Open Dashboard view (⇧⌘H) lists what needs attention across all projects. Set how long a task may wait before it shows up there."
    >
      <SettingRow
        label="Show in the activity bar"
        settingKey={DASH_BAR_SETTING}
        description="A Dashboard button next to the pinned web apps, with the number of tasks that need attention. Right-click it to move it."
        keywords="dashboard activity bar sidebar pin badge attention"
      >
        <ShowInBar />
      </SettingRow>
      <SettingRow
        label="Stale after (days)"
        settingKey={DASH_STALE}
        description="A task in progress with no progress-log line for this long."
        keywords="dashboard stale days tasks attention"
      >
        <Days settingKey={DASH_STALE} fallback={DEFAULT_THRESHOLDS.staleDays} />
      </SettingRow>
      <SettingRow
        label="Waiting for review (days)"
        settingKey={DASH_REVIEW}
        description="A task sitting in Review for this long."
        keywords="dashboard review days tasks attention"
      >
        <Days settingKey={DASH_REVIEW} fallback={DEFAULT_THRESHOLDS.reviewDays} />
      </SettingRow>
      <SettingRow
        label="Untriaged inbox (days)"
        settingKey={DASH_INBOX}
        description="An Inbox card older than this."
        keywords="dashboard inbox triage days tasks attention"
      >
        <Days settingKey={DASH_INBOX} fallback={DEFAULT_THRESHOLDS.inboxDays} />
      </SettingRow>
    </SettingsSection>
  );
}
