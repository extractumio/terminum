// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// A task its agent asked on, answered from its window (terminum-dispatcher.md AC-285): Answer, Continue with
// Recommended, its recorded options (terminum-supervisor.md AC-230), Accept and close on a finished result it asks to
// check, and Close (not wanted), whoever started its session and whether it lives. terminumd decides where an answer
// goes: typed into a live session the human opened, kept for it while it cannot take it (Cancel answer takes it
// back), else on as RUN, its window opening only for what is left to choose.
import { askConfirm } from "./dialogs.js";
import { api, button, say, sayRefused } from "./kanbanutil.js";

/** The presses that ask first, and send what is written as Answer does: their question and confirming key. */
const CONFIRM = {
  archive: { words: (id) => `Close ${id}? It fails as not wanted and leaves the board; tasks blocked by it ask a human.`, key: "Close" },
  accept: { words: (id) => `Accept the result of ${id} and close it? It moves to DONE as if its agent finished it; no agent runs.`, key: "Accept and close" },
};

/** A task's Close key: named Close task to a screen reader, as the window's ✕ is Close. */
export function closeKey(press) {
  const key = button(null, "Close", press);
  key.setAttribute("aria-label", "Close task");
  return key;
}

/** The decisions a recorded question offers keys for, one per numbered question: each its options and recommended
 *  one; none for a question answered in words (AC-230). */
export const decisionsOf = (question) => question?.decisions ?? (question?.options ? [question] : []);

/** A task's picks on its question of several, by task: kept while the page lives, so the window's redraws keep them;
 *  another question of the task starts with none. */
const picking = new Map();

/** A timed-out question can be a reminder if the human says only a check remains. The draft stays in place. */
export function keepReminder(t, confirmed) {
  return button(null, "Keep as reminder", () => confirmed(
    `Only a manual check left on ${t.id}? Keep it in WAIT FOR HUMAN without a deadline. No agent runs.`, "Keep as reminder", async () => {
      await api(`/api/tasks/${t.id}/answer`, { method: "POST", body: { choice: "remind", question: t.failure.remind } });
    }));
}

/** The keys of a question. A check has just one way to finish, even with no comment.
 *  An ordinary question takes an answer, the recommended answers or recorded choices. */
export function answerKeys(t, n, { act, runs, tryClose, refresh }) {
  const question = t.asked;
  const recorded = t.history.find((e) => e.id === question)?.question;
  const decisions = decisionsOf(recorded);
  if (picking.get(t.id)?.question !== question) picking.set(t.id, { question, picks: [] });
  const picks = () => picking.get(t.id).picks;

  /** One press: Close and Accept and close ask first, and send what is written as Answer does; Recommended and
   *  options leave it in the field. `chosen`: `{option}` on a question of one, `{options}` on one of several. */
  const press = (choice, chosen = {}) => act(n, async (current) => {
    const asks = CONFIRM[choice];
    if (asks && !await askConfirm(asks.words(t.id), asks.key)) return;
    const sends = choice === "answer" || Boolean(asks), files = sends ? n.dropped() : [], answer = { choice, question, ...chosen };
    try {
      const got = await api(`/api/tasks/${t.id}/answer`, { method: "POST", body: { ...answer, text: sends ? n.area.value : "", files } });
      if (got.run && await runs.open([t], { words: got.comment, files, current, prefer: t.runs_on, atOnce: true, answer }) !== true) return;
      if (got.kept) say(`Answer kept for its session: ${got.why}. It goes in once the session can take it.`);
    } catch (e) {
      await sayRefused(e, n.prune);
      return refresh();
    }
    picking.delete(t.id);
    if (sends) n.sent();
    if (current()) await tryClose();
  });

  const archive = closeKey(() => press("archive"));
  archive.title = "Not wanted: it fails and leaves the board, with what is written here as your comment";
  const check = recorded?.closes;
  if (check) {
    archive.textContent = "Not needed";
    archive.removeAttribute("aria-label");
  }
  const send = (options) => press("option", { options });
  // with some questions picked, the others take their recommended options
  const recommended = button(null, "Continue with Recommended", () => decisions.length > 1 && picks().some(Boolean)
    ? send(decisions.map((d, i) => picks()[i] ?? d.recommended))
    : press("recommended"));
  recommended.title = "Go on with the answers the agent recommends, for each question not picked; what is written here stays unsent";
  // its answer waits for its session: taken back, its text and files return to the field, nothing stays on the task
  const kept = Boolean(t.answer_kept), cancel = kept ? button(null, "Cancel answer", () => act(n, async () => {
    try {
      const got = await api(`/api/tasks/${t.id}/answer`, { method: "DELETE" });
      n.back(got.text, got.files);
    } catch (e) { say(e.message); }
    return refresh();
  })) : null;
  if (cancel) cancel.title = `Your answer waits for its session (${t.answer_kept}): take it back, nothing is sent`;
  const waitsFirst = "An answer is already kept for its session: cancel it first";
  return {
    archive, check, lead: check ? null : recommended, cancel, picks, send,
    label: check ? "Accept and close" : "Answer",
    choose: (option) => press("option", { option }),
    pick(i, option) {
      const now = picks();
      now[i] = now[i] === option ? undefined : option;
    },
    bind(run) {
      if (check) {
        run.title = "Mark DONE with your optional comment. No agent runs.";
        run.onclick = () => press("accept");
        return;
      }
      run.title = kept ? waitsFirst : "Send your answer to its agent; the window closes";
      if (kept) recommended.title = waitsFirst;
      run.onclick = () => press("answer");
    },
    wait(run, waiting) {
      run.disabled = waiting || (!check && (kept || !n.area.value.trim()));
      recommended.disabled = waiting || kept;
      if (cancel) cancel.disabled = waiting;
    },
  };
}
