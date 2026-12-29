// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// What a card's foot says of its session's agent (terminum-kanban.md AC-136): its class, words and title;
// null: nothing to say (it works, or the task is done). Also the one reading of a session's row as at work, for
// the row's bar and the board's dot (terminum-agents.md AC-39).

/** A card's session from its live row in the session list: the fields terminumd's card gives it (tasks/api.rs
 *  `with_session`), so a live update drops none of them. */
export const liveSession = (it) => ({ key: it.id, state: it.state, agent: it.agent, why: it.why, background: !!it.background, review: !!it.review, closed: false });

/** Whether a session's row reads as at work (terminum-agents.md AC-39): its agent works (the row's bar and the
 *  board's dot pulse by it). Its turn over with work it started still running is done: a quiet mark, no pulse. */
export const atWork = (it) => it?.state === "working";

/** The card and task window share the queue's words (AC-169), ahead of any old session state. */
export function queuedWords(t) {
  const n = t.wait_position;
  const suffix = n % 100 >= 11 && n % 100 <= 13 ? "th" : ({ 1: "st", 2: "nd", 3: "rd" }[n % 10] ?? "th");
  return `queued for ${t.waits}${n ? `, ${n}${suffix}` : ""}`;
}

/** What a kept press of task `t` waits for, or null: other tasks (terminum-dispatcher.md AC-210), by their IDs, those
 *  of them nobody runs while Auto-Dispatch is off named as needing the human's RUN; or its agent's room, with its
 *  place in the queue (AC-169). */
export const waitWords = (t) => waitLine(t)?.words ?? null;

/** A kept press's words and why, for the card's line and hover; null with none. */
function waitLine(t) {
  if (!t.waits_for) return t.waits ? { words: queuedWords(t), why: "Run waits for that agent's room, then starts" } : null;
  const waits = `waits for ${t.waits_for.join(", ")}`, run = t.needs_run ?? [];
  if (!run.length) return { words: waits, why: "Dispatcher goes on with it in its conversation once they are DONE" };
  const one = run.length === 1, ids = run.join(", ");
  return { words: `${waits}; ${ids} ${one ? "needs" : "need"} your RUN`,
    why: `Project Auto-Dispatch is off and nothing runs or queues ${ids}: RUN ${one ? "it from its" : "them from their"} own card. Dispatcher goes on with ${t.id} in its conversation once they are DONE.` };
}

/** A human's answer kept for task `t`'s session, which could not take it at the press (terminum-dispatcher.md
 *  AC-285): its words and why, for the card's line, the window's status and hover; null with none. */
export const keptAnswer = (t) => t.answer_kept ? { words: "answer kept for its session",
  why: `Your answer waits: ${t.answer_kept}. terminum sends it once its session can take it, within 24 hours of your press; Cancel answer in its window takes it back.` } : null;

/** What a session in an agent's slot does now (terminum-dispatcher.md AC-138), by terminumd's slot `s` and its live
 *  row: quiet "idle" or "integration", otherwise "starting", "waits" or "working"; a slot terminumd holds busy (its
 *  task open) whose row is done, its background work running or not, is "idle" too: only the agent's work blinks. */
export function slotState(s, row) {
  if (s.integration && row?.state !== "waiting" && !atWork(row)) return "integration";
  if (s.idle && !atWork(row)) return "idle";
  if (["starting", "typed"].includes(s.state)) return "starting";
  if (s.state === "asking" || row?.state === "waiting") return row?.review ? "idle" : "waits";   // a design's review waits for no human (AC-251)
  return row?.state === "done" ? "idle" : "working";
}

/** The card's state line for task `t`, as {cls, words, why}, or null. */
export function cardState(t) {
  const s = t.session;
  const line = (cls, words, why) => ({ cls, words, why });
  const wait = waitLine(t) ?? keptAnswer(t);
  if (wait) return line("waiting", wait.words, wait.why);
  if (!s && !t.run) return null;
  const open = t.status === "IN PROGRESS";
  if (t.run === "no_result") return line("stopped", "DONE, no result");
  if (t.run) return line("waiting", t.run === "asking" ? "answer in its window" : "starting");
  if (s.closed) return line("closed", "session closed");
  if (s.state === "failed") return line("failed", `failed: ${(s.why || "an error").replaceAll("_", " ")}`);
  if (s.state === "waiting" && s.review) return line("stopped", "stopped at a question", "A design's review asks no human: Dispatcher ends it soon, and the reviewer looks once more.");
  if (s.state === "waiting") return line("waiting", "waits for you", s.why);
  if (s.state === "working" || !open) return null;
  // its turn ended while a shell or monitor it started still runs (its checks, a landing): the agent goes on
  // when that ends; one that never ends (a dev server) leaves it so
  if (s.agent && s.background) return line("background", "background work runs",
    "Its turn ended while work it started runs in the background; the agent goes on when that ends");
  return line("stopped", s.agent ? "stopped, task open" : "no agent");
}
