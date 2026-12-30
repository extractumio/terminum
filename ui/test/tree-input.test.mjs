// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// ← on a file selects its folder once the tree revealed it, and only then: not when the reveal
// failed. A newer selection meanwhile: tree-reveal.test.mjs, with the real reveal.
// A click on a row drawn before the rows moved puts the cursor on that row's file, so F2 renames it (AC-58).
import assert from "node:assert/strict";
import { test } from "node:test";
import { load } from "./bundle.mjs";

const { TreeInput } = await load("src/tree-input.ts");

function setup() {
  const root = { path: "/r", loaded: true, total: 1, children: new Map(), pages: new Map(), pending: new Set(), gen: 1 };
  let finish;
  const t = {
    root, cursor: 3, anchor: 3, rowH: 20, el: { clientHeight: 200 }, expanded: new Set(), selected: new Set(["/r/src/a.rs"]),
    pendingMove() {}, picks: 0, pick() { return ++this.picks; }, rows: { version: 0, filter: "", root, nodes: new Map(), creatingIn: () => 0, load() {} },
    cb: { changed() {} }, queue() {},
    descAt: () => ({ isDir: false, p: "/r/src/a.rs", d: { dir: { path: "/r/src" } } }),
    reveal: () => new Promise((r) => { finish = r; }),
  };
  const input = new TreeInput(t);
  const left = () => input.onKey({ key: "ArrowLeft", metaKey: false, ctrlKey: false, altKey: false, shiftKey: false, preventDefault() {} });
  return { t, left, finish: async (found) => { finish(found); await new Promise((r) => setTimeout(r, 0)); } };
}

test("← on a file selects its folder once it is revealed", async () => {
  const { t, left, finish } = setup();
  left();
  await finish(true);
  assert.deepEqual([...t.selected], ["/r/src"]);
});

test("← does not select the old folder when the reveal failed (a new root meanwhile)", async () => {
  const { t, left, finish } = setup();
  left();
  t.selected = new Set(["/other/x"]);        // the new root's own selection
  await finish(false);
  assert.deepEqual([...t.selected], ["/other/x"]);
});

test("a click on a row drawn before the rows moved puts the cursor on that file, and F2 renames it", async () => {
  Object.defineProperty(globalThis, "localStorage", { value: { getItem: () => null }, configurable: true });
  const { Tree } = await load("src/tree.ts"), { Pager } = await load("src/tree-load.ts");
  const names = ["app.py", "hello.py", "README.md"], renamed = [];
  const root = { path: "/r", loaded: true, total: 3, gen: 1, children: new Map(), pages: new Map([[0, names.map((n) => ({ n, k: "f", s: 1 }))]]), pending: new Set() };
  const t = Object.assign(Object.create(Tree.prototype), {
    root, nodes: new Map([["/r", root]]), pager: new Pager({}), expanded: new Set(), selected: new Set(), cursor: -1, anchor: -1, picks: 0,
    rows: { version: 1, filter: "", root, nodes: new Map(), creatingIn: () => 0, load() {} }, el: { clientHeight: 200 }, rowH: 20,
    cb: { changed() {}, open() {}, context() {} }, queue() {}, startRename: (p) => renamed.push(p),
  });
  const input = new TreeInput(t), f2 = () => input.onKey({ key: "F2", preventDefault() {} });
  const drawn = { dataset: { p: "/r/hello.py", i: "2", d: "0" } };      // under a name field's row, closed since: hello.py is row 1 now
  const target = { closest: (s) => (s === ".inline-edit" ? null : drawn) };
  t.cb.open = () => assert.fail("Shift-click must only select");
  input.onClick({ target, shiftKey: true });
  t.cb.open = () => {};
  f2();
  t.selected.clear();
  input.onContext({ target, preventDefault() {} });
  f2();
  drawn.dataset = { p: "/r/gone.py", i: "2", d: "0" };                  // its old row belongs to another file
  input.onClick({ target });
  f2();
  assert.equal(t.cursor, -1);
  assert.deepEqual(renamed, ["/r/hello.py", "/r/hello.py"]);
});
