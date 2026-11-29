import assert from "node:assert/strict";
import { test } from "node:test";
import { attention, ctrlChar, lastLines, logLines, section, stripAnsi } from "../src/pwa/logic.ts";
import { b64url, deviceId, pairProof, parseFrame, parsePairingLink, requestBytes, unb64url } from "../src/pwa/protocol.ts";

const SEED = Uint8Array.from({ length: 32 }, (_, i) => i);
const HOST = new Uint8Array(32).fill(7);
const PKCS8 = Uint8Array.from([0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04, 0x20, ...SEED]);

async function key() {
  return crypto.subtle.importKey("pkcs8", PKCS8, { name: "Ed25519" }, true, ["sign"]);
}

/** Same vector as `the_browser_request_format_matches` in src-tauri/src/remote/auth.rs. */
const VECTOR = { counter: 5, ts: 1_800_000_000, body: '{"id":1,"cmd":"host.info","args":{}}' };
const VECTOR_ID = "56475aa75463474c0285df5dbf2bcab7";
const VECTOR_SIG = "pn_AjGcxDTkAsTfAV-bNyNjDJ2oRuM23zG2DB4_nqQdbShXZm2ylo9BIoWIhwMzTGvxXUWcVIHhSZfPQXqmqBw";

test("a request signed in JS has the bytes and signature the host expects", async () => {
  const k = await key();
  const jwk = await crypto.subtle.exportKey("jwk", k);
  const pub = unb64url(jwk.x!);
  const id = await deviceId(pub);
  assert.equal(id.length, 32);
  const msg = await requestBytes(HOST, id, VECTOR.counter, VECTOR.ts, VECTOR.body);
  assert.equal(msg.length, 11 + 32 + 4 + 32 + 8 + 8 + 32);
  const sig = b64url(new Uint8Array(await crypto.subtle.sign({ name: "Ed25519" }, k, msg)));
  assert.equal(id, VECTOR_ID);
  assert.equal(sig, VECTOR_SIG);
});

test("pairing links parse and reject junk", () => {
  const link = `tcon-pair:v1:${b64url(HOST)}.${b64url(SEED)}`;
  const p = parsePairingLink(`  ${link}\n`)!;
  assert.deepEqual([...p.hostPublic], [...HOST]);
  assert.deepEqual([...p.secret], [...SEED]);
  assert.equal(parsePairingLink("tcon-pair:v2:x.y"), null);
  assert.equal(parsePairingLink("https://example.com"), null);
});

test("pair proof is bound to all three inputs", async () => {
  const a = await pairProof(SEED, HOST, HOST);
  const b = await pairProof(SEED, HOST, SEED);
  assert.equal(a.length, 32);
  assert.notDeepEqual([...a], [...b]);
});

test("terminal frames split into pane id and bytes", () => {
  const id = new TextEncoder().encode("pane-1");
  const buf = Uint8Array.from([id.length, ...id, 104, 105]).buffer;
  const f = parseFrame(buf)!;
  assert.equal(f.pane, "pane-1");
  assert.equal(new TextDecoder().decode(f.data), "hi");
  assert.equal(parseFrame(new ArrayBuffer(0)), null);
  assert.equal(parseFrame(Uint8Array.from([9, 1]).buffer), null);
});

const sections = `## Plan\n1. one\n\n## Progress log\n- 2026-11-29 10:00 — Started\n- 2026-11-29 10:05 — Plan written\n\n## Verification\nall green`;

test("task sections and the newest-first log", () => {
  assert.equal(section(sections, "Plan"), "1. one");
  assert.equal(section(sections, "Verification"), "all green");
  assert.equal(section(sections, "Missing"), "");
  assert.deepEqual(logLines(sections).map((l) => l.msg), ["Plan written", "Started"]);
});

test("what needs a person", () => {
  const t = (over: object) => ({ id: "T-1", title: "x", status: "in-progress", agent: "running", paneId: "p1", ...over }) as never;
  assert.equal(attention(t({ agent: "blocked" })), "blocked");
  assert.equal(attention(t({}), { state: "blocked" }), "blocked");
  assert.equal(attention(t({ paneId: "" }), { state: "blocked" }), null, "a status without a pane isn't this task's");
  assert.equal(attention(t({ agent: "failed" })), "failed");
  assert.equal(attention(t({ agent: "limited" })), "interrupted");
  assert.equal(attention(t({ status: "review", agent: "done" })), "review");
  assert.equal(attention(t({ status: "done", agent: "blocked" })), null);
  assert.equal(attention(t({})), null);
});

test("terminal text: escapes, carriage returns and the last lines", () => {
  const raw = "\x1b[1mDo you want to proceed?\x1b[0m\r\n\x1b]0;title\x07❯ 1. Yes\r\n  2. No\r\nspinner\rdone\r\n\r\n";
  const text = stripAnsi(raw);
  assert.equal(text, "Do you want to proceed?\n❯ 1. Yes\n  2. No\ndone\n\n");
  assert.deepEqual(lastLines(text, 2), ["  2. No", "done"]);
});

test("ctrl keys map like a terminal does", () => {
  assert.equal(ctrlChar("c"), "\x03");
  assert.equal(ctrlChar("C"), "\x03");
  assert.equal(ctrlChar("["), "\x1b");
  assert.equal(ctrlChar("1"), null);
  assert.equal(ctrlChar("ab"), null);
});
