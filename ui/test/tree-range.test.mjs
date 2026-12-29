// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// End and a ⇧-range over pages not read yet while the folder changes on disk (AC-62, AC-66): the range goes
// on to the row the user named, never to nothing or to a part. The real Tree, input and paging over a
// folder of 1205 files, whose listings a test changes, holds back or fails as they are asked for.
import assert from "node:assert/strict";
import { test } from "node:test";
import { load, stubs, tick } from "./bundle.mjs";

Object.defineProperty(globalThis, "localStorage", { value: { getItem: () => null }, configurable: true });
const { Tree } = await load("src/tree.ts");
const { TreeInput } = await load("src/tree-input.ts");
const { Pager } = await load("src/tree-load.ts", { plugins: [stubs({
  "./api": `export const join = (d, n) => d + "/" + n;
    export const basename = (p) => p.split("/").pop();
    export const dirname = (p) => p.slice(0, p.lastIndexOf("/"));
    export const isPage = () => true;
    export const api = async (_method, _path, { query }) => globalThis.__ls(query);`,
})] });

const FILES = Array.from({ length: 1205 }, (_, i) => `f${String(i).padStart(4, "0")}`);
const paths = (names) => names.map((n) => `/r/${n}`);
const node = (path) => ({ path, loaded: false, writable: false, total: 0, gen: 0, pages: new Map(), pending: new Set(), children: new Map() });

/** The tree over /r with its first page read and the cursor on row `at`. `asked(query)` runs, and is waited for,
 *  before each listing is answered with what the disk held as it was asked for. */
async function fixture(at, asked = () => {}) {
  const disk = { gen: 1, "/r": [...FILES] }, root = node("/r"), said = [];
  const t = Object.assign(Object.create(Tree.prototype), {
    root, nodes: new Map([["/r", root]]), expanded: new Set(), selected: new Set(), cursor: at, anchor: at, rowH: 20, version: 0,
    el: { clientHeight: 200, scrollTop: 0 }, epoch: 0, expandRun: 0, picks: 0, cb: { changed() {}, notify: (m) => said.push(m) }, queue() {}, edit: {},
  });
  t.rows = { get version() { return t.version; }, filter: "", get root() { return t.root; }, nodes: t.nodes, creatingIn: () => 0, load() {} };
  t.pager = new Pager({ get epoch() { return t.epoch; }, query: (q) => q, collapse: (p) => t.collapse(p, false, false), moved() { t.version++; }, queue() {} });
  /** The files of /r are `names` now, and terminumd says it changed. */
  const change = (names) => { disk.gen++; disk["/r"] = names; void t.refreshDirs(["/r"]); };
  const f = { t, disk, said, change, input: new TreeInput(t) };
  globalThis.__ls = async (query) => {
    const names = disk[query.path], gen = disk.gen, { offset, limit = 500, locate } = query;
    await asked(query, f);
    return { status: "ready", gen, total: names.length, writable: true, entries: names.slice(offset, offset + limit).map((n) => ({ n, k: "f", s: 1 })),
      ...(locate && { located: names.includes(locate) ? names.indexOf(locate) : null }) };
  };
  await t.load(root, 0);
  return f;
}
/** `what` once, as the page of /r at `offset` is asked for. */
const once = (offset, what) => { let done = false; return (q, f) => { if (!done && q.path === "/r" && !q.locate && q.offset === offset) { done = true; return what(f); } }; };

// the page's own answer comes after the changed folder's first page, or before it: then it is an older read's, dropped
for (const order of ["after", "before"]) {
  const during = (offset, files) => {
    let first = true;
    return async (q, f) => {
      if (q.locate) return;
      if (q.offset === offset && first) { first = false; f.change(files); if (order === "after") await tick(); }
      else if (q.offset === 0 && !first && order === "before") await tick();
    };
  };
  for (const [change, files] of [["made above", ["a-new", ...FILES]], ["deleted above", FILES.slice(1)], ["written, no name changed", FILES]]) {
    const when = `though a file was ${change} meanwhile and the page's answer came ${order} the folder's`;
    test(`AC-62 End selects the last row, ${when}`, async () => {
      const { t, input } = await fixture(0, during(1000, files));
      await input.rangeTo(1204, false);
      assert.deepEqual([...t.selected], ["/r/f1204"]);
    });
    test(`AC-66 a ⇧-range keeps its two ends, ${when}`, async () => {
      const { t, input } = await fixture(10, during(500, files));
      await input.rangeTo(1204);
      assert.deepEqual([...t.selected], paths(FILES.slice(10)));
    });
  }
}

test("AC-66 a ⇧-range up to a row whose page is read ends on that file, not on its old number", async () => {
  const { t, input } = await fixture(3, once(500, (f) => f.change(["a-new", ...FILES])));
  await t.load(t.root, 2);
  await input.rangeTo(1100);
  assert.deepEqual([...t.selected], paths(FILES.slice(3, 1101)));
});

test("AC-66 the last row read deleted meanwhile: the range starts over and holds what is there", async () => {
  const left = FILES.filter((n) => n !== "f0499");
  const { t, input } = await fixture(3, once(500, (f) => f.change(left)));
  await input.rangeTo(1204);
  assert.deepEqual([...t.selected], paths(left.slice(3)));
});

test("AC-66 a ⇧-range whose end was deleted meanwhile selects nothing, not another file, and says so", async () => {
  const { t, input, said } = await fixture(3, once(500, (f) => f.change(FILES.filter((n) => n !== "f1100"))));
  await t.load(t.root, 2);
  await input.rangeTo(1100);
  assert.deepEqual([...t.selected], []);
  assert.equal(said.length, 1);
});

test("AC-66 a page that cannot be read leaves no part of the range selected", async () => {
  const { t, input } = await fixture(0, (q) => { if (q.offset === 1000) throw new Error("no answer"); });
  await input.rangeTo(1204);
  assert.deepEqual([...t.selected], []);
  assert.equal(t.root.error, "no answer");
});

test("AC-66 a folder that never stands still: the range ends, selects nothing and says so", async () => {
  let n = 0;
  const { t, input, said } = await fixture(0, (q, f) => { if (q.offset === 1000) f.change([`a${n++}`, ...FILES]); });
  await input.rangeTo(1204, false);
  assert.deepEqual([...t.selected], []);
  assert.deepEqual(said, ["Nothing selected: the folder changed meanwhile"]);
});

test("AC-66 a ⇧-range in an open folder whose own place moved ends on that folder's files", async () => {
  const names = [...FILES, "sub"];                                       // "sub" is on the third page: re-finding it takes a request
  let moved = false;
  const { t, disk, input, change } = await fixture(0, async (q, f) => {
    if (q.locate === "sub" && moved) await tick();
    if (q.path === "/r/sub" && q.offset === 500 && !moved) { moved = true; f.change(["a-new", ...names]); await tick(); }
  });
  disk["/r/sub"] = FILES.slice(0, 700);
  change(names); await tick();
  t.nodes.set("/r/sub", node("/r/sub"));
  await t.expand("/r/sub");
  const at = names.indexOf("sub") + 1;                                   // sub's first file
  t.anchor = t.cursor = at + 2;
  await input.rangeTo(at + 699);
  assert.deepEqual([...t.selected], FILES.slice(2, 700).map((n) => `/r/sub/${n}`));
});

test("AC-62 a row the user picks while a range reads its pages stays the selection, a changed folder or not", async () => {
  for (const changed of [false, true]) {
    let picked;
    const { t, input } = await fixture(0, once(500, (f) => { if (changed) f.change(["a-new", ...FILES]); picked(); }));
    picked = () => input.select("/r/f0002", 2);
    await input.rangeTo(1204);
    assert.deepEqual([...t.selected], ["/r/f0002"], `changed: ${changed}`);
  }
});
