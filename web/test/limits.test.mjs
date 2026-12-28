// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// terminum-dispatcher.md AC-304 (and AC-168's names and levels): whose limits a project has.
import assert from "node:assert/strict";
import { test } from "node:test";
import { label, level, limitsOf as limitsAt, old } from "../static/limits.js";

const H = 3600;
/** Just after the readings below (at 5): none is old. */
const limitsOf = (project, agents, readings, session = null) => limitsAt(project, agents, readings, session, 5 + H);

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

test("AC-304: the shown session's machine: its kinds read there, its own agent's even unread, with its project's machines", () => {
  const reading = (used) => ({ at: 5, via: "session", windows: [{ minutes: 300, used, resets_at: null }] });
  const readings = { claude: reading(10), codex: reading(20), hosts: { "devbox.example": { codex: reading(70) } } };
  const agents = [{ id: "a", project: "p", kind: "claude", host: null, week_limit: 2, spent: { week: 1_000_000 } }];
  const at = (host, agent = null) => ({ host, agent });
  const subs = (r) => r.subs.map((s) => [s.host, s.kind, s.reading.windows?.[0].used]);
  assert.deepEqual(subs(limitsOf(null, agents, readings, at("devbox.example", "codex"))), [["devbox.example", "codex", 70]], "a host's session in no project: that host's, not this machine's");
  assert.deepEqual(subs(limitsOf(null, agents, readings, at("devbox.example", "claude"))), [["devbox.example", "claude", undefined], ["devbox.example", "codex", 70]],
    "its own agent not read there: a part with no reading, never a made-up 0%");
  assert.deepEqual(limitsOf(null, agents, readings, at("devbox.example", "claude")).subs[0].reading, {});
  assert.deepEqual(subs(limitsOf(null, agents, readings, at("box2.example"))), [], "a shell on a host nothing was read on: nothing");
  const p = limitsOf({ id: "p" }, agents, readings, at("devbox.example", "codex"));
  assert.deepEqual(subs(p), [["", "claude", 10], ["devbox.example", "codex", 70]], "a host's session in a project whose agents start here: both machines");
  assert.deepEqual(p.own.map((o) => o.agent.id), ["a"], "its project's agents' own limits stay");
  assert.deepEqual(subs(limitsOf({ id: "p" }, agents, readings, at(""))), [["", "claude", 10], ["", "codex", 20]], "a session here: this machine's kinds, its project's among them");
  assert.deepEqual(subs(limitsOf(null, agents, readings, at(""))), subs(limitsOf(null, agents, readings)), "a session here in no project: as none shown");
  assert.deepEqual(subs(limitsOf({ id: "p" }, agents, readings)), [["", "claude", 10]], "no session shown (the board): the project's alone");
});

test("AC-304: an old reading of a kind asked no more on that machine has no part", () => {
  const reading = (at, more = {}) => ({ at, via: "session", windows: [{ minutes: 10080, used: 100, resets_at: null }], ...more });
  const readings = { hosts: { "devbox.example": { codex: reading(5, { asked: false }), claude: reading(5) } } };
  const at = (host, agent) => ({ host, agent }), late = 5 + 2 * H + 1, kinds = (r) => r.subs.map((s) => [s.host, s.kind]);
  assert.deepEqual([old(reading(5), 5 + 2 * H), old(reading(5), late), old({}, late), old({ failed: { at: 1, why: "no" } }, late)], [false, true, false, false], "over two hours; never read is not old");
  assert.deepEqual(kinds(limitsAt(null, [], readings, at("devbox.example", "claude"), 5 + 2 * H)), [["devbox.example", "claude"], ["devbox.example", "codex"]], "within two hours: every kind read there");
  assert.deepEqual(kinds(limitsAt(null, [], readings, at("devbox.example", "claude"), late)), [["devbox.example", "claude"]], "old and asked no more: no part; old and still asked: faded");
  const failing = { hosts: { "devbox.example": { codex: reading(5, { failed: { at: late - 60, why: "not signed in" } }) } } };
  assert.deepEqual(kinds(limitsAt(null, [], failing, at("devbox.example", "claude"), late)), [["devbox.example", "claude"], ["devbox.example", "codex"]], "a kind still asked whose command fails keeps its part and its failure, however old its reading");
  assert.deepEqual(kinds(limitsAt(null, [], { hosts: { "devbox.example": { codex: { asked: false } } } }, at("devbox.example", "claude"), late)), [["devbox.example", "claude"]], "asked no more and never read: nothing of it");
});
