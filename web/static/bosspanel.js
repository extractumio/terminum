// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// The Boss panel at /boss/?project=<id> (terminum-boss.md AC-321), Decisions: the journal's rows by day, newest first,
// 100 at a time, by filter, each with the owner's remarks; and the seat's state, whatever it is. terminumd writes every
// row; the page reads them, and sends a remark. Above them the texts kept for sessions that cannot take them now, each
// with its Cancel (AC-322), and first the Boss's questions (bosscards.js, AC-326). A look's row says its tokens, an act's
// the look it was made in (AC-324) or that it was the owner's turn or Confirm (AC-333); one that answered in the owner's
// place its question and rule, with Wrong (AC-326). Beside them Measure (bossmeasure.js, AC-329).
import { exactly } from "./bossact.js";
import { forYou } from "./bosscards.js";
import { measure } from "./bossmeasure.js";
import { bossUrl } from "./bossmenu.js";
import { tokenWords } from "./kanbanspend.js";
import { alertLine, button, onSend, showError, stamp, timeOf } from "./kanbanutil.js";
import { el, part } from "./listparts.js";
import { $, api, dayLabel, dayOf, hmOf, loadMeta, readQuery, writeQuery } from "./msgpage.js";
import { boardUrl, taskUrl } from "./tasklink.js";

const KEYS = ["project", "tab", "show"];
const TABS = [["", "Decisions", "bossdecisions"], ["measure", "Measure", "bossmeasure"]];
const FILTERS = [["", "All"], ["acts", "Acts"], ["plan", "Looks on plan"], ["wakes", "Wakes"], ["seat", "The seat"]];
const NONE = { "": "No row yet: each act of the Boss and each event of its seat stands here.", acts: "No act yet.", plan: "No look answered “on plan” yet.", wakes: "No wake yet.", seat: "The seat has no event yet." };
const OUTCOMES = { done: "Done", refused: "Refused", partly: "Partly done", running: "Under way", unknown: "No end recorded" };
/** What became of an event that woke the Boss, or was to (AC-323). */
const WAKES = { done: "Given", refused: "Not given", waits: "Waits" };
const PAGE = 100;                                       // terminumd's (terminum-boss.md §9)

let state = readQuery(KEYS), shown = [], shownFor = null, loading = 0;
/** Remarks being written, by row: { text, error, busy }. A row's form is drawn from its own, so a list read anew
    meanwhile keeps the words, what was refused of them, and a save under way. */
const writing = new Map();
/** Remarks saved here: { row, id, text, at }. A list asked for before the save does not have them. */
const saved = [];
const url = () => `${bossUrl(state.project)}/journal`;

/** A tool's name as words: "add_comment" is "Add comment". */
const inWords = (what) => (what.charAt(0).toUpperCase() + what.slice(1)).replaceAll("_", " ");

function onWhom({ task, session }) {
  if (!task) return el("span", "bosswhom", session);
  const link = el("a", "bosswhom", task);
  link.href = taskUrl(task);
  return link;
}

/** Row `id` drawn anew where it stands, the focus kept in it. */
function redraw(id) {
  const old = document.querySelector(`.bossrow[data-row="${id}"]`), r = shown.find((x) => x.id === id);
  if (!old || !r) return;                               // another filter is shown
  const held = old.contains(document.activeElement), anew = row(r);
  old.replaceWith(anew);
  if (held) anew.querySelector(writing.has(id) ? "textarea" : "button").focus();
}

async function save(id) {
  const draft = writing.get(id), text = draft.text.trim();
  if (draft.busy) return;
  Object.assign(draft, text ? { busy: true, error: "" } : { error: "Write the remark first." });
  redraw(id);
  if (!text) return;
  try {
    saved.push({ row: id, ...await api(`${url()}/${id}/remarks`, { method: "POST", body: { text } }) });
    writing.delete(id);
    withSaved(shown);
  } catch (e) { Object.assign(draft, { busy: false, error: e.message }); }
  redraw(id);
}

/** `rows` with the remarks saved here that they were read without. */
function withSaved(rows) {
  for (const { row: id, ...m } of saved) {
    const r = rows.find((x) => x.id === id);
    if (r && !r.remarks.some((x) => x.id === m.id)) r.remarks.push(m);
  }
  return rows;
}

/** The form that adds a remark to row `id`, as its `draft` stands. */
function remarkForm(id, draft) {
  const input = Object.assign(el("textarea", "field"), { rows: 3, value: draft.text, readOnly: draft.busy });
  input.setAttribute("aria-label", "Your remark on this row");
  const error = alertLine(), close = () => { if (!draft.busy) { writing.delete(id); redraw(id); } };
  showError(error, draft.error);
  const keep = Object.assign(el("button", "textkey primary", "Save remark"), { type: "submit" }), drop = button("textkey", "Cancel", close);
  keep.disabled = drop.disabled = draft.busy;
  const form = part("form", "bossform", input, el("p", "msay", "It is kept with this row, and the Boss is told."), error, part("div", "mtools", keep, drop));
  input.addEventListener("input", () => { draft.text = input.value; });
  onSend(input, () => save(id));
  form.addEventListener("keydown", (e) => { if (e.key === "Escape") { e.stopPropagation(); close(); } });
  form.addEventListener("submit", (e) => { e.preventDefault(); save(id); });
  return form;
}

/** Rows whose Wrong was pressed and is asked about, each with terminumd's refusal, if any. */
const doubted = new Map();

/** What row `r` answered in the owner's place, by which rule, and how that was reversed, or Wrong to reverse it. */
function inYourPlace(r) {
  const { question, rule, reversed } = r.answer;
  const box = part("div", "bossanswer", el("p", "msay", "It answered in your place:"), el("p", "bosstyped", question ?? "The question is gone."), el("p", "bosswhy", `By your rule: “${rule}”`));
  if (reversed) {
    box.append(el("p", "bossreversed", `Reversed: ${reversed}.`));
    return box;
  }
  if (!doubted.has(r.id)) {
    box.append(button("textkey", "Wrong", () => { doubted.set(r.id, ""); redraw(r.id); }));
    return box;
  }
  const error = alertLine(), stop = () => { doubted.delete(r.id); redraw(r.id); };
  showError(error, doubted.get(r.id));
  const yes = button("textkey primary", "Mark it wrong", async () => {
    yes.disabled = true;
    try {
      await api(`${url()}/${r.id}/wrong`, { method: "POST", body: {} });
      doubted.delete(r.id);
      return load();
    } catch (e) { doubted.set(r.id, e.message); }
    redraw(r.id);
  });
  box.append(el("p", "msay", "The Boss then does nothing there for 24 hours, and what it set going there and has not happened yet is called off."), error, part("div", "mtools", yes, button("textkey", "Cancel", stop)));
  return box;
}

/** One row: when, what, on whom, what became of it; under them why, the result, the words typed, the remarks. */
function row(r) {
  const box = el("article", "bossrow"), draft = writing.get(r.id);
  box.dataset.row = r.id;
  const head = part("div", "bossline1", timeOf(r.at, hmOf(r.at * 1000), "bosswhen"), el("strong", "bosswhat", inWords(r.what)));
  if (r.task || r.session) head.append(onWhom(r));
  if (r.kind !== "seat" || r.outcome !== "done") head.append(el("span", `bossend ${r.outcome}`, (r.kind === "wake" && WAKES[r.outcome]) || (OUTCOMES[r.outcome] ?? r.outcome)));
  if (r.look) head.append(el("span", "bosswhen", `in the look of ${hmOf(r.look * 1000)}`));
  if (r.owner) head.append(el("span", "bosswhen", r.owner === "confirm" ? "confirmed by the owner" : "in the owner's turn"));
  if (r.lasting) head.append(el("span", "bosslasts", "cannot be undone"));
  box.append(head);
  if (r.why) box.append(el("p", "bosswhy", r.why));
  if (r.typed) box.append(el("p", "bosstyped", r.typed));
  if (r.call) box.append(exactly(r.call));
  if (r.result) box.append(el("p", "bossresult msay", r.result));
  if (r.answer) box.append(inYourPlace(r));
  if (r.tokens) box.append(el("p", "bosswhen", `Tokens: ${tokenWords(r.tokens)}`));
  box.append(...r.remarks.map((m) => part("div", "bossremark", el("p", "msay", `You, ${stamp(m.at)}`), el("p", "bosstext", m.text))));
  box.append(draft ? remarkForm(r.id, draft) : button("textkey", "Add remark", () => {
    writing.set(r.id, { text: "", error: "", busy: false });
    redraw(r.id);
    document.querySelector(`.bossrow[data-row="${r.id}"] textarea`).focus();
  }));
  return box;
}

/** One text kept for a session: on whom, until when, the words, why the Boss sends it and why it waits; its Cancel. */
function keptRow(t) {
  const box = el("article", "bossrow"), error = alertLine();
  const cancel = button("textkey", "Cancel", async () => {
    cancel.disabled = true;
    showError(error, "");
    try { await api(`${bossUrl(state.project)}/texts/${t.id}`, { method: "DELETE" }); } catch (e) {
      cancel.disabled = false;
      return showError(error, e.message);
    }
    load();
  });
  cancel.setAttribute("aria-label", `Cancel the text for ${t.session}`);
  box.append(part("div", "bossline1", el("strong", "bosswhom", t.session), el("span", "bosswhen", `until ${stamp(t.until)}`)),
    el("p", "bosstyped", t.text), ...(t.reason ? [el("p", "bosswhy", t.reason)] : []), el("p", "msay", `It waits: ${t.why}.`), error, cancel);
  return box;
}

function drawKept(kept = []) {
  $("bosskept").hidden = !kept.length;
  $("bosstexts").replaceChildren(...kept.map(keptRow));
}

const filters = FILTERS.map(([show, label]) => {
  const key = button("textkey", label, () => { state.show = show; writeQuery(state, KEYS, true); pressed(); load(); });
  key.dataset.show = show;
  return key;
});
const pressed = () => { for (const key of filters) key.setAttribute("aria-pressed", String((state.show) === key.dataset.show)); };

/** `rows` under those that stand, each day's under its name. */
function add(rows) {
  for (const r of rows) {
    const day = dayOf(new Date(r.at * 1000));
    let last = $("bossrows").lastElementChild;
    if (last?.dataset.day !== String(day)) {
      last = part("section", "bossday", el("h3", null, dayLabel(day)));
      last.dataset.day = day;
      $("bossrows").append(last);
    }
    last.append(row(r));
  }
}

function draw() {
  $("bossrows").replaceChildren();
  add(shown);
  if (!shown.length) $("bossrows").append(el("p", "mempty", NONE[shownFor] ?? NONE[""]));
}

/** What terminumd says of the seat: its row's words, whatever they are; a project deleted since has its rows still. */
function drawSeat({ name, row: seat }) {
  const title = name ? `${name} · Boss` : "Boss";
  $("bosstitle").textContent = title;
  document.title = `${title} · terminum`;
  $("bossstate").textContent = !name ? "This project is gone; its rows are kept 180 days." : !seat ? "This project has no Boss." : seat.says || "The Boss is on.";
  $("bossstate").classList.toggle("bad", seat?.state === "stopped");
}

/** The rows anew, or the next page after those shown. A failure says so and keeps what is shown, but no other filter's. */
async function load(more = false) {
  const show = state.show, q = new URLSearchParams();
  if (more && shownFor !== show) return;                // the rows shown are another filter's: its own are on their way
  const mine = ++loading;
  if (show) q.set("show", show);
  if (more) q.set("before", String(shown.at(-1).id));
  try {
    const got = await api(`${url()}${q.size ? `?${q}` : ""}`);
    if (mine !== loading) return;
    const rows = withSaved(got.rows);
    shown = more ? [...shown, ...rows] : rows;
    shownFor = show;
    $("bossmore").hidden = !got.more;
    showError($("bosserr"), "");
    drawSeat(got);
    drawKept(got.kept);
    if (more) add(rows); else draw();
  } catch (e) {
    if (mine !== loading) return;
    showError($("bosserr"), `The journal could not be read: ${e.message}`);
    if (shownFor === show) return;
    shown = [];
    $("bossmore").hidden = true;
    $("bossrows").replaceChildren();
  }
}

/** A look back at the page reads it anew, unless a redraw would take a remark being written or the older rows shown. */
const settled = () => !document.querySelector(".bossform") && shown.length <= PAGE;

const tabs = TABS.map(([tab, label, panel]) => {
  const key = button(null, label, () => { state.tab = tab; writeQuery(state, KEYS, true); all(); });
  key.setAttribute("role", "tab");
  key.setAttribute("aria-controls", panel);
  return key;
});
const inMeasure = () => state.tab === "measure";
function pickTab() {
  TABS.forEach(([tab, , panel], n) => {
    const on = inMeasure() === (tab === "measure");
    tabs[n].setAttribute("aria-selected", String(on));
    $(panel).hidden = !on;
  });
}

const cards = forYou(() => state.project), numbers = measure(() => state.project, inMeasure, drawSeat);
/** What the tab shown stands on, read anew. */
function all() {
  pickTab();
  loading++;                                            // an answer on its way is the other tab's, or an older one
  if (inMeasure()) return numbers.load();
  cards.load();
  load();
}
$("bossboard").href = boardUrl(state.project);
$("bossagain").addEventListener("click", all);
$("bossmore").addEventListener("click", () => load(true));
document.addEventListener("visibilitychange", () => {
  if (document.hidden) return;
  if (inMeasure()) return numbers.load();
  cards.load();
  if (settled()) load();
});
addEventListener("popstate", () => { state = readQuery(KEYS); pressed(); all(); });
$("bosstabs").append(...tabs);
$("bossfilters").append(...filters);
pressed();
loadMeta().catch((e) => showError($("bossthemeerr"), e.message));
all();
