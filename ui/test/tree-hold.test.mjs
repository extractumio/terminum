// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// A re-root keeps the rows drawn until the new folder's are in and swaps them whole (AC-51): no
// empty tree or "reading…" between; a slow listing shows "reading…" after the hold; of two
// re-roots the older one's end does not show the newer one's unfinished tree.
import assert from "node:assert/strict";
import { test } from "node:test";
import { load } from "./bundle.mjs";

Object.defineProperty(globalThis, "localStorage", { value: { getItem: () => null }, configurable: true });
const { Tree } = await load("src/tree.ts");

const LISTINGS = { "/old": ["was.rs"], "/new": ["now.rs"], "/next": ["then.rs"] };

/** A Tree drawn with /old's rows whose listings wait for `arrive(path)`. */
function fixture() {
  const waiting = new Map();
  const t = Object.assign(Object.create(Tree.prototype), {
    root: null, nodes: new Map(), expanded: new Set(), selected: new Set(), cursor: -1, anchor: -1, rowH: 20, version: 0,
    el: { clientHeight: 200, scrollTop: 60 }, epoch: 0, picks: 0, rooting: null, rooted: [], held: 0, filter: "", dropAt: null,
    layer: { innerHTML: "was.rs", style: {} }, spacer: { style: {} },
    edit: { cancel() {}, renaming: () => false, place() {}, creatingIn: () => 0 }, queue() { t.render(); },
    load: (n) => new Promise((done) => waiting.set(n.path, () => {
      Object.assign(n, { loaded: true, writable: true, total: LISTINGS[n.path].length, gen: 1 });
      n.pages.set(0, LISTINGS[n.path].map((name) => ({ n: name, k: "f", s: 1 })));
      done();
    })),
  });
  t.rows = { get version() { return t.version; }, filter: "", get root() { return t.root; }, nodes: t.nodes, creatingIn: () => 0, load() {} };
  return { t, arrive: (p) => waiting.get(p)(), drawn: () => t.layer.innerHTML };
}

test("a re-root keeps the rows drawn until the new folder's are in, then swaps them", async () => {
  const { t, arrive, drawn } = fixture();
  const shown = t.setRoot("/new", [], []);
  t.render();
  assert.equal(drawn(), "was.rs");
  assert.equal(t.el.scrollTop, 60);                       // the rows left do not jump either
  assert.equal(t.layer.style.pointerEvents, "none");      // nor take a click: they are not this tree's
  arrive("/new");
  await shown;
  assert.match(drawn(), /now\.rs/);
  assert.doesNotMatch(drawn(), /was\.rs|reading/);
  assert.equal(t.el.scrollTop, 0);
  assert.equal(t.layer.style.pointerEvents, "");
});

test("a listing slower than the hold shows reading… until it is in", async () => {
  const { t, arrive, drawn } = fixture();
  const shown = t.setRoot("/new", [], []);
  await new Promise((r) => setTimeout(r, 260));
  assert.match(drawn(), /reading…/);
  arrive("/new");
  await shown;
  assert.match(drawn(), /now\.rs/);
});

test("an older re-root's end does not show a newer one's unfinished tree", async () => {
  const { t, arrive, drawn } = fixture();
  const first = t.setRoot("/new", [], []);
  const second = t.setRoot("/next", [], []);
  arrive("/new");
  await first;
  t.render();
  assert.equal(drawn(), "was.rs");
  arrive("/next");
  await second;
  assert.match(drawn(), /then\.rs/);
});

test("AC-55 a tree still being read says the scroll and the open folders asked for, not those of the rows left", async () => {
  const { t, arrive } = fixture();
  t.expanded = new Set(["/old/src"]);
  const shown = t.setRoot("/new", ["/new/src"], [], 0);
  assert.deepEqual([t.open, t.scroll, t.el.scrollTop], [["/new/src"], 0, 60]);
  const newer = t.setRoot("/next", [], [], 0);
  arrive("/new");
  await shown;
  assert.deepEqual([t.open, t.scroll], [[], 0]);          // the older one's end leaves the newer one's
  arrive("/next");
  await newer;
  assert.deepEqual([t.open, t.scroll], [[], 0]);
});
