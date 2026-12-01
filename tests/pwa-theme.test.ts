import test from "node:test";
import assert from "node:assert/strict";
import {
  hostDefault,
  resolveColor,
  resolveTheme,
  statusBarColor,
  SYSTEM,
  themeVars,
  findTheme,
  type HostAppearance,
} from "../src/pwa/themes.ts";

const host = (o: Partial<HostAppearance>): HostAppearance => ({
  colorTheme: null,
  preferredDarkColorTheme: null,
  preferredLightColorTheme: null,
  autoDetectColorScheme: true,
  ...o,
});

test("default follows the host like the desktop does", () => {
  assert.equal(hostDefault(null), SYSTEM);
  assert.equal(hostDefault(host({ colorTheme: "tCon Brand" })), SYSTEM, "auto-detect wins on the desktop");
  assert.equal(hostDefault(host({ colorTheme: "tcon brand", autoDetectColorScheme: false })), "tCon Brand");
  assert.equal(hostDefault(host({ colorTheme: "Some Extension Theme", autoDetectColorScheme: false })), SYSTEM);
});

test("System picks dark or light, preferring the host's themes of the right kind", () => {
  assert.equal(resolveTheme(SYSTEM, true, null).name, "tCon Dark");
  assert.equal(resolveTheme(SYSTEM, false, null).name, "tCon Light");
  const h = host({ preferredDarkColorTheme: "tCon Brand", preferredLightColorTheme: "tCon Brand" });
  assert.equal(resolveTheme(SYSTEM, true, h).name, "tCon Brand");
  assert.equal(resolveTheme(SYSTEM, false, h).name, "tCon Light", "a dark theme never shows in light mode");
  assert.equal(resolveTheme("tCon Light", true, null).name, "tCon Light");
  assert.equal(resolveTheme("missing", false, null).name, "tCon Light");
});

test("token expressions resolve to a plain color", () => {
  const vars = {
    "--bg": "#000000",
    "--fg": "#fff",
    "--bg-2": "color-mix(in srgb, var(--fg) 50%, var(--bg))",
    "--x": "var(--bg-2)",
  };
  assert.equal(resolveColor(vars, "bg-2"), "#808080");
  assert.equal(resolveColor(vars, "x"), "#808080");
  assert.equal(resolveColor({ "--a": "var(--a)" }, "a"), null);
});

test("every built-in theme gives a status-bar color", () => {
  for (const name of ["tCon Dark", "tCon Light", "tCon Brand"]) {
    const c = statusBarColor(themeVars(findTheme(name)!));
    assert.match(c ?? "", /^#[0-9a-f]{6}$/, name);
  }
  assert.equal(statusBarColor(themeVars(findTheme("tCon Brand")!)), "#0b0443");
});
