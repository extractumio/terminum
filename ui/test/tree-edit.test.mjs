// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// The name's field in the tree (AC-57, AC-58) takes the focus when it is drawn, however late that is,
// and once: a later draw of the same field leaves the focus and the selection as the user has them.
// A field drawn after the user went elsewhere (a dialog, the editor) leaves the focus there.
import assert from "node:assert/strict";
import { test } from "node:test";
import { load } from "./bundle.mjs";

const { InlineEdit } = await load("src/tree-edit.ts");

/** An InlineEdit on a stand-in document where, as in a browser, focus() does nothing on a hidden element. */
function fixture() {
  const classes = new Set();
  const input = { value: "", focused: 0, selection: null, addEventListener() {},
    focus() { if (classes.has("on")) this.focused++; }, setSelectionRange(a, b) { this.selection = this.value.slice(a, b); } };
  const tree = { name: "tree", contains: (e) => e === tree };
  const el = { style: {}, parentElement: tree, querySelector: (s) => (s === "input" ? input : { textContent: "" }),
    classList: { add: (c) => classes.add(c), remove: (c) => classes.delete(c), toggle: (c, on) => (on ? classes.add(c) : classes.delete(c)) } };
  const frames = [];
  const doc = globalThis.document = { createElement: () => el, body: { name: "body" }, activeElement: tree, here: true, hasFocus() { return this.here; } };
  globalThis.requestAnimationFrame = (f) => frames.push(f);
  const ends = { error: null, done: 0 };   // what a commit answers, and how often the tree got the keys back
  const edit = new InlineEdit({ commit: async () => ends.error, rerender() {}, done() { ends.done++; } });
  return { edit, input, doc, tree, ends, frame: () => { for (const f of frames.splice(0)) f(); } };
}

test("a field drawn after the next frame has the focus and its name preselected", () => {
  const { edit, input, frame } = fixture();
  edit.start({ mode: "rename", dir: "/r", path: "/r/hello.py" });
  frame();
  edit.place(-1, 0, 20);                  // drawn without its row: the folder is still being read
  frame();
  assert.equal(input.focused, 0);
  edit.place(3, 0, 20);
  assert.equal(input.focused, 1);
  assert.equal(input.selection, "hello");
});

test("a field drawn again keeps the focus and the selection the user made", () => {
  const { edit, input } = fixture();
  edit.start({ mode: "rename", dir: "/r", path: "/r/hello.py" });
  edit.place(3, 0, 20);
  input.selection = "typed";
  edit.place(4, 0, 20);
  assert.equal(input.focused, 1);
  assert.equal(input.selection, "typed");
});

test("a new file's empty field has the focus once drawn, also right after another was left", () => {
  const { edit, input } = fixture();
  edit.start({ mode: "file", dir: "/r" });
  edit.cancel();
  edit.place(-1, 0, 20);
  assert.equal(input.focused, 0);
  edit.start({ mode: "folder", dir: "/r" });
  edit.place(0, 0, 20);
  assert.equal(input.focused, 1);
});

test("a field drawn after the user went to a dialog or the editor leaves the focus there", () => {
  const { edit, input, doc } = fixture();
  edit.start({ mode: "rename", dir: "/r", path: "/r/hello.py" });
  edit.place(-1, 0, 20);                  // its row is scrolled away
  doc.activeElement = { name: "Cancel" };
  edit.place(3, 0, 20);
  doc.activeElement = doc.body;           // the dialog closed: a later draw does not take the focus either
  edit.place(3, 0, 20);
  assert.equal(input.focused, 0);
});

test("a field drawn after the user went to the docked View's editor, another frame, leaves the focus there", () => {
  const { edit, input, doc } = fixture();
  edit.start({ mode: "rename", dir: "/r", path: "/r/hello.py" });
  doc.here = false;                       // this frame's activeElement is still the tree
  edit.place(3, 0, 20);
  assert.equal(input.focused, 0);
});

test("a field started from a button or a menu that is gone when it is drawn has the focus", () => {
  for (const meanwhile of ["same", "body", "tree"]) {
    const { edit, input, doc, tree } = fixture();
    const button = doc.activeElement = { name: "New File" };
    edit.start({ mode: "file", dir: "/r" });
    doc.activeElement = { same: button, body: doc.body, tree }[meanwhile];
    edit.place(0, 0, 20);
    assert.equal(input.focused, 1, meanwhile);
  }
});

test("AC-58 a rename that ends, done or refused, takes the keys only where the user has not gone to the editor", async () => {
  for (const [where, back] of [["tree", 1], ["body", 1], ["editor", 0], ["docked", 0]]) for (const error of [null, "already exists"]) {
    const { edit, input, doc, tree, ends } = fixture();
    edit.start({ mode: "rename", dir: "/r", path: "/r/hello.py" });
    edit.place(3, 0, 20);
    ends.error = error;
    const ended = edit.commit();
    doc.activeElement = { tree, body: doc.body, editor: { name: "editor" }, docked: tree }[where];
    doc.here = where !== "docked";
    const had = input.focused;
    await ended;
    assert.deepEqual([ends.done, input.focused - had], error ? [0, back] : [back, 0], `${where}, ${error}`);
  }
});
