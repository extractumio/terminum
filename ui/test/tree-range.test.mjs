// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// End and a ⇧-range over pages not read yet while the folder changes on disk (AC-62, AC-66): the range goes
// on to the row the user named, never to nothing or to a part. The real Tree, input and paging over a
// folder of 1205 files, whose listings a test changes as they are asked for.
import assert from "node:assert/strict";
import { test } from "node:test";
import { load, stubs } from "./bundle.mjs";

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

/** The tree over /r with its first page read and the cursor on row `at`. `asked(offset)` runs as a page is asked for. */
async function fixture(at, asked = () => {}) {
  const disk = { gen: 1, names: [...FILES] };
  const root = { path: "/r", loaded: false, writable: false, total: 0, gen: 0, pages: new Map(), pending: new Set(), children: new Map() };
  const t = Object.assign(Object.create(Tree.prototype), {
    root, nodes: new Map([["/r", root]]), expanded: new Set(), selected: new Set(), cursor: at, anchor: at, rowH: 20, version: 0,
    el: { clientHeight: 200, scrollTop: 0 }, epoch: 0, expandRun: 0, selectionRun: 0, moves: 0, picks: 0, cb: { changed() {} }, queue() {}, edit: {},
  });
  t.rows = { get version() { return t.version; }, filter: "", get root() { return t.root; }, nodes: t.nodes, creatingIn: () => 0, load() {} };
  t.pager = new Pager({ get epoch() { return t.epoch; }, query: (q) => q, collapse() {}, touch() { t.version++; }, moved() { t.moves++; } });
  globalThis.__ls = async ({ offset, limit = 500, locate }) => {
    if (locate === undefined) await asked(offset, { t, disk, change });
    return { status: "ready", gen: disk.gen, total: disk.names.length, writable: true,
      entries: disk.names.slice(offset, offset + limit).map((n) => ({ n, k: "f", s: 1 })), ...(locate && { located: disk.names.indexOf(locate) }) };
  };
  /** The folder's files are `names` now, and terminumd says it changed. */
  const change = (names) => { disk.gen++; disk.names = names; void t.refreshDirs(["/r"]); };
  await t.load(root, 0);
  return { t, input: new TreeInput(t) };
}
/** `what` once, as the page at `offset` is asked for. */
const once = (offset, what) => { let done = false; return (o, f) => { if (o === offset && !done) { done = true; return what(f); } }; };

for (const [change, files] of [["made above", ["a-new", ...FILES]], ["deleted above", FILES.slice(1)], ["written, no name changed", FILES]]) {
  test(`AC-62 End selects the last row though a file was ${change} while its page was read`, async () => {
    const { t, input } = await fixture(0, once(1000, (f) => f.change(files)));
    await input.rangeTo(1204, false);
    assert.deepEqual([...t.selected], ["/r/f1204"]);
  });

  test(`AC-66 a ⇧-range keeps its two ends though a file was ${change} while its pages were read`, async () => {
    const { t, input } = await fixture(10, once(500, (f) => f.change(files)));
    await input.rangeTo(1204);
    assert.deepEqual([...t.selected], paths(FILES.slice(10)));
  });
}

test("AC-66 a ⇧-range up to a row whose page is read ends on that file, not on its old number", async () => {
  const { t, input } = await fixture(3, once(500, (f) => f.change(["a-new", ...FILES])));
  await t.load(t.root, 2);
  await input.rangeTo(1100);
  assert.deepEqual([...t.selected], paths(FILES.slice(3, 1101)));
});

test("AC-66 a ⇧-range whose end was deleted meanwhile selects nothing, not another file", async () => {
  const { t, input } = await fixture(3, once(500, (f) => f.change(FILES.filter((n) => n !== "f1100"))));
  await t.load(t.root, 2);
  await input.rangeTo(1100);
  assert.deepEqual([...t.selected], []);
});

test("AC-66 a page that cannot be read leaves no part of the range selected", async () => {
  const { t, input } = await fixture(0, (offset) => { if (offset === 1000) throw new Error("no answer"); });
  await input.rangeTo(1204);
  assert.deepEqual([...t.selected], []);
  assert.equal(t.root.error, "no answer");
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
