// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// Re-finding a re-read folder's expanded children (Pager.relocate) against a stand-in api whose
// answers the test releases: a relocate of an older read never acts after a newer one.
import assert from "node:assert/strict";
import { test } from "node:test";
import { DEFERRED_API, load, stubs, tick } from "./bundle.mjs";

const { Pager } = await load("src/tree-load.ts", { plugins: [stubs({
  "./api": `export const join = (d, n) => d + "/" + n;
    export const isPage = () => true;
    export const basename = (p) => p.split("/").pop();
    export const dirname = (p) => p.slice(0, p.lastIndexOf("/"));
    ${DEFERRED_API}`,
})] });
const listing = (gen, names) => ({ status: "ok", gen, total: 2, writable: true, entries: names.map((n) => ({ n })) });

function setup() {
  globalThis.__calls = [];
  const collapsed = [];
  const n = { path: "/r", loaded: true, writable: true, total: 2, gen: 1, pages: new Map(), pending: new Set(),
    children: new Map([["a", { idx: 1, node: {} }]]) };
  const host = { epoch: 0, query: (x) => x, collapse: (p) => collapsed.push(p), moved() {}, queue() {} };
  return { n, pager: new Pager(host), host, collapsed };
}

test("an older relocate answering after a newer refresh does not collapse the child", async () => {
  const { n, pager, collapsed } = setup();
  const first = pager.load(n, 0);
  globalThis.__calls[0].resolve(listing(2, []));              // re-read: "a" is not on the page, so it is asked for
  await tick();
  assert.equal(globalThis.__calls[1].args[2].query.locate, "a");
  const refresh = pager.load(n, 0, true);
  globalThis.__calls[2].resolve(listing(3, ["b", "a"]));      // the newer read finds it at once
  await refresh; await tick();
  assert.equal(n.children.get("a").idx, 1);
  globalThis.__calls[1].resolve({ located: null });           // the older read's late answer: "not found"
  await first;
  assert.deepEqual(collapsed, []);
  assert.equal(n.children.get("a").idx, 1);
});

test("a relocate still collapses a child that is gone, and moves one that shifted", async () => {
  const { n, pager, collapsed } = setup();
  n.children.set("c", { idx: 0, node: {} });
  const read = pager.load(n, 0);
  globalThis.__calls[0].resolve(listing(2, ["c"]));
  await tick();
  globalThis.__calls[1].resolve({ located: null });
  await read;
  assert.deepEqual(collapsed, ["/r/a"]);
  assert.equal(n.children.get("c").idx, 0);
});

test("AC-35 a newly located folder refreshes its parent rows and shifted expanded siblings", async () => {
  const { n, pager } = setup();
  n.pages.set(0, [{ n: "a", k: "d" }, { n: "old.txt", k: "f" }]);
  n.children.get("a").idx = 0;
  const found = pager.locate(n, "shots");
  globalThis.__calls[0].resolve({ gen: 2, located: 0 });
  await tick();
  globalThis.__calls[1].resolve({ ...listing(2, ["shots", "a", "old.txt"]), total: 3 });
  assert.equal(await found, 0);
  assert.equal(n.gen, 2);
  assert.equal(n.total, 3);
  assert.equal(n.pages.get(0)[0].n, "shots");
  assert.equal(n.children.get("a").idx, 1);
});

test("AC-35 fresh and cached concurrent locates wait for expanded siblings on another page", async () => {
  const { n, pager } = setup();
  const found = pager.locate(n, "shots");
  let done = false;
  found.then(() => { done = true; });
  globalThis.__calls[0].resolve({ gen: 2, located: 0 });
  await tick();
  globalThis.__calls[1].resolve({ ...listing(2, ["shots"]), total: 502 });
  await tick();
  let cachedDone = false;
  const cached = pager.locate(n, "shots").then((i) => { cachedDone = true; return i; });
  await tick();
  assert.equal(cachedDone, false);
  assert.equal(done, false);
  assert.equal(globalThis.__calls[2].args[2].query.locate, "a");
  globalThis.__calls[2].resolve({ gen: 2, located: 501 });
  await tick();
  assert.equal(globalThis.__calls[3].args[2].query.offset, 500);
  globalThis.__calls[3].resolve({ ...listing(2, ["z", "a"]), total: 502 });
  assert.equal(await found, 0);
  assert.equal(await cached, 0);
  assert.equal(n.children.get("a").idx, 501);
});

test("AC-35 locating an uncached page in the same generation loads the entry before returning it", async () => {
  const { n, pager } = setup();
  n.children.clear();
  const found = pager.locate(n, "shots");
  globalThis.__calls[0].resolve({ gen: 1, located: 501 });
  await tick();
  globalThis.__calls[1].resolve({ ...listing(1, ["z", "shots"]), total: 502 });
  assert.equal(await found, 501);
  assert.equal(n.pages.get(1)[1].n, "shots");
});

test("AC-35 a failed or missing lookup never returns an index without its row", async () => {
  for (const fail of ["missing", "lookup", "page", "gone"]) {
    const { n, pager } = setup();
    n.children.clear();
    const found = pager.locate(n, "shots");
    if (fail === "lookup") globalThis.__calls[0].reject(new Error("offline"));
    else globalThis.__calls[0].resolve({ gen: 2, located: fail === "missing" ? null : 0 });
    await tick();
    if (fail === "page") globalThis.__calls[1].reject(new Error("offline"));
    if (fail === "gone") globalThis.__calls[1].resolve(listing(3, ["other"]));
    assert.equal(await found, null, fail);
  }
});

test("AC-35 a re-root discards a pending locate", async () => {
  const { n, host, pager } = setup();
  const found = pager.locate(n, "shots");
  host.epoch++;
  globalThis.__calls[0].resolve({ gen: 2, located: 0 });
  assert.equal(await found, null);
  assert.equal(globalThis.__calls.length, 1);
});

test("AC-35 opening a new folder follows a watcher refresh that overtakes its lookup", async () => {
  for (const refreshFirst of [true, false]) {
    const { n, pager } = setup();
    const found = pager.locate(n, "shots");
    const refresh = pager.load(n, 0, true);
    const [lookup, listingCall] = globalThis.__calls;
    const refreshed = listing(3, ["a", "shots"]);
    if (refreshFirst) { listingCall.resolve(refreshed); await refresh; }
    lookup.resolve({ gen: 2, located: 0 });
    if (!refreshFirst) { await tick(); listingCall.resolve(refreshed); await refresh; }
    assert.equal(await found, 1, "the selected folder uses its refreshed index");
    assert.equal(globalThis.__calls.length, 2, "the watcher already fetched the row");
  }
});

test("AC-35 parallel sibling lookups share their pending page rather than cancel each other", async () => {
  const { n, pager } = setup();
  n.children.clear();
  const a = pager.locate(n, "a"), b = pager.locate(n, "b");
  globalThis.__calls[0].resolve({ gen: 2, located: 500 });
  globalThis.__calls[1].resolve({ gen: 2, located: 501 });
  await tick();
  assert.equal(globalThis.__calls.length, 3);
  globalThis.__calls[2].resolve({ ...listing(2, ["a", "b"]), total: 502 });
  assert.deepEqual(await Promise.all([a, b]), [500, 501]);
});

test("AC-35 a pending page older than the locate is read again after it settles", async () => {
  const { n, pager } = setup();
  n.children.clear();
  const older = pager.load(n, 0), found = pager.locate(n, "shots");
  globalThis.__calls[1].resolve({ gen: 2, located: 0 });
  await tick();
  globalThis.__calls[0].resolve(listing(1, ["old"]));
  await older; await tick();
  globalThis.__calls[2].resolve(listing(2, ["shots"]));
  assert.equal(await found, 0);
});

test("AC-35 a newer generation found during relocation does not join its own enclosing load", async () => {
  const { n, pager } = setup();
  const found = pager.locate(n, "shots");
  globalThis.__calls[0].resolve({ gen: 2, located: 0 });
  await tick();
  globalThis.__calls[1].resolve(listing(2, ["shots"]));
  await tick();
  globalThis.__calls[2].resolve({ gen: 3, located: 1 });
  await tick();
  globalThis.__calls[3].resolve(listing(3, ["shots", "a"]));
  assert.equal(await found, 0);
  assert.equal(n.gen, 3);
  assert.equal(n.children.get("a").idx, 1);
});

test("AC-35 a forced refresh supersedes a shared pending page and keeps its pending flag", async () => {
  const { n, pager } = setup();
  n.children.clear();
  const old = pager.load(n, 0), fresh = pager.load(n, 0, true);
  globalThis.__calls[0].resolve(listing(1, ["old"]));
  await old;
  assert.equal(n.pending.has(0), true);
  globalThis.__calls[1].resolve(listing(2, ["new"]));
  await fresh;
  assert.equal(n.pending.has(0), false);
  assert.equal(n.pages.get(0)[0].n, "new");
});

/** Two pages of a folder asked for together, `n` holding listing `gen`. */
function two(gen = 1) {
  const { n, pager } = setup();
  n.children.clear();
  Object.assign(n, { gen, total: 1205 });
  const reads = [pager.load(n, 1), pager.load(n, 2)];
  /** Answers the last request for `offset`: listing `gen` of `total` rows, its first row named by both; 0: the folder is gone. */
  const answer = async (offset, gen, total) => {
    const call = globalThis.__calls.findLast((c) => c.args[2].query.offset === offset && !c.answered);
    call.answered = true;
    call.resolve(gen ? { ...listing(gen, [`${gen}@${offset}`]), total } : { ...listing(0, []), total: 0, status: "error", error: "gone" });
    await tick();
  };
  const first = (page) => n.pages.get(page)?.[0]?.n;
  return { n, reads, answer, first, asked: (offset) => globalThis.__calls.filter((c) => c.args[2].query.offset === offset).length };
}

test("AC-61 of two pages asked together, the older listing's never replaces the newer's, whichever comes first", async () => {
  for (const newerFirst of [true, false]) {
    const { n, reads, answer, first, asked } = two();
    await (newerFirst ? answer(500, 2, 1100) : answer(1000, 1, 1205));
    await (newerFirst ? answer(1000, 1, 1205) : answer(500, 2, 1100));
    assert.deepEqual([n.gen, n.total, first(1)], [2, 1100, "2@500"], `newer first: ${newerFirst}`);
    assert.equal(asked(1000), newerFirst ? 2 : 1, "the page it came for is asked anew");
    if (newerFirst) await answer(1000, 2, 1100);
    await Promise.all(reads);
    assert.equal(first(2), newerFirst ? "2@1000" : undefined);
  }
});

test("AC-61 a restarted terminumd's listing, counted from 1 again, is taken", async () => {
  const { n, reads, answer, first } = two(90);
  await answer(500, 3, 700);
  assert.deepEqual([n.gen, n.total, first(1)], [3, 700, "3@500"]);
  await answer(1000, 90, 1205);                     // the old process's: larger, and older
  assert.equal(n.gen, 3);
  await answer(1000, 3, 700);
  await Promise.all(reads);
  assert.deepEqual([n.gen, n.total, first(1), first(2)], [3, 700, "3@500", "3@1000"]);
});

test("AC-61 a folder found gone is not brought back by the older page beside it", async () => {
  const { n, reads, answer } = two();
  await answer(500, 0);
  await answer(1000, 2, 1205);
  assert.deepEqual([n.error, n.total], ["gone", 0]);
  await answer(1000, 0);
  await Promise.all(reads);
  assert.deepEqual([n.error, n.total, n.pages.size], ["gone", 0, 0]);
});
