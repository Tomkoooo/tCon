import test from "node:test";
import assert from "node:assert/strict";
import { safeToReload, updateStep, webIsStale, type HostInfo } from "../src/pwa/updateLogic.ts";

const idle = { dialogOpen: false, typing: false, dirty: false };
const info = (webVersion: string | null): HostInfo => ({ version: "0.5.0", webVersion });

test("a page is stale only when the host serves another web version", () => {
  assert.equal(webIsStale(info("0.5.0"), "0.5.0"), false);
  assert.equal(webIsStale(info("0.5.0"), "0.4.0-alpha.3"), true);
  assert.equal(webIsStale(info(null), "0.4.0"), false); // host serves no web app
  assert.equal(webIsStale(info("0.5.0"), "dev"), false); // vite dev never reloads
});

test("reloads by itself only when nothing would be lost", () => {
  assert.equal(updateStep(info("0.5.0"), "0.5.0", idle), "none");
  assert.equal(updateStep(info("0.5.0"), "0.4.0", idle), "reload");
  assert.equal(updateStep(info("0.5.0"), "0.4.0", { ...idle, dialogOpen: true }), "offer");
  assert.equal(updateStep(info("0.5.0"), "0.4.0", { ...idle, typing: true }), "offer");
  assert.equal(updateStep(info("0.5.0"), "0.4.0", { ...idle, dirty: true }), "offer");
  assert.equal(safeToReload(idle), true);
});
