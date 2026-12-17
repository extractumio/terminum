// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// terminum-dispatcher.md AC-304 (and AC-168's names and levels): whose limits a project has.
import assert from "node:assert/strict";
import { test } from "node:test";
import { label, level, limitsOf } from "../static/limits.js";

const H = 3600;

test("AC-168: a window's name by its length, its level by its use", () => {
  assert.deepEqual([300, 10080, 1440, 43200, 44640, 20160].map(label), ["5h", "week", "1d", "month", "month", "14d"]);
  assert.deepEqual([0, 39, 40, 90, 91].map(level), ["low", "low", "mid", "mid", "high"]);
});

test("AC-304: the project's agents' kinds on their machines, each once; none in view: this machine's", () => {
  const reading = (used) => ({ at: 5, via: "usage", windows: [{ minutes: 300, used, resets_at: null }] });
  const readings = { claude: reading(10), codex: { failed: { at: 1, why: "no" } }, hosts: { "devbox.example": { claude: reading(70) } } };
  const agents = [{ id: "a", project: "p", kind: "claude", host: null }, { id: "b", project: "p", kind: "claude", host: null },
    { id: "c", project: "p", kind: "codex", host: null }, { id: "d", project: "q", kind: "claude", host: "devbox.example", week_limit: 2, spent: { week: 1_000_000, month: 3_000_000 } }];
  const p = limitsOf({ id: "p" }, agents, readings);
  assert.deepEqual(p.subs.map((s) => [s.host, s.kind, s.reading.windows?.[0].used]), [["", "claude", 10], ["", "codex", undefined]], "Codex's command failed: it says so");
  assert.deepEqual(limitsOf({ id: "p" }, agents, { claude: { no_limits: { at: 3 } } }).subs.map((s) => s.kind), ["claude"], "no limits is said; Codex, not asked yet, has no part");
  assert.deepEqual(p.own, []);
  const q = limitsOf({ id: "q" }, agents, readings);
  assert.deepEqual(q.subs.map((s) => [s.host, s.kind, s.reading.windows[0].used]), [["devbox.example", "claude", 70]]);
  assert.deepEqual(q.own.map((o) => [o.agent.id, o.bars]), [["d", [{ label: "week", used: 50 }]]]);
  assert.deepEqual(limitsOf(null, agents, readings).subs.map((s) => [s.host, s.kind]), [["", "claude"], ["", "codex"]]);
  assert.deepEqual(limitsOf(null, agents, {}), { subs: [], own: [] });
});
