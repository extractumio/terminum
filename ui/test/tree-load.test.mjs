// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// Re-finding a re-read folder's expanded children (Pager.relocate) against a stand-in api whose
// answers the test releases: a relocate of an older read never acts after a newer one.
import assert from "node:assert/strict";
import { test } from "node:test";
import { DEFERRED_API, load, stubs, tick } from "./bundle.mjs";

const { Pager } = await load("src/tree-load.ts", { plugins: [stubs({
  "./api": `export const join = (d, n) => d + "/" + n;
    export const isPage = () => true;
    export const isDirKind = (k) => k === "d" || k === "L";
    export const basename = (p) => p.split("/").pop();
    export const dirname = (p) => p.slice(0, p.lastIndexOf("/"));
    ${DEFERRED_API}`,
})] });
const listing = (gen, names) => ({ status: "ready", gen, total: 2, writable: true, entries: names.map((n) => ({ n, k: "d" })) });

function setup() {
  globalThis.__calls = [];
  const collapsed = [];
  const n = { path: "/r", loaded: true, writable: true, total: 2, gen: 1, pages: new Map(), pending: new Set(),
    children: new Map([["a", { idx: 1, node: {} }]]) };
  const host = { epoch: 0, resume() {}, query: (x) => x, collapse: (p) => collapsed.push(p), moved() {}, queue() {} };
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
    if (fail === "gone") for (const ask of [1, 2]) { globalThis.__calls[ask].resolve(listing(3, ["other"])); await tick(); }   // once more: the first may predate the lookup
    assert.equal(await found, fail === "missing" ? null : undefined, fail);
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

/** Pages 1 and 2 of a folder of 1205 rows asked for together, listing `gen` held. */
function two(gen = 10) {
  const { n, pager } = setup();
  n.children.clear();
  Object.assign(n, { gen, total: 1205 });
  const reads = [pager.load(n, 1), pager.load(n, 2)];
  const asked = (page) => globalThis.__calls.filter((c) => c.args[2].query.offset === page * 500);
  return {
    n, asked, all: Promise.all(reads), first: (page) => n.pages.get(page)?.[0]?.n,
    /** Answers the newest request for `page`: listing `gen` of `total` rows, its first row named by both. */
    async answer(page, gen, total = 1205) { asked(page).at(-1).resolve({ ...listing(gen, [`${gen}-${page}`]), total }); await tick(); },
    async gone(page) { asked(page).at(-1).resolve({ ...listing(0, []), total: 0, status: "error", error: "gone" }); await tick(); },
    async fail(page) { asked(page).at(-1).reject(new Error("host unreachable")); await tick(); },
  };
}

test("AC-61 of two pages asked together, the older listing's never replaces the newer's: it is asked anew", async () => {
  const { n, asked, all, first, answer } = two();
  await answer(1, 12, 1100);
  await answer(2, 11);
  assert.deepEqual([n.gen, n.total, first(1), first(2)], [12, 1100, "12-1", undefined]);
  await answer(2, 12, 1100);
  await all;
  assert.deepEqual([n.gen, first(1), first(2), asked(2).length, n.pending.size], [12, "12-1", "12-2", 2, 0]);
});

test("AC-61 two pages of one listing are asked for once each", async () => {
  const same = two();
  await same.answer(1, 11); await same.answer(2, 11);
  await same.all;
  assert.deepEqual([same.first(1), same.first(2), globalThis.__calls.length], ["11-1", "11-2", 2]);
});

test("AC-61 a folder found gone is not brought back by the older page beside it", async () => {
  const { n, all, answer, gone } = two();
  await gone(1);
  await answer(2, 11);
  assert.deepEqual([n.error, n.total], ["gone", 0]);
  await gone(2);
  await all;
  assert.deepEqual([n.error, n.total, n.pages.size], ["gone", 0, 0]);
});

test("AC-61 a page's request that fails after another page brought a newer listing is asked anew; failing again, it says why", async () => {
  const { n, all, first, answer, fail } = two();
  await answer(1, 11);
  await fail(2);
  assert.deepEqual([n.error, first(1)], [undefined, "11-1"]);
  await fail(2);
  await all;
  assert.equal(n.error, "host unreachable");
});

test("AC-61 a lookup that joined a page asked before a restart finds the entry in the new process's listing, whatever its number", async () => {
  const { n, pager } = setup();
  n.children.clear(); n.gen = 90;
  const old = pager.load(n, 0), found = pager.locate(n, "shots");
  globalThis.__calls[1].resolve({ gen: 1, located: 0 });
  await tick();
  globalThis.__calls[0].resolve(listing(90, ["a"]));
  await old; await tick();
  globalThis.__calls[2].resolve(listing(1, ["shots", "a"]));
  assert.equal(await found, 0);
});

test("AC-61 a page whose folder changes with every answer is given up, not asked for without end", async () => {
  const { n, pager } = setup();
  n.children.clear();
  const last = () => globalThis.__calls.at(-1), read = pager.load(n, 1);
  let gen = 100, asks = 0, done = false;
  read.then(() => { done = true; });
  for (; !done && asks < 50; asks++) {
    const mine = last();
    n.gen = gen += 2;                               // another page's answer
    mine.resolve({ ...listing(gen - 1, ["x"]), total: 1205 });
    await tick();
  }
  assert.ok(done && asks === 10, `${asks} requests`);
  assert.deepEqual([n.pages.size, n.pending.size], [0, 0]);
});

test("AC-61 redraws spanning changing pages pause, then fill both pages when the folder settles", async (t) => {
  const { rowAt } = await load("src/tree-rows.ts");
  const { n, pager, host } = setup();
  n.children.clear();
  n.total = 1000;
  n.pages.set(0, Array.from({ length: 500 }, () => ({ n: "first" })));
  const rows = { creatingIn: () => 0, load: (dir, page) => void pager.load(dir, page) };
  const draw = () => [499, 500].map((i) => rowAt(n, i, 0, rows).row?.n);
  host.queue = draw;
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const calls = globalThis.__calls;
  const answer = async (gen) => {
    const call = calls.at(-1), name = call.args[2].query.offset ? "second" : "first";
    call.resolve({ ...listing(gen, Array(500).fill(name)), total: 1000 });
    await new Promise((resolve) => setImmediate(resolve));
  };
  draw();
  for (let gen = 2; gen <= 5; gen++) {
    await answer(gen);
    for (let i = 0; i < 25; i++) assert.equal(draw().filter(Boolean).length, 1);
    t.mock.timers.tick(499);
    assert.equal(calls.length, gen - 1);
    t.mock.timers.tick(1);
    assert.equal(calls.length, gen);
  }
  await answer(5);
  assert.deepEqual(draw(), ["first", "second"]);
  t.mock.timers.tick(2000);
  assert.equal(calls.length, 5);
});
