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
    export const isDirKind = (k) => k === "d" || k === "L";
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
    root, pendingOpen: new Set(), nodes: new Map([["/r", root]]), expanded: new Set(), selected: new Set(), cursor: at, anchor: at, rowH: 20, version: 0,
    el: { clientHeight: 200, scrollTop: 0 }, epoch: 0, expandRun: 0, picks: 0, cb: { changed() {}, notify: (m) => said.push(m) }, queue() {}, edit: { cancel() {} }, layer: {}, rooted: [], render() {},
  });
  t.rows = { get version() { return t.version; }, filter: "", get root() { return t.root; }, nodes: t.nodes, creatingIn: () => 0, load() {} };
  t.pager = new Pager({ get epoch() { return t.epoch; }, query: (q) => q, collapse: (p) => t.collapse(p, false, false), defer: (p) => t.detach(p, true), resume: (n) => void t.reopener()(n.path), moved() { t.moved(); }, filled(n, page) { t.filled(n, page); }, queue() {} });
  /** The files of /r are `names` now, and terminumd says it changed. */
  const refresh = (names) => { disk.gen++; disk["/r"] = names; return t.refreshDirs(["/r"]); };
  const f = { t, disk, said, refresh, change: (names) => void refresh(names), input: new TreeInput(t) };
  globalThis.__ls = async (query) => {
    const names = disk[query.path], gen = disk.gen, { offset, limit = 500, locate } = query;
    await asked(query, f);
    return { status: "ready", gen, total: names.length, writable: true, entries: names.slice(offset, offset + limit).map((n) => ({ n, k: disk[query.path + "/" + n] ? "d" : "f", s: 1 })),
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

test("AC-66 a row already read deleted meanwhile: the range holds what is there", async () => {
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

test("AC-66 sorted by time, a row already read written meanwhile moves to the top: the range keeps to its two ends", async () => {
  const { t, input } = await fixture(400, once(500, (f) => f.change(["f0499", ...FILES.filter((n) => n !== "f0499")])));
  await input.rangeTo(1204);
  assert.deepEqual([...t.selected].sort(), paths(FILES.slice(400).filter((n) => n !== "f0499")));
});

/** /r holds `names`, those in `open` folders of 700 files, shown open. */
async function opened(names, open, asked) {
  const f = await fixture(0, asked);
  for (const d of open) f.disk[`/r/${d}`] = FILES.slice(0, 700);
  f.change(names); await tick();
  for (const d of open) { f.t.nodes.set(`/r/${d}`, node(`/r/${d}`)); await f.t.expand(`/r/${d}`); }
  return f;
}

test("AC-66 a page of an open folder inside the range cannot be read: nothing selected, not the folder alone", async () => {
  const { t, input, said } = await opened(["a", "b", "z"], ["b"], (q) => { if (q.path === "/r/b" && q.offset === 500) throw new Error("no answer"); });
  await input.rangeTo(702);
  assert.deepEqual([...t.selected], []);
  assert.equal(said.length, 1);
});

test("AC-66 another open folder of the range cannot be read any more: nothing selected; one shown so from the start is passed", async () => {
  let fail = false, once = true;
  const { t, input, said } = await opened(["a", "b", "z"], ["a", "b"], async (q, f) => {
    if (fail && q.path === "/r/b") throw new Error("no answer");
    if (q.path === "/r/a" && q.offset === 500 && once) { once = false; fail = true; await f.t.refreshDirs(["/r/b"]); }
  });
  await input.rangeTo(1402);
  assert.deepEqual([...t.selected], []);
  assert.equal(said.length, 1);
  await input.rangeTo(703);                                              // a, its files, b, what is wrong with b, z
  assert.deepEqual([...t.selected], ["/r/a", ...FILES.slice(0, 700).map((n) => `/r/a/${n}`), "/r/b", "/r/z"]);
});

test("AC-66 the folder above the range's folder cannot be read any more: nothing selected, not other rows", async () => {
  let once = true;
  const f = await opened(["a", ...FILES], ["a"], async (q, { t }) => {
    if (q.path === "/r/a" && !once) throw new Error("no answer");
    if (q.path === "/r/a/b" && q.offset === 500 && once) { once = false; await t.refreshDirs(["/r/a"]); }
  });
  const { t, disk, input, said } = f;
  disk["/r/a"] = ["b"]; disk["/r/a/b"] = [...FILES];
  await t.refreshDirs(["/r/a"]);
  t.nodes.set("/r/a/b", node("/r/a/b")); await t.expand("/r/a/b");
  t.anchor = t.cursor = 2;                                               // a, b, b's first file
  await t.load(t.nodes.get("/r/a/b"), 2);
  await input.rangeTo(1102);
  assert.deepEqual([...t.selected], []);
  assert.equal(said.length, 1);
});

test("AC-66 a ⇧-click on a row drawn before its page was dropped takes that file, not its old number", async () => {
  const { t, input, change } = await fixture(3);
  const left = FILES.filter((n) => n !== "f0700");
  change(left); await tick();
  input.select("/r/f1100", 1100, "range");                               // as drawn: its page is not held any more
  while (!t.selected.size) await tick();
  assert.deepEqual([...t.selected], paths(left.slice(3, 1100)));
});

test("AC-66 sorted by time, an end written meanwhile now stands past the other: nothing selected, and said so", async () => {
  const { t, input, said } = await fixture(400, once(500, (f) => f.change(["f1100", ...FILES.filter((n) => n !== "f1100")])));
  await t.load(t.root, 2);
  await input.rangeTo(1100);
  assert.deepEqual([...t.selected], []);
  assert.equal(said.length, 1);
});

test("AC-66 a ⇧-range into an open folder that is still being found again holds the folder's own row too", async () => {
  let moved = false, found;
  const { t, input, change } = await opened(FILES, ["f0600"], (q) => moved && q.locate === "f0600" ? new Promise((r) => { found = r; }) : undefined);
  moved = true;
  change(["a-new", ...FILES]);
  for (let n = 0; n < 50 && !found; n++) await tick();
  t.anchor = t.cursor = 500;                                             // f0499; the folder's files show one row too high
  const range = input.rangeTo(t.indexNow("/r/f0600/f0002"));
  for (let n = 0; n < 50; n++) await tick();
  found();
  await range;
  assert.deepEqual([...t.selected], [...paths(FILES.slice(499, 601)), "/r/f0600/f0000", "/r/f0600/f0001", "/r/f0600/f0002"]);
});

test("AC-66 a folder that never stands still: the range ends, selects nothing and says so", async () => {
  let n = 0;
  const { t, input, said } = await fixture(0, (q, f) => { if (q.offset === 1000) f.change([`a${n++}`, ...FILES]); });
  await input.rangeTo(1204, false);
  assert.deepEqual([...t.selected], []);
  assert.deepEqual(said, ["Nothing selected: the folder changed or could not be read"]);
});

test("AC-66 a ⇧-range in an open folder whose own place moved ends on that folder's files", async () => {
  const names = [...FILES, "sub"];                                       // "sub" is on the third page: re-finding it takes a request
  let moved = false;
  const { t, input } = await opened(names, ["sub"], async (q, f) => {
    if (q.locate === "sub" && moved) await tick();
    if (q.path === "/r/sub" && q.offset === 500 && !moved) { moved = true; f.change(["a-new", ...names]); await tick(); }
  });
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

test("AC-55 a scrolled selection on a later page keeps its cursor and range anchor", async () => {
  const { t, input } = await fixture(0);
  await t.setRoot("/r", [], ["/r/f1005"], 20000);
  assert.deepEqual([t.cursor, t.anchor, t.scroll], [1005, 1005, 20000]);
  input.onKey({ key: "ArrowUp", shiftKey: false, preventDefault() {} });
  await tick();
  assert.deepEqual([[...t.selected], t.scroll], [["/r/f1004"], 20000]);
  await t.setRoot("/r", [], ["/r/f1005"], 100);
  assert.deepEqual([t.cursor, t.scroll], [1005, 100], "the user scrolled away from the selection");
});

test("AC-55 host unavailable at load: retry open descendants on refresh, honor deletion and Collapse all", async () => {
  for (const action of ["recover", "delete", "file", "collapse"]) {
    let offline = false;
    const { t, disk } = await fixture(0, () => { if (offline) throw new Error("offline"); });
    const kept = ["/r/src", "/r/src/db"];
    Object.assign(disk, { "/r": ["src"], "/r/src": ["db"], "/r/src/db": [] });
    offline = true;
    await t.setRoot("/r", kept, []);
    assert.deepEqual(t.open, kept);
    if (action === "collapse") t.collapseAll();
    if (action === "delete") disk["/r"] = [];
    if (action === "file") delete disk["/r/src"];
    offline = false;
    await t.refreshDirs(["/r"]);
    const expected = action === "recover" ? kept : [];
    assert.deepEqual(t.open, expected, action);
    assert.deepEqual([...t.expanded], expected, action);
  }
});

test("AC-55 a failed lookup on a later page keeps an open folder until its parent is read", async () => {
  let failed = false, tries = 0;
  const { t, disk } = await fixture(0, (q) => {
    if (q.locate && failed) { tries++; throw new Error("unreachable"); }
  });
  const dir = "/r/f0501";
  disk[dir] = [];
  await t.setRoot("/r", [dir], []);
  failed = true;
  await t.refreshDirs(["/r"]);
  assert.deepEqual(t.open, [dir]);
  assert.equal(t.expanded.size, 0);
  await t.refreshDirs([dir]);
  assert.equal(tries, 1);
  failed = false;
  await t.refreshDirs(["/r"]);
  assert.deepEqual([...t.expanded], [dir]);
});

test("AC-61 open folders on opposite pages cannot ask for each other without a pause", async (ctx) => {
  let changing = false, calls = 0;
  const { t, disk } = await fixture(0, (q, f) => {
    if (q.path === "/r" && changing) {
      f.disk.gen++;
      if (++calls > 20) throw new Error("unbounded relocation");
    }
  });
  const kept = ["/r/f0499", "/r/f0500"];
  for (const dir of kept) disk[dir] = [];
  await t.setRoot("/r", kept, []);
  ctx.mock.timers.enable({ apis: ["setTimeout"] });
  changing = true;
  disk.gen++;
  await t.load(t.root, 1);
  const settle = () => new Promise((resolve) => setImmediate(resolve));
  for (let i = 0; i < 3; i++) {
    const before = calls;
    ctx.mock.timers.tick(499); await settle();
    assert.equal(calls, before);
    assert.deepEqual(t.open.toSorted(), kept);
    ctx.mock.timers.tick(1); await settle();
    assert.ok(calls > before && calls <= before + 3);
  }
  changing = false;
  ctx.mock.timers.tick(500); await settle();  // the last change may still displace the other page
  ctx.mock.timers.tick(500); await settle();
  assert.deepEqual([...t.expanded].toSorted(), kept);
  assert.deepEqual([...t.root.pages.keys()].sort(), [0, 1]);
});

for (const at of [3, 499, 1005]) {
  test(`AC-58 AC-62 AC-66 F2, Enter and a shift range follow row ${at} when siblings change`, async () => {
    const { t, input, refresh } = await fixture(0);
    const path = (i) => "/r/" + FILES[i], renamed = [], opened = [];
    t.startRename = (p) => renamed.push(p);
    t.cb.open = (p) => opened.push(p);
    const key = (key, shiftKey = false) => input.onKey({ key, shiftKey, preventDefault() {} });
    await input.rangeTo(at, false);
    await refresh(["a", ...FILES]);
    key("F2"); key("Enter");
    assert.deepEqual([renamed, opened, t.cursorPath], [[path(at)], [path(at)], path(at)]);
    key("ArrowDown", true); await tick();
    assert.deepEqual([...t.selected], [path(at), path(at + 1)]);
    await refresh(FILES);
    assert.deepEqual([t.anchor, t.cursor], [at, at + 1]);
    key("ArrowDown", true); await tick();
    assert.deepEqual([...t.selected], [path(at), path(at + 1), path(at + 2)]);
    key("ArrowUp"); await tick();
    assert.deepEqual([...t.selected], [path(at + 1)]);
    await refresh(FILES.filter((_, i) => i !== at + 1));
    key("F2"); key("Enter");
    assert.deepEqual([renamed, opened], [[path(at)], [path(at)]], "a vanished row has no replacement");
  });
}

test("AC-58 a later page restores the key target unless the user moved on", async () => {
  const { t, input, disk } = await fixture(0);
  await input.rangeTo(510, false);
  disk.gen++;
  disk["/r"] = ["a", ...FILES];
  await t.load(t.root, 0, true);
  assert.equal(t.cursor, -1);
  await t.load(t.root, 1);
  assert.equal(t.cursor, 511);
  disk.gen++;
  await t.load(t.root, 0, true);
  await input.rangeTo(2, false);
  await t.load(t.root, 1);
  assert.equal(t.cursor, 2);
});

for (const gesture of ["ArrowDown", "new click", "focus left", "Shift+Home", "Shift+click"]) {
  test("AC-62 AC-66 input during a watch refresh and an unrelated read: " + gesture, async () => {
    let release;
    const { t, input, refresh } = await fixture(0, (q) =>
      q.locate === FILES[510] && new Promise((resolve) => { release = resolve; }));
    await input.rangeTo(510, false);
    const loading = refresh(["a", ...FILES]);
    await tick();
    assert.equal(t.cursor, -1);
    await t.refreshDirs(["/another"]);
    const changed = new Promise((resolve) => { t.cb.changed = resolve; });
    if (gesture === "focus left") {
      t.el.ownerDocument = { activeElement: t.el };
      t.startRename = () => assert.fail("F2 after focus left");
      input.onKey({ key: "F2", preventDefault() {} });
      t.el.ownerDocument.activeElement = {};
    } else if (gesture === "Shift+click") input.select("/r/f0498", 499, "range");
    else if (gesture === "Shift+Home") input.onKey({ key: "Home", shiftKey: true, preventDefault() {} });
    else input.onKey({ key: "ArrowDown", shiftKey: false, preventDefault() {} });
    if (gesture === "new click") input.select("/r/f0001", 2);
    release();
    await loading;
    if (gesture !== "focus left") await changed;
    if (gesture === "focus left") assert.deepEqual([...t.selected], ["/r/f0510"]);
    else if (gesture === "Shift+click") assert.deepEqual([...t.selected], paths(FILES.slice(498, 511)));
    else if (gesture === "Shift+Home") assert.deepEqual([...t.selected], paths(["a", ...FILES.slice(0, 511)]));
    else assert.deepEqual([...t.selected], [gesture === "new click" ? "/r/f0001" : "/r/f0511"]);
  });
}

test("AC-66 a stale shift click can share its old row number with the relocated anchor", async () => {
  const { t, input, refresh } = await fixture(0);
  await input.rangeTo(498, false);
  await refresh(["a", ...FILES]);
  input.select("/r/f0499", 499, "range");
  await tick();
  assert.deepEqual([...t.selected], ["/r/f0498", "/r/f0499"]);
});

test("AC-66 a stale shift click can also land above the relocated anchor", async () => {
  const { t, input, refresh } = await fixture(0);
  await input.rangeTo(1001, false);
  await refresh(FILES.slice(1));
  input.select("/r/f1000", 1000, "range");
  await tick();
  assert.deepEqual([...t.selected], ["/r/f1000", "/r/f1001"]);
  assert.equal(t.cursor, 999);
});

test("AC-66 Shift+Up before End's page arrives keeps the last file as the anchor", async () => {
  const { t, input, refresh } = await fixture(0);
  input.onKey({ key: "End", shiftKey: false, preventDefault() {} });
  input.onKey({ key: "ArrowUp", shiftKey: true, preventDefault() {} });
  await tick();
  await refresh(["a", ...FILES]);
  assert.equal(t.anchor, 1205);
});
