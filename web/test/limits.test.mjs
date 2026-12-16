// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// terminum-dispatcher.md AC-304 (and AC-168's names and levels): a window's pace and whose limits a project has.
import assert from "node:assert/strict";
import { test } from "node:test";
import { label, level, limitsOf, pace } from "../static/limits.js";

const H = 3600;

test("AC-168: a window's name by its length, its level by its use", () => {
  assert.deepEqual([300, 10080, 1440, 43200, 44640, 20160].map(label), ["5h", "week", "1d", "month", "month", "14d"]);
  assert.deepEqual([0, 39, 40, 90, 91].map(level), ["low", "low", "mid", "mid", "high"]);
});

test("AC-304: a window runs out before its reset at the pace it had, or lasts", () => {
  const start = 1_000_000, w = (used) => ({ minutes: 300, used, resets_at: start + 5 * H });
  // 60% in its first two hours: 30% an hour, the rest gone 80 minutes later, before the reset
  const fast = pace(w(60), start + 2 * H, start + 2 * H);
  assert.equal(fast.reset, false);
  assert.equal(fast.elapsed, 0.4);
  assert.equal(Math.round(fast.out - start), Math.round((2 + 40 / 30) * H));
  // 20% in two hours: 50% by the reset
  assert.equal(pace(w(20), start + 2 * H, start + 2 * H).out, null, "it lasts");
  // read a while ago: its place in the window is now's, its pace the reading's
  const later = pace(w(60), start + 2 * H, start + 3 * H);
  assert.equal(later.elapsed, 0.6);
  assert.equal(later.out, fast.out);
  assert.equal(pace(w(60), start + 2 * H, start + 4 * H).out, start + 4 * H, "a forecast already past: now");
  assert.equal(pace(w(100), start + H, start + 2 * H).out, start + 2 * H, "used up: out now");
});

test("AC-304: failure and edge: a reset window, no reset time, too early to say, nothing used", () => {
  const start = 1_000_000, w = { minutes: 300, used: 50, resets_at: start + 5 * H };
  assert.deepEqual(pace(w, start + H, start + 6 * H), { reset: true, elapsed: null, out: null });
  assert.deepEqual(pace({ ...w, resets_at: null }, start, start), { reset: false, elapsed: null, out: null });
  assert.equal(pace({ ...w, used: 9 }, start + 300, start + 300).out, null, "five minutes in: no pace yet");
  assert.equal(pace({ ...w, used: 0 }, start + 2 * H, start + 2 * H).out, null);
  const week = { minutes: 10080, used: 30, resets_at: start + 7 * 24 * H };
  assert.equal(pace(week, start + H, start + H).out, null, "a week's first hour: no pace yet");
  assert.ok(pace(week, start + 24 * H, start + 24 * H).out < week.resets_at, "30% in a day: out before the week ends");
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
