// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// A task's comments and history in its window (terminum-kanban.md AC-107, AC-108, AC-149), read as a conversation:
// a comment a card with a bar at its left in the color of its kind (a human's, an agent's, Dispatcher's, an agent's
// questions), a line of history muted between them. What the task waits for the human to react to (its
// agent's questions, its result, why it failed as terminumd says it: AC-296) is set apart to stand first, the rest
// then newest first; with nothing to react to, all of it reads oldest first. Lines that say the same over and over
// fold into one, as terminumd marks them (tasks/folds.rs).
import { el, iconButton, plural } from "./listparts.js";
import { api, button, renderInto, row, say, shortStamp, timeOf } from "./kanbanutil.js";
import { expandable } from "./expand.js";
import { decisionsOf, keepReminder } from "./kanbananswer.js";

const OPENS = "\n\n```\n", CLOSES = "\n```";   // round a screen quoted in a line of history
// what became of a comment's notice to its task's session, as terminumd marks it (terminum-dispatcher.md AC-209)
const TOLD = { told: "told the session", waiting: "waiting to tell the session", not: "not told the session" };

const FOLD_FROM = 3;   // a turn's two ends (its background work, then its stop) read as they are

/** `events` in runs: turn ends in a row one run, any other event a run of its own. */
function runsOf(events) {
  const runs = [];
  for (const e of events) {
    if (e.turn_end && runs.at(-1)?.[0].turn_end) runs.at(-1).push(e);
    else runs.push([e]);
  }
  return runs;
}

/** A field for Markdown. */
export function editor(text, label) {
  const area = el("textarea", "field");
  area.value = area.defaultValue = text;
  if (label) area.setAttribute("aria-label", label);
  return area;
}

/** The comment `t` waits for its human to react to, with its heading: the questions it waits with, a finished task's
 *  result (its agent's last comment); none: null. */
function reactsTo(t, asked) {
  const last = (heading, fits) => {
    const e = t.history.findLast((h) => h.kind === "comment" && fits(h));
    return e ? { e, heading } : null;
  };
  if (asked?.check) return last("Check when ready", (e) => e.id === t.asked);
  if (t.failure?.remind) return last("Question", (e) => e.id === t.failure.remind);
  if (t.status === "WAIT FOR HUMAN") return last("Asks you", (e) => t.active_question ? e.id === t.active_question : e.questions);
  if (t.status === "DONE") return last("Result", (e) => e.author_kind === "agent");
  return null;
}

/** Whether a failed task can be run again, as terminumd judged its cause: the label's words and its status box. */
const RECOVERY = new Map([[true, ["Recoverable", "st-wait-for-human"]], [false, ["Not recoverable", "st-failed"]], [null, ["Cause unknown", ""]]]);

/** Why a task failed (terminum-kanban.md AC-296), all of it terminumd's: who failed it and when, the reason, whether it
 *  can be run again and what to do; a card in the danger color. For a session that did not start, also what was run:
 *  its agent, whose name opens its window by `openAgent(id)` while the pool has it, and the command line. */
function failureRow(f, openAgent) {
  const li = el("li", "ev ev-comment ev-failure"), head = el("div", "evhead");
  if (f.by) head.append(el("strong", null, f.by), timeOf(f.at, shortStamp(f.at)));
  const said = el("div", "markdown"), way = el("div", "evrecover"), [label, box] = RECOVERY.get(f.recoverable ?? null);
  renderInto(said, f.why);
  way.append(el("span", `stbox word ${box}`, label), el("p", null, f.recover));
  li.append(head, said);
  if (f.start) {
    const ran = el("p", "evstart markdown"), { agent, agent_id: id, command } = f.start;
    const who = id ? Object.assign(button("linklike", agent, () => openAgent(id)), { title: "Open its window" }) : agent;
    ran.append(who, " ran ", el("code", null, command));
    li.append(ran);
  }
  li.append(way);
  return li;
}

/** `refresh(ended)` reads the task again, `ended` the part whose editor closed; `confirmed(question, yes, run)`
 *  asks, then runs; `asked`: the waiting question's keys (kanbananswer.js answerKeys), its options' keys going with
 *  them; `unfolded`: the IDs of the folds opened, kept by the window over its redraws. Answers `lead`: the part that stands first, or null (always with `leads` off: all of it reads in order); and
 *  `rest`: the conversation, without what leads. */
export function activity(t, { refresh, confirmed, asked, unfolded, openAgent, leads = true }) {
  // what each question's recorded choice picked, one option for each of its decisions
  const choices = new Map(t.history.filter((e) => e.choice).map((e) => [e.choice.question, e.choice.options ?? [e.choice.option]]));
  const questions = new Map(t.history.filter((e) => e.question).map((e) => [e.id, decisionsOf(e.question)]));
  const labelOf = (question, i, option) => questions.get(question)?.[i]?.options.find((o) => o.id === option)?.label ?? option;
  const selected = (question) => {
    const picked = choices.get(question);
    return picked.length > 1 ? `Selected options: ${picked.map((o, i) => `${i + 1}. ${labelOf(question, i, o)}`).join("; ")}`
      : `Selected option: ${labelOf(question, 0, picked[0])}`;
  };

  /** One question's options as keys; `pressed(id)` presses one. `picked`, its pick, is primary, else, with no
   *  `number` (the only question), the recommended one is; `held`: a choice recorded while it still waits (an answer
   *  that did not go), whose pick is the only key on, as terminumd refuses another. */
  function keysOf({ options, recommended }, picked, { held, pressed, number }) {
    const first = picked ?? (number ? null : recommended);
    const keys = row(number ? el("span", "question-number", number) : null, ...options.map(({ id, label }) => {
      const key = button(id === first ? "primary" : null, "", () => pressed(id));
      key.disabled = held && id !== picked;
      if (number) key.setAttribute("aria-pressed", String(id === picked));
      const marks = [id === recommended && "Recommended", id === picked && "Chosen"].filter(Boolean);
      key.append(el("span", null, marks.length ? `${label} (${marks.join(", ")})` : label));
      return key;
    }));
    keys.classList.add("question-choices");
    return keys;
  }

  /** Its options' keys (terminum-dispatcher.md AC-285): with one question a press goes on at once; with several a
   *  press picks that question's option, a line says how many are picked, and Send choices goes on once each is. */
  function optionKeys(e) {
    const decisions = decisionsOf(e.question), held = choices.get(e.id);
    if (decisions.length === 1) return keysOf(decisions[0], held?.[0], { held: Boolean(held), pressed: asked.choose });
    const box = el("div", "question-several");
    const draw = () => {
      const picks = held ?? asked.picks(), done = decisions.filter((_, i) => picks[i]).length;
      // a recorded choice is sent as it stands: its keys pick nothing
      const rows = decisions.map((d, i) => keysOf(d, picks[i], { held: Boolean(held), number: `${i + 1}.`, pressed: (id) => {
        if (held) return;
        asked.pick(i, id);
        draw();
      } }));
      const send = button("primary", "Send choices", () => asked.send([...picks]));
      send.disabled = done < decisions.length;
      send.title = "Send a choice for each question to its agent; the window closes";
      const tally = row(el("span", "question-tally", `${done} of ${decisions.length} questions answered`), send);
      tally.classList.add("question-choices");
      box.replaceChildren(...rows, tally);
    };
    draw();
    return box;
  }

  /** A human's own comment changes or goes (AC-108): small keys on its head's line. */
  function commentActions(e, said) {
    const route = `/api/tasks/${t.id}/comments/${e.id}`;
    const edit = e.choice ? null : iconButton("icon", "pencil", "Edit", "Edit this comment", () => {
      const area = editor(e.text ?? "");
      const save = button("primary", "Save", async () => {
        try {
          await api(route, { method: "PATCH", body: { text: area.value } });
          refresh(said);
        } catch (err) { say(err.message); }
      });
      said.replaceChildren(expandable(area), row(button(null, "Cancel", () => refresh(said)), save));
      area.focus();
    });
    const del = iconButton("icon", "x", "Delete", "Delete this comment", () => confirmed("Delete this comment?", "Delete", () => api(route, { method: "DELETE" })));
    const keys = el("span", "evacts");
    if (edit) keys.append(edit);
    keys.append(del);
    return keys;
  }

  function eventRow(e) {
    const li = el("li", `ev ev-${e.kind} by-${e.author_kind}${e.questions ? " ev-questions" : ""}`);
    const head = el("div", "evhead"), at = timeOf(e.at, shortStamp(e.at));
    // a line of history says who did it in its own words ("alex made it"): its time alone before it
    const who = el("strong", null, e.author_name);
    if (e.kind === "comment") head.append(who, at);
    else head.append(at, ...((e.text ?? "").startsWith(e.author_name) ? [] : [who]));
    // an agent's questions for the human: answered in a comment, then Run (terminum-dispatcher.md AC-157)
    if (e.questions) head.append(el("span", "evasks", e.question?.closes ? "no deadline" : "asks you"));
    if (e.edited_at) head.append(el("span", "evedited", `edited ${shortStamp(e.edited_at)}`));
    if (e.kind === "comment" && TOLD[e.told]) head.append(el("span", `evtold ${e.told}`, TOLD[e.told]));
    li.append(head);
    if (e.kind === "comment") {
      const said = el("div", "markdown");
      if (e.choice) said.textContent = selected(e.choice.question);
      else renderInto(said, e.text ?? "", { comment: true });
      li.append(said);
      if (asked && e.id === t.active_question && decisionsOf(e.question).length) li.append(optionKeys(e));
      if (e.author_kind === "human") head.append(commentActions(e, said));
    } else if (e.kind === "deleted") {
      li.append(el("em", null, "Comment deleted"));
    } else {
      // its words, and the screen Dispatcher quotes after them between ``` lines (dispatcher/start.rs), as it stood
      const text = e.text ?? "", open = text.indexOf(OPENS), end = text.length - CLOSES.length;
      const quoted = open >= 0 && text.endsWith(CLOSES) && end >= open + OPENS.length;
      const words = el("span", "evtext", quoted ? text.slice(0, open) : text);
      if (e.more && !unfolded.has(e.id)) {
        words.replaceChildren(`${e.brief} `, button("linklike", `and ${e.more} more`, () => {
          unfolded.add(e.id);
          words.textContent = text;
          words.tabIndex = -1;
          words.focus({ preventScroll: true });          // the key pressed is gone: the keys stay in its line
        }));
      }
      li.append(words);
      if (quoted) {
        li.append(expandable(el("pre", "evscreen", text.slice(open + OPENS.length, end))));   // scrolled by the keys too (expand.js)
      }
    }
    return li;
  }

  /** A run of turn ends as one line: from when to when, how many lines (the same end twice in a row is kept once, so
   *  no count of turns); a press shows them under it. Known by its oldest line: a run grows at its other end. */
  function foldRow(run) {
    const { id, at } = run[0], last = run.at(-1).at;
    const li = el("li", "ev ev-fold"), head = el("div", "evhead"), lines = el("ol", "history");
    head.append(timeOf(at, shortStamp(at)), "–", timeOf(last, shortStamp(last)));
    const show = (open) => {
      unfolded[open ? "add" : "delete"](id);
      key.setAttribute("aria-expanded", String(open));
      lines.replaceChildren(...(open ? inOrder(run.map(eventRow)) : []));
    };
    const key = button("linklike", `The agent's turns ended with this task open: ${run.length} lines`, () => show(!unfolded.has(id)));
    key.dataset.fold = id;
    show(unfolded.has(id));
    li.append(head, key, lines);
    return li;
  }

  function part(cls, heading, rows) {
    const wrap = el("section", `tasksec ${cls}`), head = el("div", "sechead"), list = el("ol", "history");
    head.append(el("h3", null, heading));
    list.append(...rows);
    wrap.append(head, list);
    return wrap;
  }

  // a failed task leads with why it failed, whatever was said last; all of its history reads under it
  const failed = leads ? t.failure : null, first = leads ? reactsTo(t, asked) : null, lead = failed || first;
  const comments = t.history.filter((e) => e.kind === "comment" && e !== first?.e).length, inOrder = (rows) => lead ? rows.reverse() : rows;
  // the number says what it counts, and none stands for no comment: more than comments reads under it
  const heading = [lead ? "Earlier" : "Conversation", comments && plural(comments, "comment"), lead && "newest first"].filter(Boolean).join(" · ");
  // what leads parts the runs round it all the same: it stood between them
  const runs = runsOf(t.history).filter(([e]) => e !== first?.e);
  const rows = inOrder(runs.flatMap((run) => run.length >= FOLD_FROM ? [foldRow(run)] : run.map(eventRow)));
  const top = failed ? [failureRow(failed, openAgent)] : [];
  if (first) {
    const question = eventRow(first.e);
    if (failed?.remind) question.append(keepReminder(t, confirmed));
    top.push(question);
  }
  return {
    lead: lead ? part("leads", failed ? "Why it failed" : first.heading, top) : null,
    rest: part("activity", heading, rows),
  };
}
