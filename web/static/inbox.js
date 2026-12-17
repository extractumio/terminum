// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// The Inbox (terminum-reports.md AC-267, AC-269): reports above the Sessions in the board's session list and a phone's
// sheet, never on the session page; unread in bold, critical in red and first, each with its type and sender; it
// follows the board's project choice and Find. A press opens the report's pane over the board (reportpane.js). Keys, a
// right-click or long-press menu and each row's buttons read, unread and archive; an archive is undone from its toast.
import { icon } from "./icons.js";
import { el, iconButton, plural, projectInk, read, write } from "./listparts.js";
import { api } from "./kanbanutil.js";
import { CHOSEN } from "./kanbanfilters.js";
import { menuBox } from "./menubox.js";
import { longPress } from "./rowmenu.js";
import { taskUrl } from "./tasklink.js";
import { age, openReport, reportUrl } from "./reportlink.js";
import { onTaskMarks } from "./nav.js";
import { copyText } from "./touchcopy.js";
import { splitter } from "./splitter.js";

const SHOWN = 8;                                   // rows before "Show all"
const FOLDED = "inbox.folded";
const UNDO_MS = 8000;
export const CHANGED_EVENT = "tm-reports";         // the reports changed: an open pane reads its report again
/** The projects the Inbox shows: the board's choice in its address, else this browser's last one; none: all. */
function chosen() {
  const named = new URLSearchParams(location.search).get("project");
  const list = named !== null ? named.split(",") : [].concat(read(CHOSEN) ?? []);
  return list.filter(Boolean);
}

/** The board's Find, which finds reports too (AC-273). */
const findWords = () => (new URLSearchParams(location.search).get("q") ?? "").trim().toLowerCase();

const st = { rows: [], more: false, next: 0, failed: "", unread: {}, rev: null, deleted: false, all: false, folded: !!read(FOLDED), key: "", undo: null, focus: null, asks: 0 };
let box = null;


/** terminumd's `taskmarks`: the Inbox's revision and unread counts; a moved revision reads the list again. */
export function inboxMarks(m) {
  const r = m.reports ?? { rev: "", unread: {} };   // none while no report was ever written
  if (!box) return;
  st.unread = r.unread ?? {};
  if (r.rev === st.rev) { drawHead(); return; }
  if (st.rev !== null) dispatchEvent(new CustomEvent(CHANGED_EVENT));
  st.rev = r.rev;
  load();
}

/** Reads the list of the projects shown, or the archived ones (AC-269); `older`: the next page after the rows read. */
async function load(older = false) {
  const projects = chosen();
  const q = new URLSearchParams();
  if (projects.length === 1) q.set("project", projects[0]);
  if (st.deleted) q.set("deleted", "1");
  if (older) q.set("from", String(st.next));
  const ask = ++st.asks;                          // a list asked before a later read or a delete is not drawn
  try {
    const got = await api(`/api/reports?${q}`);
    if (ask !== st.asks) return;
    st.next = got.next;
    const rows = got.reports.filter((r) => projects.length < 2 || projects.includes(r.project));
    st.rows = older ? [...st.rows, ...rows] : rows;
    st.more = got.more;
    st.unread = got.unread ?? st.unread;
    st.failed = "";
  } catch (e) { st.failed = e.message; }
  draw();
}

const unreadCount = () => { const p = chosen(); return Object.entries(st.unread.projects ?? {}).filter(([id]) => !p.length || p.includes(id)).reduce((n, [, c]) => n + c, 0); };

function drawHead() {
  const n = unreadCount(), count = box.querySelector(".inboxcount");
  count.textContent = n ? String(n) : "";
  count.title = n ? `${plural(n, "report")} unread` : "";
  document.getElementById("inboxgrip").hidden = st.folded;
  box.querySelector(".inboxfold").setAttribute("aria-expanded", String(!st.folded));
  box.querySelector(".inboxtitle").textContent = st.deleted ? "Inbox · Archived" : "Inbox";
  document.getElementById("navbtn")?.classList.toggle("hasunread", n > 0);   // a phone's list button (AC-267)
}

function shownRows() {
  const words = findWords();
  return words ? st.rows.filter((r) => [r.id, r.title, r.summary].some((x) => x.toLowerCase().includes(words))) : st.rows;
}

function draw() {
  if (!box) return;
  drawHead();
  const list = box.querySelector(".inboxrows"), rows = shownRows();
  const visible = st.all ? rows : rows.slice(0, SHOWN);
  list.replaceChildren(...visible.map(rowOf));
  list.hidden = st.folded;
  const more = box.querySelector(".inboxmore");
  more.hidden = st.folded || (st.all ? !st.more : rows.length <= SHOWN && !st.more);
  more.textContent = st.all ? "Older reports" : `Show all (${rows.length}${st.more ? "+" : ""})`;
  const none = box.querySelector(".inboxnone");
  none.hidden = st.folded || rows.length > 0;
  none.textContent = st.failed ? `The Inbox could not be read: ${st.failed}` : st.deleted ? "No archived reports" : "No reports";
  if (st.focus) list.querySelector(`[data-id="${CSS.escape(st.focus)}"] .report`)?.focus();
}

function rowOf(r) {
  const li = el("li", `inboxrow${r.read ? "" : " unread"}${r.critical ? " critical" : ""}`);
  li.dataset.id = r.id;
  li.style.setProperty("--proj", projectInk({ color: r.project_color }));
  const b = el("button", "report");
  b.type = "button";
  b.title = `${r.id} · ${r.project_name}${r.read ? "" : " · unread"}`;
  const head = el("span", "rhead");
  const env = icon(r.read ? "mail-open" : "mail", 13);   // the project's color; closed while unread (AC-267)
  env.classList.add("renv");
  b.append(env);
  if (r.critical) head.append(icon("triangle-alert", 13));
  head.append(el("span", "rtitle", r.title), el("span", "rage", st.deleted ? `archived ${age(r.deleted_at)}` : age(r.created_at)));
  const sum = el("span", "rsum");
  sum.append(kindChip(r));
  if (r.summary && r.summary.toLowerCase() !== r.kind) sum.append(el("span", "rsumtext", r.summary));   // a type's word once
  b.append(head, sum, el("span", "rsource", `From ${r.source.label} · ${r.id}${r.answering ? ` · ${r.answering} is answering` : ""}`));
  b.addEventListener("click", () => { st.focus = r.id; if (!st.deleted) openReport(r.id); });
  b.addEventListener("focus", () => { st.focus = r.id; });
  const acts = el("span", "racts");
  if (st.deleted) acts.append(iconButton("icon rrestore", "corner-left-up", `Restore ${r.id}`, "Restore", () => act(r.id, "restore")));
  else acts.append(
    iconButton("icon rread", r.read ? "mail" : "mail-open", r.read ? `Mark ${r.id} as unread` : `Mark ${r.id} as read`, r.read ? "Mark as unread (U)" : "Mark as read (U)", () => act(r.id, r.read ? "unread" : "read")),
    iconButton("icon rdelete", "archive", `Archive ${r.id}`, "Archive (Backspace)", () => remove(r.id)));
  li.append(b, acts);
  return li;
}

/** Report `r`'s type as a tag: its word on a fill of its meaning's hue (AC-265, AC-267). Shared with the report's pane. */
export function kindChip(r) {
  const chip = el("span", `rkind k-${r.kind}`, r.kind);
  chip.title = `Type: ${r.kind}`;
  return chip;
}

/** read, unread, restore of report `id`: terminumd's word, every page hearing it; a refusal said in the Inbox's own
 *  line, as `whereSaid` says it too (AC-269). Shared with the report's pane. */
export async function act(id, what, whereSaid = say) {
  try { await api(`/api/reports/${encodeURIComponent(id)}/${what}`, { method: "POST", body: {} }); }
  catch (e) { whereSaid(`${id}: ${e.message}`); }
  load();
}

/** Report `id` archived at once (terminumd's delete), with Undo for 8 seconds (AC-269): whether it went. */
export async function remove(id, whereSaid = say) {
  st.asks++;                                       // a list read before the delete would bring the row back
  st.rows = st.rows.filter((x) => x.id !== id);
  draw();
  try { await api(`/api/reports/${encodeURIComponent(id)}`, { method: "DELETE" }); }
  catch (e) { whereSaid(`${id}: ${e.message}`); load(); return false; }
  const bar = box.querySelector(".inboxundo");
  clearTimeout(st.undo);
  bar.replaceChildren(el("span", null, `${id} archived`), Object.assign(el("button", "textkey", "Undo"), { type: "button", onclick: () => { bar.hidden = true; act(id, "restore"); } }));
  bar.hidden = false;
  st.undo = setTimeout(() => { bar.hidden = true; }, UNDO_MS);
  return true;
}

/** Report `id`'s address on the clipboard, said by `whereSaid`. */
export async function copyLink(id, whereSaid = say) {
  const { said, api: copied } = await copyText(new URL(reportUrl(id), location.href).href);
  whereSaid(copied ? "Link copied" : said);
}

/** What went wrong, in the Inbox's own line (the page's toast lets clicks through and may stand elsewhere). */
function say(text) {
  const bar = box.querySelector(".inboxundo");
  bar.replaceChildren(el("span", "inboxerr", text));
  bar.hidden = false;
  clearTimeout(st.undo);
  st.undo = setTimeout(() => { bar.hidden = true; }, UNDO_MS);
}

const rowData = (li) => st.rows.find((r) => r.id === li?.dataset.id);

/** ↑ ↓ move, Enter opens, Backspace or Delete archives, U toggles read (AC-267). */
function onKey(e) {
  const li = e.target.closest?.(".inboxrow"), r = rowData(li);
  if (!r || e.target.closest(".racts") || e.metaKey || e.ctrlKey || e.altKey) return;
  const go = (next) => { if (next) { e.preventDefault(); next.querySelector(".report").focus(); } };
  if (e.key === "ArrowDown") go(li.nextElementSibling);
  else if (e.key === "ArrowUp") go(li.previousElementSibling);
  else if ((e.key === "Backspace" || e.key === "Delete") && !st.deleted) { e.preventDefault(); st.focus = li.nextElementSibling?.dataset.id ?? li.previousElementSibling?.dataset.id ?? null; remove(r.id); }
  else if ((e.key === "u" || e.key === "U") && !st.deleted) { e.preventDefault(); act(r.id, r.read ? "unread" : "read"); }
}

/** The row's menu, by a right click or a long press (AC-267): the list's menu box, a sheet on a phone. */
let menu = null;
function openMenu(r, x, y, byFinger) {
  const b = (label, action, run) => menu.button(label, action, () => { menu.hide(); run(); });
  menu.fill(r.id, ...(st.deleted ? [b("Restore", "restore", () => act(r.id, "restore"))] : [
    b("Open", "open", () => openReport(r.id)),
    b("Open in new tab", "tab", () => window.open(reportUrl(r.id), "_blank", "noopener")),
    b(r.read ? "Mark as unread" : "Mark as read", "read", () => act(r.id, r.read ? "unread" : "read")),
    r.source.task && b(`Open source task ${r.source.task}`, "task", () => { location.href = taskUrl(r.source.task); }),
    b("Copy link", "copy", () => copyLink(r.id)),
    b("Archive", "delete", () => remove(r.id)),
  ].filter(Boolean)));
  menu.open(x, y, byFinger);
}

// This handle sits outside the scrolling reports. Only an explicit resize fixes their share.
function inboxGrip(head) {
  const grip = el("div");
  grip.id = "inboxgrip";
  grip.tabIndex = 0;
  grip.setAttribute("role", "separator");
  grip.setAttribute("aria-orientation", "horizontal");
  grip.setAttribute("aria-controls", "inbox");
  grip.setAttribute("aria-label", "Inbox height");
  box.after(grip);

  const key = "inbox.share", saved = read(key);
  let share = Number.isFinite(saved) && saved > 0 && saved < 1 ? saved : null;
  const nav = document.getElementById("nav");
  const size = () => box.getBoundingClientRect().height;
  let total = 0, min, max;
  function set(px, save) {
    if (!total) return;
    const height = Math.round(Math.max(min, Math.min(max, px)));
    box.style.setProperty("--inbox-h", height + "px");
    if (save) write(key, share = height / total);
  }
  function restore() {
    // The old pane heights may exceed a newly shortened window. Leave room for both scrolling lists.
    total = Math.max(0, Math.floor(nav.getBoundingClientRect().bottom - box.getBoundingClientRect().top));
    min = Math.min(head.offsetHeight + 48, Math.floor(total / 2));
    max = Math.max(min, total - 120);
    grip.setAttribute("aria-valuemin", String(min));
    grip.setAttribute("aria-valuemax", String(max));
    if (share) set(share * total, false);
    else box.style.removeProperty("--inbox-h");
  }
  splitter(grip, { size, set, cancel: restore, reset: () => { share = null; write(key, null); restore(); } });
  const layout = new ResizeObserver(restore);
  layout.observe(nav);
  layout.observe(nav.querySelector(".nav-head"));
  layout.observe(head);
  new ResizeObserver(([entry]) => {
    grip.setAttribute("aria-valuenow", String(Math.round(entry.borderBoxSize[0].blockSize)));
  }).observe(box, { box: "border-box" });
}

function mount(at) {
  box = at;
  box.classList.add("inbox");
  box.setAttribute("aria-label", "Inbox");
  const head = el("div", "inboxhead"), fold = el("button", "inboxfold");
  fold.type = "button";
  fold.append(icon("chevron-down", 12), el("span", "inboxtitle", "Inbox"), el("span", "inboxcount"));
  fold.addEventListener("click", () => { st.folded = !st.folded; write(FOLDED, st.folded); draw(); });
  const view = iconButton("icon inboxview", "history", "Archived reports", "Archived reports: restore one within 30 days of archiving", () => {
    st.deleted = !st.deleted; st.all = false; view.setAttribute("aria-pressed", String(st.deleted)); load();
  });
  view.setAttribute("aria-pressed", "false");
  head.append(fold, view);
  const rows = el("ol", "inboxrows"), more = el("button", "inboxmore textkey"), none = el("p", "inboxnone"), undo = el("div", "inboxundo");
  more.type = "button";
  more.addEventListener("click", () => { if (st.all) load(true); else { st.all = true; draw(); } });
  undo.hidden = true;
  undo.setAttribute("role", "status");
  rows.addEventListener("keydown", onKey);
  menu = menuBox(document.getElementById("reportmenu"), { open: "mail-open", tab: "copy-plus", read: "mail", task: "board", copy: "copy", delete: "archive", restore: "corner-left-up" });
  rows.addEventListener("contextmenu", (e) => { const r = rowData(e.target.closest(".inboxrow")); if (r) { e.preventDefault(); openMenu(r, e.clientX, e.clientY, false); } });
  longPress(rows, (e) => rowData(e.target.closest(".inboxrow")), (r, x, y) => openMenu(r, x, y, true));
  box.replaceChildren(head, rows, more, none, undo);
  inboxGrip(head);
  drawHead();
  // the board's project and Find live in its address: a change there reads or filters again
  setInterval(() => {
    if (document.visibilityState !== "visible") return;
    const key = `${chosen().join(",")}|${findWords()}`;
    if (key !== st.key && st.rev !== null) { const projects = st.key.split("|")[0]; st.key = key; if (projects !== chosen().join(",")) load(); else draw(); }
  }, 1000);
  // what made no change of a task (the Supervisor's digest) is read when the page shows again, and every 30 s; the
  // first read waits for terminumd's first marks, which come once the page is signed in
  const live = () => st.rev !== null && document.visibilityState === "visible";
  document.addEventListener("visibilitychange", () => { if (live()) load(); });
  setInterval(() => { if (live()) load(); }, 30000);
  st.key = `${chosen().join(",")}|${findWords()}`;
}

// above the board's Sessions, its own section: the session list's markup stays the session page's (AC-267)
const sessions = document.getElementById("sessions");
if (sessions) { const at = el("section"); at.id = "inbox"; sessions.before(at); mount(at); onTaskMarks(inboxMarks); }
