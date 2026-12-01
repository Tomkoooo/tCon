// Run: npm test
import { test } from "node:test";
import assert from "node:assert/strict";
import { hasRemotePath, isRemotePath, remoteHostOf, splitRemotePath } from "../src/remote/paths.ts";

test("splits a virtual path into host and path", () => {
  assert.deepEqual(splitRemotePath("tcon-remote://ab12/Users/me/p"), { hostId: "ab12", path: "/Users/me/p" });
  assert.deepEqual(splitRemotePath("tcon-remote://ab12"), { hostId: "ab12", path: "/" });
  assert.equal(splitRemotePath("/Users/me"), null);
  assert.equal(splitRemotePath("tcon-remote:///x"), null);
});

test("recognizes remote paths", () => {
  assert.equal(isRemotePath("tcon-remote://a/b"), true);
  assert.equal(isRemotePath("/local"), false);
  assert.equal(isRemotePath(null), false);
  assert.equal(remoteHostOf("tcon-remote://h9/x"), "h9");
  assert.equal(remoteHostOf("/x"), null);
});

test("finds remote paths inside call arguments", () => {
  assert.equal(hasRemotePath({ path: "tcon-remote://h/x" }), true);
  assert.equal(hasRemotePath({ opts: { roots: ["/a", "tcon-remote://h/b"] } }), true);
  assert.equal(hasRemotePath({ path: "/local", n: 3, ok: true, none: null }), false);
  assert.equal(hasRemotePath(undefined), false);
  // A local file whose text happens to start with the scheme stays local.
  assert.equal(hasRemotePath({ path: "/local/a.md", content: "tcon-remote://h/x" }), false);
});
