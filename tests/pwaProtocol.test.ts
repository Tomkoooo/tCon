import assert from "node:assert/strict";
import { test } from "node:test";
import {
  b64url,
  deviceId,
  pairProof,
  parsePairingLink,
  requestBytes,
  SESSION_BODY,
  unb64url,
} from "../src/pwa/protocol.ts";

const SEED = Uint8Array.from({ length: 32 }, (_, i) => i);
const HOST = new Uint8Array(32).fill(7);
const PKCS8 = Uint8Array.from([
  0x30,
  0x2e,
  0x02,
  0x01,
  0x00,
  0x30,
  0x05,
  0x06,
  0x03,
  0x2b,
  0x65,
  0x70,
  0x04,
  0x22,
  0x04,
  0x20,
  ...SEED,
]);

async function key() {
  return crypto.subtle.importKey("pkcs8", PKCS8, { name: "Ed25519" }, true, ["sign"]);
}

/** Same vector as `the_browser_request_format_matches` in crates/tcon-host/src/devices.rs. */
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

test("a session request signs the fixed body the host checks", () => {
  assert.equal(SESSION_BODY, "tcon-session-v1");
});
