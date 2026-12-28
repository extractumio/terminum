// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// boardkit.mjs's cardInSight against a stand-in of a page that shows one column at a time (terminum-kanban.md AC-105).
import assert from "node:assert/strict";
import { test } from "node:test";
import { cardInSight } from "./boardkit.mjs";

/** A board whose card stands in `at`; `moves`: where the page draws it once its column was read. */
function board(at, moves) {
  let tab = "TODO", reads = 0;
  return {
    clicks: [],
    async $eval() { const was = at; reads++; if (moves) { at = moves; moves = null; } return was === tab ? "" : was; },
    async click(sel) { tab = /data-status="([^"]+)"/.exec(sel)[1]; this.clicks.push(tab); },
    async waitForSelector(sel, { state, timeout }) {
      if (state === "attached" || at === tab) return;
      await new Promise((r) => setTimeout(r, Math.min(timeout, 20)));
      throw new Error(`Timeout ${timeout}ms exceeded`);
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

test("a card never in sight: the wait's own error, once the time is over", async () => {
  const b = board("DONE");
  b.click = async () => {};
  await assert.rejects(cardInSight(b, "API-1", 50), /Timeout/);
});
