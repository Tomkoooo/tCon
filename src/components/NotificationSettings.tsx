// Settings → Notifications: when tCon sends desktop notifications (src/notify.ts).
import {
  NOTIFY_BACKGROUND,
  NOTIFY_CLAUDE,
  NOTIFY_INAPP,
  NOTIFY_KIND_PREFIX,
  NOTIFY_TASKS,
  desktopNotify,
  type ClaudeNotifyMode,
} from "../notify";
import { notifyKinds } from "../notifyKinds";
import { SettingRow, SettingsSection, useSetting } from "./settingsKit";
import { Segmented, Toggle } from "./ui";

function KindRow({ kind, label }: { kind: string; label: string }) {
  const key = `${NOTIFY_KIND_PREFIX}${kind}`;
  const [on, setOn] = useSetting<boolean>(key, true);
  return (
    <SettingRow label={label} settingKey={key} keywords="notification task agent kind">
      <Toggle checked={on} onChange={setOn} />
    </SettingRow>
  );
}

export function NotificationsSection() {
  const [mode, setMode] = useSetting<string>(NOTIFY_CLAUDE, "all");
  const [background, setBackground] = useSetting<boolean>(NOTIFY_BACKGROUND, true);
  const [tasks, setTasks] = useSetting<boolean>(NOTIFY_TASKS, true);
  const [inApp, setInApp] = useSetting<boolean>(NOTIFY_INAPP, true);
  return (
    <SettingsSection
      id="notifications"
      title="Notifications"
      description="Desktop notifications when a Claude session changes state. Sessions that need you also pulse on their tab and terminal. Allow tCon in System Settings → Notifications."
    >
      <SettingRow
        label="Claude sessions"
        settingKey={NOTIFY_CLAUDE}
        keywords="notification push alert needs you done error blocked"
      >
        <Segmented<ClaudeNotifyMode>
          ariaLabel="Claude session notifications"
          value={(["all", "attention", "off"].includes(mode) ? mode : "all") as ClaudeNotifyMode}
          onChange={setMode}
          options={[
            { value: "all", label: "All", title: "Needs you, done and error" },
            { value: "attention", label: "Needs you", title: "Only when a session needs you or failed" },
            { value: "off", label: "Off" },
          ]}
        />
      </SettingRow>
      <SettingRow
        label="Also when the session is visible"
        settingKey={NOTIFY_BACKGROUND}
        description="Notify for the terminal on screen too while tCon is in the background."
        keywords="notification focus background visible"
      >
        <Toggle checked={background} onChange={setBackground} />
      </SettingRow>
      <SettingRow
        label="Task agents"
        settingKey={NOTIFY_TASKS}
        description="When a task agent is blocked, finishes, hits a usage limit, or the run queue empties."
        keywords="notification task agent queue board"
      >
        <Toggle checked={tasks} onChange={setTasks} />
      </SettingRow>
      {tasks && notifyKinds.map((k) => <KindRow key={k.kind} kind={k.kind} label={k.label} />)}
      <SettingRow
        label="In-app banner when an agent needs you"
        settingKey={NOTIFY_INAPP}
        description="A banner inside tCon that stays until you open or dismiss it, even when macOS Focus mode hides desktop notifications. To get desktop banners in Focus mode, allow tCon in the Focus settings."
        keywords="notification banner toast focus do not disturb blocked agent"
      >
        <Toggle checked={inApp} onChange={setInApp} />
      </SettingRow>
      <SettingRow label="Test" keywords="notification test permission" modified={false}>
        <button className="btn small" onClick={() => void desktopNotify("tCon", "Notifications are working.")}>
          Send a test notification
        </button>
      </SettingRow>
    </SettingsSection>
  );
}
