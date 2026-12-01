// Pure theme helpers of the phone web app: which theme to show and the status-bar color.
// No DOM, no Tauri: unit-tested in tests/pwa-theme.test.ts.
import { BUILTIN_THEMES } from "../theming/builtin.ts";
import { computeTokens, type ThemeKind } from "../theming/tokens.ts";
import type { ColorThemeData } from "../theming/types";

/** A device choice: a theme name, or "system" (follow the device's light/dark). */
export type ThemeChoice = string;
export const SYSTEM = "system";

/** `GET /api/appearance` (the host's desktop settings). */
export interface HostAppearance {
  colorTheme: string | null;
  preferredDarkColorTheme: string | null;
  preferredLightColorTheme: string | null;
  autoDetectColorScheme: boolean;
}

export const PWA_THEMES: ColorThemeData[] = BUILTIN_THEMES;

export function findTheme(name: string | null | undefined): ColorThemeData | null {
  if (!name) return null;
  const lower = name.toLowerCase();
  return PWA_THEMES.find((t) => t.name === name) ?? PWA_THEMES.find((t) => t.name?.toLowerCase() === lower) ?? null;
}

export const themeKind = (t: ColorThemeData): ThemeKind => {
  const k = (t.type ?? "").toLowerCase();
  return k === "light" || k === "hclight" ? "light" : "dark";
};

/** The default when the device has no choice: like the desktop, auto-detect → System, else its theme. */
export function hostDefault(host: HostAppearance | null): ThemeChoice {
  if (host && !host.autoDetectColorScheme && findTheme(host.colorTheme)) return findTheme(host.colorTheme)!.name!;
  return SYSTEM;
}

/** The theme to show for a choice. System uses the host's preferred dark/light themes when they are known. */
export function resolveTheme(choice: ThemeChoice, systemDark: boolean, host: HostAppearance | null): ColorThemeData {
  if (choice !== SYSTEM) {
    const t = findTheme(choice);
    if (t) return t;
  }
  const preferred = systemDark ? host?.preferredDarkColorTheme : host?.preferredLightColorTheme;
  const t = findTheme(preferred);
  if (t && themeKind(t) === (systemDark ? "dark" : "light")) return t;
  return findTheme(systemDark ? "tCon Dark" : "tCon Light")!;
}

export function themeVars(t: ColorThemeData): Record<string, string> {
  return computeTokens(t.colors ?? {}, themeKind(t));
}

// ---- resolving token expressions to a plain color (meta theme-color needs one) ----

type Rgb = [number, number, number];

function parseHex(s: string): Rgb | null {
  const m = /^#([0-9a-f]{3,8})$/i.exec(s.trim());
  if (!m) return null;
  let h = m[1];
  if (h.length === 3 || h.length === 4) h = [...h.slice(0, 3)].map((c) => c + c).join("");
  if (h.length !== 6 && h.length !== 8) return null;
  return [0, 2, 4].map((i) => parseInt(h.slice(i, i + 2), 16)) as Rgb;
}

const toHex = (c: Rgb) => "#" + c.map((x) => Math.round(x).toString(16).padStart(2, "0")).join("");

/** Resolve `--name` from a token map: hex values, `var(--x)` and `color-mix(in srgb, A N%, B)`. */
export function resolveColor(vars: Record<string, string>, name: string, depth = 0): string | null {
  const rgb = resolveRgb(vars, vars[`--${name}`], depth);
  return rgb ? toHex(rgb) : null;
}

function resolveRgb(vars: Record<string, string>, value: string | undefined, depth: number): Rgb | null {
  if (!value || depth > 12) return null;
  const v = value.trim();
  const ref = /^var\(--([\w-]+)\)$/.exec(v);
  if (ref) return resolveRgb(vars, vars[`--${ref[1]}`], depth + 1);
  const mix = /^color-mix\(in srgb,\s*(.+?)\s+(\d+(?:\.\d+)?)%,\s*(.+)\)$/.exec(v);
  if (mix) {
    const a = resolveRgb(vars, mix[1], depth + 1);
    const b = resolveRgb(vars, mix[3], depth + 1);
    if (!a || !b) return null;
    const p = Number(mix[2]) / 100;
    return a.map((x, i) => x * p + b[i] * (1 - p)) as Rgb;
  }
  return parseHex(v);
}

/** Status-bar color: the top bar's background (`--bg-2`), else the page background. */
export function statusBarColor(vars: Record<string, string>): string | null {
  return resolveColor(vars, "bg-2") ?? resolveColor(vars, "bg");
}
