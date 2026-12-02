// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// A task its agent asked on, answered from its window (terminum-dispatcher.md AC-285): Answer, Continue with
// Recommended, its recorded options (terminum-supervisor.md AC-230) and Archive, whoever started its session and
// whether it lives. terminumd decides where an answer goes:
// typed into a live session the human opened, else on as RUN, its window opening only for what is left to choose.
import { askConfirm } from "./dialogs.js";
import { api, button, sayRefused } from "./kanbanutil.js";

const ARCHIVE = (id) => `Archive ${id}? It fails as not wanted and leaves the board; tasks blocked by it ask a human.`;

/** The decisions a recorded question offers keys for, one per numbered question: each its options and recommended
 *  one; none for a question answered in words (AC-230). */
export const decisionsOf = (question) => question?.decisions ?? (question?.options ? [question] : []);

/** A task's picks on its question of several, by task: kept while the page lives, so the window's redraws keep them;
 *  another question of the task starts with none. */
const picking = new Map();

/** The keys of `t` waiting on the question `t.asked`, for its comment field `n`: Archive and Continue with
 *  Recommended to stand at the left; `choose(option)` goes on with one of its options, on a question of one; on one
 *  of several `pick(i, option)` picks (or, picked, drops) question i's option, `picks()` says them, and `send(picks)`
 *  goes on with a pick for each; `bind(run)` makes the window's Run key, labelled Answer, answer; `wait(run, waiting)`
 *  sets the keys off while the field is empty or the window busy. `act(n, work)` holds the window while work runs
 *  (kanbanwin.js commentAction); `runs`: RUN's window; the window closes once the answer went or waits. */
export function answerKeys(t, n, { act, runs, tryClose, refresh }) {
  const question = t.asked;
  const decisions = decisionsOf(t.history.find((e) => e.id === question)?.question);
  if (picking.get(t.id)?.question !== question) picking.set(t.id, { question, picks: [] });
  const picks = () => picking.get(t.id).picks;

  /** One press: Archive asks first; Answer and Archive send what is written, Recommended and options leave it in
   *  the field. `chosen`: `{option}` on a question of one, `{options}` on one of several. */
  const press = (choice, chosen = {}) => act(n, async (current) => {
    if (choice === "archive" && !await askConfirm(ARCHIVE(t.id), "Archive")) return;
    const sends = choice === "answer" || choice === "archive", files = sends ? n.dropped() : [], answer = { choice, question, ...chosen };
    try {
      const got = await api(`/api/tasks/${t.id}/answer`, { method: "POST", body: { ...answer, text: sends ? n.area.value : "", files } });
      if (got.run && await runs.open([t], { words: got.comment, files, current, prefer: t.runs_on, atOnce: true, answer }) !== true) return;
    } catch (e) {
      await sayRefused(e, n.prune);
      return refresh();
    }
    picking.delete(t.id);
    if (sends) n.sent();
    if (current()) await tryClose();
  });

  const archive = button(null, "Archive", () => press("archive"));
  archive.title = "Not wanted: it fails and leaves the board, with what is written here as your comment";
  // with some questions picked, the others take their recommended options
  const recommended = button(null, "Continue with Recommended", () => decisions.length > 1 && picks().some(Boolean)
    ? press("option", { options: decisions.map((d, i) => picks()[i] ?? d.recommended) })
    : press("recommended"));
  recommended.title = "Go on with the answers the agent recommends, for each question not picked; what is written here stays unsent";
  return {
    archive, recommended, picks,
    choose: (option) => press("option", { option }),
    pick(i, option) {
      const now = picks();
      now[i] = now[i] === option ? undefined : option;
    },
    send: (options) => press("option", { options }),
    bind(run) {
      run.title = "Send your answer to its agent; the window closes";
      run.onclick = () => press("answer");
    },
    wait(run, waiting) {
      run.disabled = waiting || !n.area.value.trim();
      recommended.disabled = waiting;
    },
  };
}
