// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// A folder's color (AC-01): one hue per folder, apart for unrelated folders, near for nested ones.
import assert from "node:assert/strict";
import test from "node:test";
import { HOST_HUES, folderHues, folderKey, hostHues } from "../static/dircolors.js";

const key = (dir, host = null) => folderKey({ sub: ["zsh", dir], host });
const gap = (a, b) => { const d = Math.abs(a - b) % 360; return Math.min(d, 360 - d); };

test("rows in one folder share its hue; the folder is keyed with its host", () => {
  assert.equal(key("~/p/"), key("~/p"));
  assert.notEqual(key("~/p"), key("~/p", "devbox"));
  assert.equal(folderKey({ sub: ["zsh"], host: null }), null);
  const h = folderHues([key("~/a"), key("~/a"), key("~/b")]);
  assert.equal(h.size, 2);
});

test("folders not inside one another share the circle evenly", () => {
  const h = folderHues([key("~/a"), key("~/b"), key("~/c"), key("/srv/d")]);
  const all = [...h.values()].sort((x, y) => x - y);
  for (let i = 0; i < all.length; i++) assert.ok(Math.abs(gap(all[i], all[(i + 1) % all.length]) - 90) < 1e-9, String(all));
});

test("~ and / are nobody's parent", () => {
  const h = folderHues([key("~"), key("~/a"), key("/"), key("/srv")]);
  const all = [...h.values()].sort((x, y) => x - y);
  for (let i = 0; i < all.length; i++) assert.ok(Math.abs(gap(all[i], all[(i + 1) % all.length]) - 90) < 1e-9, String(all));
});

test("a folder inside another is near its hue, nearer the deeper it lies, and still its own", () => {
  const [a, b, kid, deep, kid2] = [key("~/a"), key("~/b"), key("~/a/x"), key("~/a/y/z/w"), key("~/a/v")];
  const h = folderHues([a, b, kid, deep, kid2]);
  assert.equal(new Set(h.values()).size, 5);
  assert.ok(gap(h.get(a), h.get(kid)) < gap(h.get(a), h.get(b)) / 2);
  assert.ok(gap(h.get(a), h.get(deep)) < gap(h.get(a), h.get(kid)));
  assert.ok(gap(h.get(kid), h.get(kid2)) > 0);
});

test("a host's folders are apart from this Mac's same paths", () => {
  const h = folderHues([key("~/a"), key("~/a/x"), key("~/a", "devbox")]);
  assert.ok(gap(h.get(key("~/a")), h.get(key("~/a", "devbox"))) >= 179);
});

test("AC-01 each host its own hue, from its name, the same whatever order the list gives", () => {
  const h = hostHues(["devbox", null, "buildbox", "devbox", "api"]);
  assert.deepEqual([...h.keys()].sort(), ["api", "buildbox", "devbox"]);
  assert.equal(new Set(h.values()).size, 3);
  assert.deepEqual(hostHues(["api", "devbox", "buildbox"]), h);
  for (const v of h.values()) assert.ok(HOST_HUES.includes(v));
});

test("AC-01 hosts take distinct hues until all are taken, none near the hues a row says other things in", () => {
  const names = Array.from({ length: HOST_HUES.length }, (_, i) => `host${i}`);
  assert.equal(new Set(hostHues(names).values()).size, HOST_HUES.length);
  assert.equal(hostHues([...names, "one more"]).size, HOST_HUES.length + 1);
  // this Mac's blue, danger, Claude Code's and a bookmark's orange, waiting
  for (const v of HOST_HUES) for (const meant of [255, 28, 56, 66, 75]) assert.ok(gap(v, meant) >= 30, `hue ${v} too near ${meant}`);
  for (let i = 0; i < HOST_HUES.length; i++) for (let j = 0; j < i; j++) assert.ok(gap(HOST_HUES[i], HOST_HUES[j]) >= 30, `hues ${HOST_HUES[i]}, ${HOST_HUES[j]} too near`);
  assert.equal(hostHues([]).size, 0);
});
