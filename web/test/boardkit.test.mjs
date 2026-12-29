// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// boardkit.mjs's cardInSight against a stand-in of a page that shows one column at a time (terminum-kanban.md AC-105).
import assert from "node:assert/strict";
import { test } from "node:test";
import { cardInSight } from "./boardkit.mjs";

/** A board whose card stands in `at`; `moves`: where the page draws it once its column was read; `shut`: the page is closed. */
function board(at, moves, shut = false) {
  let tab = "TODO", reads = 0;
  return {
    clicks: [],
    async $eval() { const was = at; reads++; if (moves) { at = moves; moves = null; } return was === tab ? "" : was; },
    async click(sel) { tab = /data-status="([^"]+)"/.exec(sel)[1]; this.clicks.push(tab); },
    async waitForSelector(sel, { state, timeout }) {
      if (state === "attached" || at === tab) return;
      await new Promise((r) => setTimeout(r, Math.min(timeout, 20)));
      throw Object.assign(new Error(shut ? "Target page has been closed" : `Timeout ${timeout}ms exceeded`), { name: shut ? "Error" : "TimeoutError" });
    },
    reads: () => reads,
  };
}

test("a card in a column not shown: its tab is pressed once", async () => {
  const b = board("DONE");
  await cardInSight(b, "API-1", 5000);
  assert.deepEqual(b.clicks, ["DONE"]);
});

test("a card the page moves after its column was read: its new column is shown", async () => {
  const b = board("IN PROGRESS", "DONE");
  await cardInSight(b, "API-1", 5000);
  assert.deepEqual(b.clicks, ["IN PROGRESS", "DONE"]);
  assert.equal(b.reads(), 2);
});

test("a card never in sight: looked for again until the time is over, which the error says", async () => {
  const b = board("DONE");
  b.click = async () => {};
  await assert.rejects(cardInSight(b, "API-1", 500), /^TimeoutError: API-1's card not in sight in 500 ms: Timeout/);   // some 20 looks, so a stall leaves enough
  assert.ok(b.reads() > 2);
});

test("a closed page: its error at once, no look again", async () => {
  const b = board("DONE", null, true);
  b.click = async () => {};
  await assert.rejects(cardInSight(b, "API-1", 5000), /page has been closed/);
  assert.equal(b.reads(), 1);
});
