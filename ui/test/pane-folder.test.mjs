// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// The pane's folder as the page names it (AC-51): sent with one workspace read, reads that name
// a folder one at a time in the order named, a failed read's folder left for the next unless a
// newer one came, the frame's own address following, and a reveal waiting for the folder's tree.
import assert from "node:assert/strict";
import { test } from "node:test";
import { load, tick } from "./bundle.mjs";

const { PaneFolder } = await load("src/pane-folder.ts");
const address = { href: "http://127.0.0.1:1/fb/?key=k&cwd=%2Fa" };
globalThis.location = address;
globalThis.history = { replaceState: (_s, _t, url) => { address.href = String(url); } };

/** Reads that wait in `calls` ({cwd, done, fail}) until a test settles them. */
function fixture(first = "/a") {
  const calls = [];
  const get = (cwd) => new Promise((done, fail) => calls.push({ cwd, done, fail }));
  const folder = new PaneFolder(first, () => folder.read(get).then(() => {}, () => {}));
  return { folder, calls, get };
}

test("the address's folder goes with the first read only", async () => {
  const { folder, calls, get } = fixture();
  const first = folder.read(get);
  await tick();
  calls[0].done("pane");
  assert.equal(await first, "pane");
  void folder.read(get);
  assert.deepEqual(calls.map((c) => c.cwd), ["/a", null]);
});

test("reads that name a folder go out one at a time, in the order named; the address follows", async () => {
  const { folder, calls } = fixture(null);
  folder.moved("/b");
  folder.moved("/c");
  await tick();
  assert.deepEqual(calls.map((c) => c.cwd), ["/b"]);
  calls[0].done();
  await tick();
  assert.deepEqual(calls.map((c) => c.cwd), ["/b", "/c"]);
  assert.equal(new URL(address.href).searchParams.get("cwd"), "/c");
});

test("a failed read's folder goes with the next, unless a newer one came", async () => {
  const { folder, calls, get } = fixture("/a");
  const failed = folder.read(get);
  await tick();
  calls[0].fail(new Error("gone"));
  await assert.rejects(failed);
  const again = folder.read(get);
  await tick();
  assert.equal(calls[1].cwd, "/a");
  calls[1].fail(new Error("gone"));
  await assert.rejects(again);
  folder.moved("/b");
  await tick();
  assert.equal(calls[2].cwd, "/b");
});

test("a reveal waits for the tree of the folder named last", async () => {
  const { folder, calls } = fixture(null);
  let revealed = false;
  folder.moved("/b");
  folder.settled(() => { revealed = true; });
  await tick();
  assert.equal(revealed, false);
  calls[0].done();
  await tick();
  assert.equal(revealed, true);
});
