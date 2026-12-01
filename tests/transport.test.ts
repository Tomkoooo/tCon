import test from "node:test";
import assert from "node:assert/strict";
import { backoff, HostError, httpTransport, selectTransport, type Transport } from "../src/transport.ts";

const tag = (name: string) => (): Transport => ({ invoke: async () => name as never, listen: async () => () => {} });

test("pwa mode picks the HTTP transport, everything else Tauri", async () => {
  assert.equal(await selectTransport("pwa", tag("http"), tag("tauri")).invoke("x"), "http");
  assert.equal(await selectTransport("development", tag("http"), tag("tauri")).invoke("x"), "tauri");
  assert.equal(await selectTransport(undefined, tag("http"), tag("tauri")).invoke("x"), "tauri");
});

test("invoke posts JSON with the bearer token and unwraps errors", async () => {
  const calls: { url: string; init: RequestInit }[] = [];
  let unauth = 0;
  const reply = (status: number, body: unknown) => async (url: unknown, init?: RequestInit) => {
    calls.push({ url: String(url), init: init! });
    return new Response(JSON.stringify(body), { status });
  };
  const mk = (f: typeof fetch) =>
    httpTransport({ fetch: f, EventSource: class {} as never, token: () => "tok", onUnauthorized: () => unauth++ });

  const ok = await mk(reply(200, { a: 1 }) as never).invoke("tasks_load", { root: "/w/p" });
  assert.deepEqual(ok, { a: 1 });
  assert.equal(calls[0].url, "/api/rpc/tasks_load");
  assert.equal((calls[0].init.headers as Record<string, string>).Authorization, "Bearer tok");
  assert.equal(calls[0].init.body, '{"root":"/w/p"}');

  await assert.rejects(
    mk(reply(400, { error: "bad id" }) as never).invoke("x"),
    (e: HostError) => e.status === 400 && e.message === "bad id",
  );
  await assert.rejects(mk(reply(401, { error: "no" }) as never).invoke("x"), HostError);
  assert.equal(unauth, 1);
  await assert.rejects(
    mk((async () => {
      throw new TypeError("net");
    }) as never).invoke("x"),
    (e: HostError) => e.status === 0 && /unreachable/.test(e.message),
  );
});

test("events: token in the query, payload parsed, reconnect with backoff", async () => {
  const sources: FakeES[] = [];
  class FakeES {
    url: string;
    closed = false;
    onopen: (() => void) | null = null;
    onerror: (() => void) | null = null;
    ls = new Map<string, ((e: { data: string }) => void)[]>();
    constructor(url: string) {
      this.url = url;
      sources.push(this);
    }
    addEventListener(n: string, f: (e: { data: string }) => void) {
      this.ls.set(n, [...(this.ls.get(n) ?? []), f]);
    }
    close() {
      this.closed = true;
    }
  }
  const timers: { fn: () => void; ms: number }[] = [];
  const states: string[] = [];
  const t = httpTransport({
    fetch: (async () => new Response("{}")) as never,
    EventSource: FakeES as never,
    token: () => "a b",
    onConn: (s) => states.push(s),
    setTimeout: (fn, ms) => (timers.push({ fn, ms }), timers.length),
    clearTimeout: () => {},
  });
  const got: unknown[] = [];
  const off = await t.listen<{ root: string }>("board-changed", (e) => got.push(e.payload));
  assert.equal(sources[0].url, "/api/events?token=a%20b");
  sources[0].onopen!();
  sources[0].ls.get("board-changed")![0]({ data: '{"root":"/w/p"}' });
  assert.deepEqual(got, [{ root: "/w/p" }]);

  sources[0].onerror!();
  assert.ok(sources[0].closed);
  assert.equal(timers[0].ms, 1000);
  timers[0].fn();
  assert.equal(sources.length, 2);
  sources[1].onerror!();
  assert.equal(timers[1].ms, 2000);
  assert.deepEqual(states, ["connecting", "open", "lost", "connecting", "lost"]);
  timers[1].fn();
  assert.equal(sources.length, 3);

  // the next stream resumes after the last event id seen
  sources[2].ls.get("board-changed")![0]({ data: '{"root":"/w/q"}', lastEventId: "42" } as never);
  t.reconnect();
  assert.ok(sources[2].closed);
  assert.equal(sources[3].url, "/api/events?token=a%20b&since=42");
  // `hello` (first connection) also sets the cursor
  sources[3].ls.get("hello")![0]({ data: "{}", lastEventId: "50" } as never);
  t.reconnect();
  assert.equal(sources[4].url, "/api/events?token=a%20b&since=50");

  off();
  assert.equal(backoff(0), 1000);
  assert.equal(backoff(10), 30000);
});
