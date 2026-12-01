// Pinned web apps in the activity bar (see browser/pins.ts), with the built-in Dashboard item
// placed among them (see browser/barOrder.ts).
import { openUrl } from "@tauri-apps/plugin-opener";
import type { Project } from "../../types";
import { isPinActive, movePin, editPin, openPin, removePin, usePinnedApps, type PinnedApp } from "../../browser/pins";
import {
  DASH_BAR_SETTING,
  DASH_SLOT_SETTING,
  dashSlot,
  moveDash,
  movePinPastDash,
  pinPosition,
} from "../../browser/barOrder";
import { useTheming } from "../../theming/store";
import { useContextMenu } from "../ContextMenu";
import { useSetting } from "../settingsKit";
import { DashboardButton } from "../tasks/DashboardButton";
import { Icon } from "../icons";
import { PageIcon } from "./BrowserTab";

export function PinnedApps({ project }: { project: Project }) {
  const pins = usePinnedApps(project.rootPath);
  const [showDash] = useSetting<boolean>(DASH_BAR_SETTING, true);
  const rawSlot = useTheming((s) => s.settings[DASH_SLOT_SETTING]);
  const menu = useContextMenu();
  if (!pins.length && !showDash) return null;

  const slot = dashSlot(rawSlot, pins.length);
  const setSlot = (n: number) => void useTheming.getState().setSetting(DASH_SLOT_SETTING, n);
  const last = pins.length - (showDash ? 0 : 1);

  const move = (pin: PinnedApp, i: number, delta: -1 | 1) => {
    const dash = showDash ? movePinPastDash(i, delta, slot) : null;
    if (dash !== null) setSlot(dash);
    else void movePin(pin.id, delta, project.rootPath);
  };

  const openMenu = (e: React.MouseEvent, pin: PinnedApp, i: number) => {
    e.preventDefault();
    const pos = showDash ? pinPosition(i, slot) : i;
    menu.open(e, [
      { header: pin.name },
      { label: "Open", action: () => openPin(project.id, pin) },
      { label: "Open in Default Browser", action: () => void openUrl(pin.url).catch(() => {}) },
      "sep",
      { label: "Edit…", action: () => editPin(pin, project.rootPath) },
      { label: "Move Up", disabled: pos === 0, action: () => move(pin, i, -1) },
      { label: "Move Down", disabled: pos === last, action: () => move(pin, i, 1) },
      "sep",
      { label: "Unpin", danger: true, action: () => void removePin(pin.id) },
    ]);
  };

  const dash = (
    <DashboardButton
      key="tcon:dashboard"
      project={project}
      canMoveUp={slot > 0}
      canMoveDown={slot < pins.length}
      onMove={(delta) => setSlot(moveDash(slot, delta, pins.length))}
    />
  );

  return (
    <div className="ab-pins">
      {pins.flatMap((pin, i) => [
        showDash && i === slot ? dash : null,
        <button
          key={pin.id}
          className={`ab-btn ab-pin${isPinActive(project, pin) ? " on" : ""}`}
          style={pin.color ? ({ "--pin-color": pin.color } as React.CSSProperties) : undefined}
          title={`${pin.name}\n${pin.url}`}
          aria-label={pin.name}
          onClick={() => openPin(project.id, pin)}
          onContextMenu={(e) => openMenu(e, pin, i)}
        >
          <span className="ab-pin-icon">
            {pin.icon === "favicon" ? <PageIcon src={pin.favicon} size={18} /> : <Icon name={pin.icon} size={18} />}
          </span>
        </button>,
      ])}
      {showDash && slot === pins.length && dash}
      {menu.element}
    </div>
  );
}
