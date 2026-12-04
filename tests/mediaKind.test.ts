// Run: npm test
import { test } from "node:test";
import assert from "node:assert/strict";
import { base64Bytes, formatSize, mediaKindOf } from "../src/components/editor/mediaKind.ts";

test("images, svg and pdf by extension, any case", () => {
  assert.equal(mediaKindOf("/a/b/photo.JPG"), "image");
  assert.equal(mediaKindOf("x.webp"), "image");
  assert.equal(mediaKindOf("/a/logo.svg"), "svg");
  assert.equal(mediaKindOf("/a/Doc.Pdf"), "pdf");
});

test("other files, no extension and dotfiles open as text", () => {
  for (const p of ["/a/main.ts", "/a/Makefile", "/a/.png", "/a.b/README", "/a/archive.zip"])
    assert.equal(mediaKindOf(p), null, p);
});

test("base64 round trip and sizes", () => {
  assert.deepEqual([...base64Bytes("AAEC/w==")], [0, 1, 2, 255]);
  assert.equal(formatSize(512), "512 B");
  assert.equal(formatSize(2048), "2.0 KB");
  assert.equal(formatSize(5 * 1024 * 1024), "5.0 MB");
});
