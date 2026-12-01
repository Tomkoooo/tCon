// Theme runtime of the phone web app: the device's choice (localStorage), the host's default
// (GET /api/appearance), System light/dark, and applying tokens + the status-bar color.
import { create } from "zustand";
import type { ThemeKind } from "../theming/tokens";
import {
  hostDefault,
  resolveTheme,
  statusBarColor,
  themeKind,
  themeVars,
  type HostAppearance,
  type ThemeChoice,
} from "./themes";
import { getToken } from "./host";

const CHOICE_KEY = "tcon.pwa.theme";
const HOST_KEY = "tcon.pwa.hostAppearance";

function load<T>(key: string): T | null {
  try {
    const raw = localStorage.getItem(key);
    return raw ? (JSON.parse(raw) as T) : null;
  } catch {
    return null;
  }
}
function save(key: string, value: unknown) {
  try {
    if (value === null) localStorage.removeItem(key);
    else localStorage.setItem(key, JSON.stringify(value));
  } catch {
    /* private mode: the choice lasts for this page load */
  }
}

const darkQuery = () => window.matchMedia("(prefers-color-scheme: dark)");

interface ThemeState {
  /** this device's pick; null = follow the host default */
  choice: ThemeChoice | null;
  host: HostAppearance | null;
  systemDark: boolean;
  /** name of the theme on screen */
  active: string;
  kind: ThemeKind;
  setChoice(choice: ThemeChoice | null): void;
}

let applied: string[] = [];

function apply(s: Pick<ThemeState, "choice" | "host" | "systemDark">): { active: string; kind: ThemeKind } {
  const t = resolveTheme(s.choice ?? hostDefault(s.host), s.systemDark, s.host);
  const vars = themeVars(t);
  const kind = themeKind(t);
  const root = document.documentElement;
  for (const k of applied) if (!(k in vars)) root.style.removeProperty(k);
  for (const [k, v] of Object.entries(vars)) root.style.setProperty(k, v);
  applied = Object.keys(vars);
  root.style.colorScheme = kind;
  root.dataset.themeKind = kind;
  const color = statusBarColor(vars);
  if (color) setMeta("theme-color", color);
  // iOS reads this at launch: light text for dark themes, dark text for light ones.
  setMeta("apple-mobile-web-app-status-bar-style", kind === "dark" ? "black-translucent" : "default");
  return { active: t.name ?? "", kind };
}

function setMeta(name: string, content: string) {
  let m = document.querySelector<HTMLMetaElement>(`meta[name="${name}"]`);
  if (!m) {
    m = document.createElement("meta");
    m.name = name;
    document.head.appendChild(m);
  }
  if (m.content !== content) m.content = content;
}

export const usePwaTheme = create<ThemeState>((set, get) => ({
  choice: null,
  host: null,
  systemDark: true,
  active: "",
  kind: "dark",
  setChoice: (choice) => {
    save(CHOICE_KEY, choice);
    set({ choice, ...apply({ ...get(), choice }) });
  },
}));

/** Apply the stored theme synchronously (before the first render), then follow the device and the host. */
export function initTheme() {
  const q = darkQuery();
  const base = { choice: load<string>(CHOICE_KEY), host: load<HostAppearance>(HOST_KEY), systemDark: q.matches };
  usePwaTheme.setState({ ...base, ...apply(base) });
  q.addEventListener("change", (e) => {
    const s = { ...usePwaTheme.getState(), systemDark: e.matches };
    usePwaTheme.setState({ systemDark: e.matches, ...apply(s) });
  });
  void refreshHostAppearance();
}

/** Fetch the host's theme settings (an older host without the endpoint keeps the last known ones). */
export async function refreshHostAppearance() {
  const token = getToken();
  if (!token) return;
  try {
    const res = await fetch("/api/appearance", { headers: { Authorization: `Bearer ${token}` } });
    if (!res.ok) return;
    const host = (await res.json()) as HostAppearance;
    save(HOST_KEY, host);
    const s = { ...usePwaTheme.getState(), host };
    usePwaTheme.setState({ host, ...apply(s) });
  } catch {
    /* offline: keep the cached host settings */
  }
}
