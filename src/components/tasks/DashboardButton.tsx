// Built-in "Dashboard" item of the activity bar: opens or reveals the cross-project dashboard tab
// in the main webview (never a browser pin) and shows how many tasks need attention.
import type { Project } from "../../types";
import { DASH_BAR_SETTING } from "../../browser/barOrder";
import { useTheming } from "../../theming/store";
import { openDashboard } from "../../tasks/actions";
import { useDashboardOverview } from "../../tasks/dashboardFeed";
import { useContextMenu } from "../ContextMenu";
import { Icon } from "../icons";
import { useThresholds } from "./Dashboard";

function isDashboardActive(project: Project): boolean {
  const g = project.editorGroups.find((x) => x.id === project.activeEditorGroupId);
  const t = g?.tabs.find((x) => x.id === g.activeTabId);
  return t?.kind === "dashboard";
}

export function DashboardButton({
  project,
  canMoveUp,
  canMoveDown,
  onMove,
}: {
  project: Project;
  canMoveUp: boolean;
  canMoveDown: boolean;
  onMove(delta: -1 | 1): void;
}) {
  const { ov } = useDashboardOverview(useThresholds());
  const menu = useContextMenu();
  const count = ov?.attention.length ?? 0;
  const urgent = ov?.attention.filter((a) => a.severity === "high").length ?? 0;
  const title = `Dashboard (all projects, ⇧⌘H)${count ? `\n${count} need${count === 1 ? "s" : ""} attention` : ""}`;

  const onContextMenu = (e: React.MouseEvent) => {
    e.preventDefault();
    menu.open(e, [
      { header: "Dashboard" },
      { label: "Open", action: openDashboard },
      "sep",
      { label: "Move Up", disabled: !canMoveUp, action: () => onMove(-1) },
      { label: "Move Down", disabled: !canMoveDown, action: () => onMove(1) },
      "sep",
      {
        label: "Hide from Activity Bar",
        action: () => void useTheming.getState().setSetting(DASH_BAR_SETTING, false),
      },
    ]);
  };

  return (
    <>
      <button
        className={`ab-btn${isDashboardActive(project) ? " on" : ""}`}
        title={title}
        aria-label="Dashboard"
        onClick={openDashboard}
        onContextMenu={onContextMenu}
      >
        <Icon name="chart" size={22} />
        {count > 0 && <span className={`ab-badge${urgent ? " warn" : ""}`}>{count > 99 ? "99+" : count}</span>}
      </button>
      {menu.element}
    </>
  );
}
