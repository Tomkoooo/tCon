import test from "node:test";
import assert from "node:assert/strict";
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { DESKTOP_ONLY, HOST_ONLY, notifyKinds } from "../src/notifyKinds.ts";
import { defaultPrefs, kindOn, parsePayload, quietCovers, wanted } from "../src/pwa/notifyLogic.ts";

const files = (dir: string): string[] =>
  readdirSync(dir).flatMap((f) => {
    const p = join(dir, f);
    return statSync(p).isDirectory() ? files(p) : /\.tsx?$/.test(f) ? [p] : [];
  });

const rust = readFileSync("crates/tcon-core/src/notify_settings.rs", "utf8");
const hostSrc = readFileSync("crates/tcon-host/src/notify.rs", "utf8");
const hostKinds = [...rust.matchAll(/kind:\s*"(\w+)",\s*default:\s*(true|false),\s*label:\s*"([^"]+)"/g)].map((m) => ({
  kind: m[1],
  default: m[2] === "true",
  label: m[3],
}));

test("every desktop notification kind has a host counterpart with the same label", () => {
  assert.ok(hostKinds.length > 0, "found no KINDS in crates/tcon-host/src/notify.rs");
  for (const k of notifyKinds) {
    if ((DESKTOP_ONLY as readonly string[]).includes(k.kind)) continue;
    const h = hostKinds.find((x) => x.kind === k.kind);
    assert.ok(h, `host has no "${k.kind}" notification (add it to KINDS in crates/tcon-host/src/notify.rs)`);
    assert.equal(h.label, k.label, `${k.kind}: label differs between desktop and host`);
    assert.equal(h.default, k.default, `${k.kind}: default differs between desktop and host`);
  }
  for (const h of hostKinds)
    assert.ok(
      notifyKinds.some((k) => k.kind === h.kind),
      `host kind "${h.kind}" is missing in src/notifyKinds.ts`,
    );
});

test("every kind is raised by a desktop notifyTask call and by the host", () => {
  const src = files("src")
    .filter((f) => !f.endsWith("notifyKinds.ts"))
    .map((f) => readFileSync(f, "utf8"))
    .join("\n");
  for (const k of notifyKinds) {
    if (!(HOST_ONLY as readonly string[]).includes(k.kind))
      assert.match(src, new RegExp(`notifyTask\\(\\s*"${k.kind}"`), `no desktop notifyTask("${k.kind}", …)`);
    if ((DESKTOP_ONLY as readonly string[]).includes(k.kind)) continue;
    assert.ok(hostSrc.includes(`"${k.kind}"`), `host never raises ${k.kind}`);
  }
});

test("blocked is on by default", () => {
  assert.equal(notifyKinds.find((k) => k.kind === "agentBlocked")?.default, true);
});

test("a device's kinds and quiet hours decide what it shows", () => {
  const on = { ...defaultPrefs(), enabled: true };
  const noon = Date.UTC(2026, 11, 1, 12, 0);
  assert.equal(wanted(defaultPrefs(), "agentBlocked", noon), false, "off until enabled");
  assert.equal(wanted(on, "agentBlocked", noon), true);
  assert.equal(wanted(on, "nonsense", noon), false);
  assert.equal(wanted({ ...on, kinds: { agentFinished: false } }, "agentFinished", noon), false);
  assert.equal(kindOn({ ...on, kinds: { agentFinished: false } }, "agentBlocked"), true);
  const night = { ...on, quiet: { start: 22 * 60, end: 7 * 60, tz: 0 } };
  assert.equal(wanted(night, "agentBlocked", Date.UTC(2026, 11, 1, 23, 0)), false);
  assert.equal(wanted(night, "agentBlocked", noon), true);
  assert.equal(wanted(night, "test", Date.UTC(2026, 11, 1, 23, 0)), true, "tests always show");
  assert.equal(quietCovers({ start: 22 * 60, end: 23 * 60, tz: -240 }, 2 * 60), true);
});

test("event payloads are checked before they are shown", () => {
  assert.equal(parsePayload(null), null);
  assert.equal(parsePayload({ kind: 3 }), null);
  const p = parsePayload({ kind: "agentBlocked", title: "x", body: "y", url: "https://evil.example/", tag: "t" });
  assert.equal(p?.url, "/#/", "only in-app routes open");
  assert.equal(parsePayload({ kind: "agentBlocked", title: "x", url: "/#/t/%2Fa/T-1" })?.url, "/#/t/%2Fa/T-1");
});
