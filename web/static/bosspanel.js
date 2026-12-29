// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// The Boss panel at /boss/?project=<id> (terminum-boss.md AC-321), Decisions: the journal's rows by day, newest first,
// 100 at a time, by filter, each with the owner's remarks; and the seat's state, whatever it is. terminumd writes every
// row; the page reads them, and sends a remark.
import { bossUrl } from "./bossmenu.js";
import { oneAtATime } from "./dialogs.js";
import { alertLine, button, showError, stamp } from "./kanbanutil.js";
import { el, part } from "./listparts.js";
import { $, api, dayLabel, dayOf, hmOf, loadMeta, readQuery, writeQuery } from "./msgpage.js";
import { boardUrl, taskUrl } from "./tasklink.js";

const KEYS = ["project", "show"];
const FILTERS = [["", "All"], ["acts", "Acts"], ["plan", "Looks on plan"], ["wakes", "Wakes"], ["seat", "The seat"]];
const NONE = { "": "No row yet: each act of the Boss and each event of its seat stands here.", acts: "No act yet.", plan: "No look answered “on plan” yet.", wakes: "No wake yet.", seat: "The seat has no event yet." };
const OUTCOMES = { done: "Done", refused: "Refused", partly: "Partly done", running: "Under way", unknown: "No end recorded" };
const REMARK_MOST = 1000, PAGE = 100;                    // terminumd's (terminum-boss.md §9)
const TASK = /^[A-Za-z][A-Za-z0-9]*-\d+$/;

let state = readQuery(KEYS), shown = [], shownFor = null, loading = 0;
/** Remarks begun and not yet saved, by row: a row drawn anew opens with its own. */
const drafts = new Map();
const url = () => `${bossUrl(state.project)}/journal`;

/** A tool's name as words: "add_comment" is "Add comment". */
const inWords = (what) => (what.charAt(0).toUpperCase() + what.slice(1)).replaceAll("_", " ");

function onWhom(subject) {
  if (!TASK.test(subject)) return el("span", "bosswhom", subject);
  const link = el("a", "bosswhom", subject);
  link.href = taskUrl(subject);
  return link;
}

/** The remarks of `r` and the form that adds one; `redraw` puts the row anew. */
function remarks(r, redraw) {
  const said = r.remarks.map((m) => part("div", "bossremark", el("p", "bossby", `You, ${stamp(m.at)}`), el("p", "bosstext", m.text)));
  const input = Object.assign(el("textarea", "field"), { rows: 3, maxLength: REMARK_MOST, required: true });
  input.setAttribute("aria-label", "Your remark on this row");
  const error = alertLine(), form = part("form", "bossform", input), keys = el("div", "mtools");
  const show = (on) => { form.hidden = !on; open.hidden = on; };
  const open = button("textkey", "Add remark", () => { show(true); input.focus(); });
  const close = () => { drafts.delete(r.id); input.value = ""; show(false); showError(error, ""); open.focus(); };
  const save = Object.assign(el("button", "textkey primary", "Save remark"), { type: "submit" });
  keys.append(save, button("textkey", "Cancel", close));
  form.append(el("p", "msay", "It is kept with this row."), error, keys);
  input.value = drafts.get(r.id) ?? "";
  show(drafts.has(r.id));
  input.addEventListener("input", () => { if (input.value) drafts.set(r.id, input.value); else drafts.delete(r.id); });
  form.addEventListener("keydown", (e) => { if (e.key === "Escape") { e.stopPropagation(); close(); } });
  const send = oneAtATime(form, async () => {
    showError(error, "");
    const text = input.value.trim();
    if (!text) return showError(error, "Write the remark first.");
    try {
      r.remarks.push(await api(`${url()}/${r.id}/remarks`, { method: "POST", body: { text } }));
      drafts.delete(r.id);
      redraw();
    } catch (e) { showError(error, e.message); }
  });
  form.addEventListener("submit", (e) => { e.preventDefault(); send(); });
  return [...said, open, form];
}

/** One row: when, what, on whom, what became of it; under them why, the result, the words typed. */
function row(r) {
  const seat = r.kind === "seat", box = el("article", "bossrow");
  const head = part("div", "bossline1", el("time", "bosswhen", hmOf(r.at * 1000)), el("strong", "bosswhat", inWords(r.what)));
  head.querySelector("time").title = stamp(r.at);
  if (r.subject) head.append(onWhom(r.subject));
  if (!seat) head.append(el("span", `bossend ${r.outcome}`, OUTCOMES[r.outcome] ?? r.outcome));
  if (r.lasting) head.append(el("span", "bosslasts", "cannot be undone"));
  box.append(head);
  if (r.why) box.append(el("p", "bosswhy", r.why));
  if (r.typed) box.append(el("p", "bosstyped", r.typed));
  if (r.result) box.append(el("p", "bossresult", r.result));
  box.append(...remarks(r, () => { const again = row(r); box.replaceWith(again); again.querySelector("button").focus(); }));
  return box;
}

const filters = FILTERS.map(([show, label]) => {
  const key = button("textkey", label, () => { state.show = show; writeQuery(state, KEYS, true); pressed(); load(); });
  key.dataset.show = show;
  return key;
});
const pressed = () => { for (const key of filters) key.setAttribute("aria-pressed", String((state.show ?? "") === key.dataset.show)); };

function draw() {
  const days = new Map();
  for (const r of shown) {
    const day = dayOf(new Date(r.at * 1000));
    days.set(day, [...days.get(day) ?? [], r]);
  }
  $("bossrows").replaceChildren(...[...days].map(([day, rows]) => part("section", "bossday", el("h3", null, dayLabel(day)), ...rows.map(row))));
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
  const mine = ++loading, show = state.show ?? "", q = new URLSearchParams();
  if (show) q.set("show", show);
  if (more && shown.length) q.set("before", String(shown.at(-1).id));
  try {
    const got = await api(`${url()}${q.size ? `?${q}` : ""}`);
    if (mine !== loading) return;
    shown = more ? [...shown, ...got.rows] : got.rows;
    shownFor = show;
    $("bossmore").hidden = !got.more;
    showError($("bosserr"), "");
    drawSeat(got);
    draw();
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
const settled = () => !document.querySelector(".bossform:not([hidden])") && shown.length <= PAGE;

$("bossboard").href = boardUrl(state.project);
$("bossagain").addEventListener("click", () => load());
$("bossmore").addEventListener("click", () => load(true));
document.addEventListener("visibilitychange", () => { if (!document.hidden && settled()) load(); });
addEventListener("popstate", () => { state = readQuery(KEYS); pressed(); load(); });
$("bossfilters").append(...filters);
pressed();
try { await loadMeta(); } catch (e) { showError($("bosserr"), e.message); }
await load();
