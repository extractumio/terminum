// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// What a card says of its session's agent (terminum-kanban.md AC-136); a row read as at work (terminum-agents.md AC-39).
import { test } from "node:test";
import assert from "node:assert/strict";
import { atWork, cardState, liveSession, slotState } from "../static/cardstate.js";

const task = (session, more = {}) => ({ status: "IN PROGRESS", session: { key: "k", closed: false, agent: "claude", ...session }, ...more });

test("AC-169 the agent queue precedes old human-wait and closed-session states, with English ordinal places", () => {
  for (const [place, words] of [[1, "1st"], [2, "2nd"], [3, "3rd"], [11, "11th"], [12, "12th"], [13, "13th"], [21, "21st"], [112, "112th"]]) {
    for (const session of [{ closed: true }, { state: "waiting" }]) {
      assert.equal(cardState(task(session, { status: "WAIT FOR HUMAN", waits: "Codex", wait_position: place })).words, `queued for Codex, ${words}`);
    }
  }
});

test("AC-285 an answer kept for its session says so ahead of waits for you, with why it has not gone", () => {
  const shown = cardState(task({ state: "waiting" }, { status: "WAIT FOR HUMAN", answer_kept: "the agent is working" }));
  assert.equal(shown.cls, "waiting");
  assert.equal(shown.words, "answer kept for its session");
  assert.match(shown.why, /^Your answer waits: the agent is working\. terminum sends it once its session can take it, within 24 hours/);
  assert.equal(cardState(task({ state: "waiting" }, { status: "WAIT FOR HUMAN" })).words, "waits for you");
});

test("AC-210 a task that waits for other tasks says their IDs, ahead of a closed session, with no queue place", () => {
  const shown = cardState(task({ closed: true }, { status: "TODO", waits_for: ["TERM-624"] }));
  assert.deepEqual(shown, { cls: "waiting", words: "waits for TERM-624", why: "Dispatcher goes on with it in its conversation once they are DONE" });
  assert.equal(cardState(task(null, { status: "TODO", waits_for: ["API-9", "API-10"] })).words, "waits for API-9, API-10");
});

test("AC-210 with Auto-Dispatch off, a prerequisite nobody runs is named as needing the human's RUN", () => {
  const shown = cardState(task(null, { id: "API-12", status: "TODO", waits_for: ["API-9", "API-10"], needs_run: ["API-9"] }));
  assert.deepEqual(shown, { cls: "waiting", words: "waits for API-9, API-10; API-9 needs your RUN",
    why: "Project Auto-Dispatch is off and nothing runs or queues API-9: RUN it from its own card. Dispatcher goes on with API-12 in its conversation once they are DONE." });
  const both = cardState(task(null, { id: "API-12", status: "TODO", waits_for: ["API-9", "API-10"], needs_run: ["API-9", "API-10"] }));
  assert.equal(both.words, "waits for API-9, API-10; API-9, API-10 need your RUN");
  assert.match(both.why, /RUN them from their own card/);
  assert.equal(cardState(task(null, { status: "TODO", waits_for: ["API-9"], needs_run: [] })).words, "waits for API-9", "an empty list says nothing more");
});

test("AC-251 a design's review that stopped at a question waits for no human, on its card and in its agent's slot", () => {
  const row = { id: "k", state: "waiting", agent: "codex", why: "a permission", review: true };
  const said = cardState(task(liveSession(row)));
  assert.deepEqual([said.cls, said.words], ["stopped", "stopped at a question"]);
  assert.equal(slotState({ state: "working" }, row), "idle");
  assert.equal(slotState({ state: "asking" }, row), "idle");
  assert.equal(cardState(task(liveSession({ ...row, review: undefined }))).words, "waits for you");
});

test("AC-138 AC-169 integration sessions stay visible and keep actual activity honest", () => {
  const slot = { state: "working", integration: true };
  assert.equal(slotState(slot, null), "integration");
  assert.equal(slotState(slot, { state: "done" }), "integration");
  assert.equal(slotState(slot, { state: "working" }), "working", "its current turn may still finish");
  assert.equal(slotState(slot, { state: "done", background: true }), "integration", "background work alone is no work of the agent's");
  assert.equal(slotState(slot, { state: "waiting" }), "waits", "a permission question stays visible");
  assert.equal(slotState({ state: "typed", integration: false }, null), "starting", "startup still reserves room");
});

test("AC-136 a stopped agent with its task open says so", () => {
  assert.deepEqual(cardState(task({ state: "done" })), { cls: "stopped", words: "stopped, task open", why: undefined });
  assert.equal(cardState(task({ state: "done", agent: null })).words, "no agent");
});

test("AC-136 its turn over while its background work runs is no stop", () => {
  const st = cardState(task({ state: "done", background: true }));
  assert.equal(st.cls, "background");
  assert.equal(st.words, "background work runs");
  assert.match(st.why, /goes on when that ends/);
  // with no agent left, nothing of it can go on
  assert.equal(cardState(task({ state: "done", background: true, agent: null })).words, "no agent");
});

test("AC-136 working, a finished task, a wait and a failure", () => {
  assert.equal(cardState(task({ state: "working" })), null);
  assert.equal(cardState(task({ state: "done", background: true }, { status: "DONE" })), null);
  assert.equal(cardState(task({ state: "waiting", why: "a permission" })).words, "waits for you");
  assert.equal(cardState(task({ state: "failed", why: "rate_limit" })).words, "failed: rate limit");
  assert.equal(cardState({ status: "IN PROGRESS", session: { key: "k", closed: true } }).words, "session closed");
  assert.equal(cardState({ status: "TODO" }), null);
});

test("AC-136 a live update of the session list keeps its background mark", () => {
  const row = { id: "tmux:local:terminum:%2", state: "done", agent: "claude", why: null, background: true, title: "t" };
  assert.deepEqual(liveSession(row), { key: row.id, state: "done", agent: "claude", why: null, background: true, review: false, closed: false });
  assert.equal(cardState({ status: "IN PROGRESS", session: liveSession(row) }).words, "background work runs");
  assert.equal(liveSession({ ...row, background: undefined }).background, false);
});

test("AC-39 a row is at work while its agent works, not while work it started runs past its turn", () => {
  assert.equal(atWork({ state: "working" }), true);
  assert.equal(atWork({ state: "done", background: true }), false, "past the 10 minutes terminumd says done with the mark: no pulse");
  assert.equal(atWork({ state: "done" }), false, "the work ended, the agent stopped");
  assert.equal(atWork({ state: "waiting", background: true }), false);
  assert.equal(atWork({ state: "failed" }), false);
  assert.equal(atWork(null), false, "no row");
});

test("AC-39 the board's dot reads the row as the bar does: idle unless its agent works", () => {
  const slot = { idle: true, state: "working" };
  assert.equal(slotState(slot, { state: "done", background: true }), "idle", "its turn over, a shell of its still running: still");
  assert.equal(slotState(slot, { state: "working" }), "working");
  assert.equal(slotState(slot, { state: "done" }), "idle", "the work ended and the agent stopped: still");
  assert.equal(slotState(slot, null), "idle", "no row");
  assert.equal(slotState({ idle: false, state: "working" }, { state: "waiting" }), "waits");
  const open = { idle: false, state: "working" };   // its task open: terminumd holds the slot busy
  assert.equal(slotState(open, { state: "working" }), "working");
  assert.equal(slotState(open, { state: "done", background: true }), "idle", "its task open, a shell of its still running: still");
  assert.equal(slotState(open, { state: "done" }), "idle", "its task open, the agent stopped: still");
  assert.equal(slotState(open, null), "working", "no row yet: terminumd's word");
  assert.equal(slotState({ idle: false, state: "typed" }, null), "starting");
  // the card says the same at each step
  const card = (row) => cardState({ status: "IN PROGRESS", session: liveSession({ id: "k", agent: "claude", ...row }) });
  assert.equal(card({ state: "working" }), null);
  assert.equal(card({ state: "done", background: true }).words, "background work runs");
  assert.equal(card({ state: "done" }).words, "stopped, task open");
});
