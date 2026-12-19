import { test } from "node:test";
import assert from "node:assert/strict";
import { indexConfig, audit } from "./src/catalog.ts";
test("preserve aliases, lines, explicit conflicts and distinct ports", () => {
  const { rows } = indexConfig(
    "Host server extra\n HostName 192.0.2.3\n Port 8022\nHost build\n HostName 192.0.2.3\n Port 22\nHost SERVER\n HostName 192.0.2.4",
    "mac",
  );
  assert.deepEqual(
    rows.map((e) => e.line),
    [1, 1, 4, 7],
  );
  assert.deepEqual(audit(rows), ["同名衝突", "", "", "同名衝突"]);
  rows[3].archived = true;
  assert.deepEqual(audit(rows), ["", "", "", ""]);
});
test("global first-value and trailing Host * defaults, omitted dynamic rules", () => {
  const { rows, warnings } = indexConfig(
    "User owner\nHost a\n User other\n HostName a\nHost *\n Port 2222\n HostName fallback\nMatch all\n Include other",
    "test",
  );
  assert.equal(rows[0].user, "owner");
  assert.equal(rows[0].host, "a");
  assert.equal(rows[0].port, 2222);
  assert.equal(warnings.length, 3);
});
test("repeat definitions are explicit and options outside the schema stay local", () => {
  const { rows } = indexConfig("Host a\nHost A\n SetEnv example=test", "test");
  assert.deepEqual(audit(rows), ["完全重複", "完全重複"]);
  assert.equal(JSON.stringify(rows).includes("example"), false);
});
import { plan, mergeRows } from "./src/mergePlan.ts";
test("opaque candidates, explicit primary, preserved distinct aliases and reversible originals", () => {
  const { rows } = indexConfig(
    "Host workstation\n HostName 192.0.2.3\n Port 22\nHost workstation\n HostName 192.0.2.3\n Port 22\nHost workstation\n HostName 192.0.2.3\n Port 8022\nHost workstation-alt2",
    "laptop",
  );
  const safe = JSON.stringify(plan(rows).candidates);
  for (const text of ["192.0.2.3", "workstation", "laptop", "8022"])
    assert.ok(!safe.includes(text));
  const { next, renamed, archived } = mergeRows(rows, [2]);
  assert.equal(renamed, 1);
  assert.equal(archived, 1);
  assert.equal(next[2].alias, "workstation");
  assert.equal(next[0].alias, "workstation-alt3");
  assert.equal(next[1].archived, true);
  assert.equal(rows[1].archived, false);
  assert.throws(() => mergeRows(rows, [9]));
  assert.equal(audit(next).some(Boolean), false);
});
