import { test } from "node:test";
import assert from "node:assert/strict";
import { cdOrElse, claudeEnvPrefix, group, shq } from "../src/shellSyntax.ts";

test("quoting follows the shell", () => {
  assert.equal(shq("a'b", false), `'a'\\''b'`);
  assert.equal(shq("a'b", true), "'a''b'");
});

test("PowerShell has no && and no { cmd ; } blocks", () => {
  assert.equal(group("npm i", true), "& { npm i }");
  assert.equal(group("npm i", false), "{ npm i ; }");
  assert.match(cdOrElse("C:\\wt", "C:\\repo", true), /^if \(Test-Path/);
  assert.match(cdOrElse("/wt", "/repo", false), /2>\/dev\/null/);
});

test("account env prefix", () => {
  assert.equal(claudeEnvPrefix("/x/acc", false), "CLAUDE_CONFIG_DIR='/x/acc' ");
  assert.equal(claudeEnvPrefix("C:\\acc", true), "$env:CLAUDE_CONFIG_DIR='C:\\acc'; ");
  assert.equal(claudeEnvPrefix(null, false), "env -u CLAUDE_CONFIG_DIR ");
});
