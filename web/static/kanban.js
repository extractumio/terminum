// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// The board at /kanban/ (terminum-kanban.md): five columns of tasks, filters kept in the URL; a task moves by
// running it, dropped on an agent or by its key; terminumd owns the cards and every page hears of a change.
// signin.js comes first: every fetch then carries the sign-in.
import * as signin from "./signin.js";
import "./press.js";
import "./pop.js";
import { pageColors } from "./contrast.js";
import { withScheme } from "./schemes.js";
import { askConfirm } from "./dialogs.js";
import { sessionUrl, takeSelection } from "./tasklink.js";
import { taskWindow } from "./kanbanwin.js";
import { taskAddress } from "./kanbanroute.js";
import { taskForm } from "./kanbanform.js";
import { archivedWindow } from "./kanbanarchive.js";
import { spentLine, usageWords } from "./kanbanspend.js";
import { filterBar, filters, hasFilter, narrowed, query } from "./kanbanfilters.js";
import { boardSessions, sessionStrip } from "./kanbanside.js";
import { agentsSection } from "./kanbanagents.js";
import { foldedCards } from "./kanbanfold.js";
import { columnSort } from "./kanbansort.js";
import { scheduledSection } from "./kanbansched.js";
import { projectWindow } from "./kanbanproject.js";
import { autoDispatcher } from "./kanbanauto.js";
import "./dropdown.js";
import { runWindow } from "./kanbanrun.js";
import { sessionStarter } from "./kanbansession.js";
import { taskLines } from "./tasklines.js";
import { sessionComposer } from "./kanbansessbox.js";
import { liveSession } from "./cardstate.js";
import { el, iconButton, plural, projectInk, textKey } from "./listparts.js";
import { integrationColumn } from "./kanbanqueuecol.js";
import { cardKeys } from "./kanbancardkeys.js";
import { boardColumns } from "./kanbancols.js";
import { columnPanel } from "./kanbanpanel.js";
import { incidentCards, onIncidents } from "./incidents.js";
import "./reportpane.js";                        // a report's pane over the board (terminum-reports.md AC-268)
import { $, COLUMNS, agentChip, api, button, guardQueuedRun, hasFiles, placeChildren, readMeta, say, sessionLine, showError, signInElsewhere, shortStamp, statusBox, statusTag, timeOf, needBoxes, underParents } from "./kanbanutil.js";

const signIn = signInElsewhere();                  // with no sign-in the board goes to /sessions/, whose form signs in
document.querySelectorAll(".textkey").forEach(textKey);   // the page's own text keys; button()'s have it

const PAGE = 200;
let meta = { projects: [], users: [], sessions: [], agents: [], hosts: [] };
let cards = new Map(COLUMNS.map((c) => [c, []]));
let counts = {};
const narrow = matchMedia("(max-width: 860px)"), still = matchMedia("(prefers-reduced-motion: reduce)");
let dragging = null;                               // the tasks of a drag
const picked = new Set();                          // the tasks ⌘ or Ctrl+click chose (terminum-dispatcher.md AC-138)
let slots = { agents: {}, full: [], full_projects: [] };   // what each agent's slots hold, and who is at a limit (AC-141)
let readings = {};                                 // each kind's subscription windows (terminum-dispatcher.md AC-168)
let liveRows = new Map();                          // the session list's rows by key (AC-134)
let usage = {};                                    // what each task's session uses, by terminumd's walk
let loading = 0;
let cardQueries = new Map();                       // the filters and sort that produced the shown cards
const failed = { meta: "", tasks: "" };          // why the last read of each failed: said until one comes (AC-105)
let metaWait = 0;
const sorting = columnSort(() => filters().project, () => load(true));
const columnQuery = (column) => query({ status: column, sort: sorting.mode(column), limit: PAGE });

/** Both board reads and live usage carry queue changes; either refreshes an open task's place (AC-169). */
function slotsCame(next) {
  if (!next) return;
  const changed = JSON.stringify(slots.queue ?? {}) !== JSON.stringify(next.queue ?? {});
  slots = next;
  if (changed) windowed.refresh(false, true);
}

function moreState() {
  for (const [column, { list }] of columns) {
    const key = list.querySelector(".colmore");
    if (key) key.disabled = cardQueries.get(column) !== columnQuery(column);
  }
}

/** Above the board: a read that failed, else the store's problem; a store set aside offers its way on, and only then
 *  is an empty one made (AC-119). */
function banner() {
  const box = $("boardbanner"), why = failed.meta || failed.tasks, text = why ? `The board is out of date: ${why}` : meta.problem;
  showError(box, text);
  if (text && meta.set_aside) {
    box.append(" ", button(null, "Start empty", async () => {
      if (!await askConfirm("Start with an empty store? The one set aside stays where it is, untouched.", "Start empty")) return;
      try {
        await api("/api/tasks/start-empty", { method: "POST" });
        await loadMeta();
        await load();
      } catch (e) { say(e.message); }
    }));
  }
}

/** Each column's pages as shown; a failure keeps what is shown and says so (AC-105). The newest read
 *  stands, whichever answers last (AC-133); a changed project or sort starts at the first page. */
async function load(reset = false) {
  const mine = ++loading;
  sorting.draw();
  moreState();
  const queries = new Map(COLUMNS.map((c) => [c, columnQuery(c)]));
  try {
    const parts = await Promise.all(COLUMNS.map(async (c, i) => {
      const pages = reset ? 1 : Math.max(1, Math.ceil(cards.get(c).length / PAGE));
      const got = await Promise.all(Array.from({ length: pages }, (_, n) => api(`/api/tasks?${queries.get(c)}&after=${n * PAGE}${i === 0 && !n ? "&counts=1" : ""}`)));
      return { tasks: got.flatMap((g) => g.tasks), counts: got[0].counts, slots: got[0].slots, readings: got[0].subscriptions };
    }));
    if (mine !== loading) return parts[0].slots;    // a queue's post-write reconciliation still needs this snapshot
    cards = new Map(COLUMNS.map((c, i) => [c, parts[i].tasks]));
    cardQueries = queries;
    counts = parts[0].counts;
    slotsCame(parts[0].slots);
    readings = parts[0].readings ?? readings;
    agents.draw(); side.limits.draw();
    failed.tasks = "";
    banner();
    draw();
    moreState();
    return parts[0].slots;
  } catch (e) {
    if (mine !== loading) return;
    failed.tasks = e.message;
    banner();
  }
}

async function more(column) {
  const have = cards.get(column), mine = loading;
  const selected = columnQuery(column);
  if (cardQueries.get(column) !== selected) return;
  const button = columns.get(column).list.querySelector(".colmore");
  if (button?.disabled) return;
  if (button) button.disabled = true;
  try {
    const page = await api(`/api/tasks?${selected}&after=${have.length}`);
    if (mine !== loading || have !== cards.get(column)) return;
    cards.set(column, [...have, ...page.tasks]);
    draw();
  } catch (e) { if (mine === loading) say(e.message); }
  finally { moreState(); }
}

const projectOf = (id) => meta.projects.find((p) => p.id === id);

function showUsage(c, id) {
  const words = usageWords(usage[id]), line = c.querySelector(".cusage");
  if (line?.textContent === words) return;
  line?.remove();
  if (words) c.querySelector(".cfoot").append(el("span", "cusage", words));
}

function showState(foot, t) {
  foot.querySelector(".cstate")?.remove();
  const line = sessionLine(t);
  if (line) foot.append(line);
}

/** Its session's row, the list's own, drawn anew only when that row changed (AC-134). */
function showSession(c, t) {
  const item = t.session && !t.session.closed ? liveRows.get(t.session.key) : null, p = projectOf(t.project);
  const now = item ? JSON.stringify([item, p?.color]) : "";
  if (now === c.rowDrawn) return;
  c.rowDrawn = now;
  c.querySelector(".csession")?.remove();
  if (item) c.append(sessionStrip(item, p));
}

/** `under`: the parent it is drawn under, shifted right; `column`: where terminumd lists it (AC-112). */
function card(t, under, column) {
  const c = el("article", `card sev-${t.severity}${under ? " sub" : ""}${picked.has(t.id) ? " picked" : ""}`);
  c.dataset.id = t.id;
  c.dataset.under = under;
  c.dataset.budget = t.budget_seconds ?? "";
  c.draggable = true;
  c.tabIndex = 0;
  c.rowDrawn = "";
  folds.mark(c, t, column);
  const head = el("div", "chead");
  head.append(el("span", "cid", t.id), el("span", `csev ${t.severity}`, t.severity));
  if (t.schedule) head.append(Object.assign(el("span", "cfrom", t.schedule), { title: t.schedule }));   // made by that schedule (terminum-schedules.md AC-163)
  if (t.queue?.mark) head.append(el("span", "qmark", t.queue.mark));     // what the integration queue says of it (terminum-integration.md AC-193)
  // each task its commits overlap, a press opening that task (terminum-integration.md AC-193)
  head.append(...(t.queue?.overlaps ?? []).map((id) => button("qmark qoverlap linklike", `overlaps ${id}`, (e) => { e.stopPropagation(); openTask(id); })));
  c.classList.toggle("inbatch", t.queue?.batch != null);
  c.classList.toggle("batchhead", !!t.queue?.head);
  c.classList.toggle("onagent", !!t.agent);        // a folded card keeps its Run key only with an agent to run on (AC-159)
  const changed = timeOf(t.updated_at, shortStamp(t.updated_at, true), "cwhen");   // the columns' "Recently updated" (AC-105)
  changed.title = `Changed ${changed.title}`;
  head.append(changed);
  // a card runs only from TODO; running again takes the human's words, in the task's window (terminum-dispatcher.md AC-122)
  if (t.status === "TODO") head.append(guardQueuedRun(iconButton("icon crun", "play", `Run ${t.id}`, "Run: choose the agent that does it", () => runThem([t])), t.waits));
  queueKeys.onCard(c, t, head);                    // Integrate, Take out, a deciding batch's keys (terminum-integration.md AC-193)
  const foot = el("div", "cfoot"), one = filters().project.length === 1;
  const p = projectOf(t.project);
  if (!one) {                                      // its project is said once: by the head when one is shown
    const proj = el("span", "cproj", p?.name ?? "Default");
    proj.style.setProperty("--proj", projectInk(p));
    foot.append(proj);
  }
  if (t.supervisor_marked) foot.append(el("span", "cowner", "Supervisor"));
  else if (!t.agent) foot.append(el("span", "cowner", t.by_agent ? `by agent · ${t.owner_name}` : t.owner_name));   // on an agent, the agent says who
  if (t.agent) foot.append(agentChip(t.agent));    // agent and parent in the foot: the head keeps one line (AC-105)
  if (t.parent) foot.append(el("span", "cparent", `in ${t.parent}`));
  if (t.subtasks) foot.append(el("span", "csubs", `${t.subtasks_done}/${t.subtasks}`));
  // its subtasks as boxes, each its ID on its status's color; a press opens one (AC-112)
  const boxes = t.boxes?.length ? el("div", "cboxes") : null;
  boxes?.append(...t.boxes.map((k) => statusBox(k, openTask)));
  // how many of them failed or wait for a human; first, a main task's own status where it stands apart from it (AC-112)
  const needRow = (t.boxes?.length && needBoxes(t.boxes, openTask)) || (t.status !== column ? el("div", "cneeds") : null);
  if (t.status !== column) needRow.prepend(Object.assign(statusTag(t), { title: "Its own status: it stands with its open subtasks" }));
  if (t.files) foot.append(el("span", "cfiles", plural(t.files, "file")));
  if (t.spent) foot.append(spentLine(t.spent));
  showState(foot, t);
  c.append(...[head, el("div", "ctitle", t.title), boxes, needRow, foot].filter(Boolean));
  showUsage(c, t.id);
  showSession(c, t);
  c.addEventListener("click", (e) => { if (e.metaKey || e.ctrlKey) pick(t.id, c); else folds.press(c); });
  c.addEventListener("keydown", (e) => { if (e.key === "Enter" && e.target === c) folds.press(c); });
  c.addEventListener("dragstart", (e) => {
    dragging = picked.has(t.id) ? pickedTasks() : [t];
    e.dataTransfer.effectAllowed = "move";
    e.dataTransfer.setData("text/plain", dragging.map((d) => d.id).join(" "));
    for (const d of dragging) document.querySelector(`.card[data-id="${d.id}"]`)?.classList.add("lifted");
    document.body.classList.add("dragtask");
  });
  c.addEventListener("dragend", () => {
    dragging = null;
    document.querySelectorAll(".card.lifted").forEach((x) => x.classList.remove("lifted"));
    document.body.classList.remove("dragtask");
    draw();
    agents.draw();
  });
  return c;
}


const pickedTasks = () => [...cards.values()].flat().filter((t) => picked.has(t.id));

/** ⌘ or Ctrl+click: several tasks for one agent; Esc lets them go. */
function pick(id, c) {
  if (!picked.delete(id)) picked.add(id);
  c.classList.toggle("picked", picked.has(id));
  agents.draw();
}
function unpick() {
  picked.clear();
  document.querySelectorAll(".card.picked").forEach((c) => c.classList.remove("picked"));
  agents.draw();
}
document.addEventListener("keydown", (e) => {
  if (e.key !== "Escape" || document.querySelector("dialog[open]")) return;
  if (picked.size) unpick();
  else folds.fold();
});

/** RUN's window for `tasks`, on `agent` if chosen; what is said of a refusal is terminumd's. */
async function runThem(tasks, agent) {
  try {
    if (await runs.open(tasks, { agent }) === true) unpick();
  } catch (e) { say(e.message); }
}

const queueColumn = integrationColumn({ openTask: (id) => openTask(id), reload: () => loadMeta().then(() => readSoon()) });
/** The columns stand once; a draw fills them, each keeping its scroll. */
const columns = boardColumns({ sorting, showColumn: (c) => panel.show(c), newTask: () => form.open(), queueKeys: queueColumn.keys });
const panel = columnPanel(columns, still);
const queueKeys = cardKeys({ dragging: () => dragging, reload: () => readSoon() });
queueKeys.drops(columns);
let socket = null;
/** A press in the session list: as the session page's, over the one socket. */
function send(m) {
  if (socket?.readyState === WebSocket.OPEN) socket.send(JSON.stringify(m));
  else say("Not connected");
}
const openSession = (key) => { location.href = sessionUrl(key); };
const folds = foldedCards((id) => openTask(id));
const side = boardSessions({ chosen: () => filters().project, openTask, send, narrow, newSession: (p) => p && newSession(projectOf(p.id) ?? p), project: projectOf, agents: () => meta.agents ?? [], readings: () => readings });
const runs = runWindow({ addAgent: (project) => agents.add(project), noFolder: askFolder, done: (waits) => { if (waits) say(waits); readSoon(); } });
const composer = sessionComposer({ getMeta: () => meta, dragging: () => dragging, started: readSoon });
const agents = agentsSection({ getMeta: () => meta, chosen: () => filters().project, reload: loadMeta, slots: () => slots, liveRow: (key) => liveRows.get(key), composer,
  refreshQueue: async (id) => { const got = await load(); return got ? (got.queue?.[id] ?? []) : undefined; },
  dragging: () => dragging, given: () => dragging ?? (picked.size ? pickedTasks() : null), run: runThem, openSession, readings: () => readings, openTask });
$("sesscompose").before(agents.box);            // the pool's cards, then + Session's dock under them (AC-204)
const scheduled = scheduledSection({ getMeta: () => meta, chosen: () => filters().project, openTask });
$("schedbar").append(scheduled.box);

/** The cards drawn, by task: one whose task shows the same (`key`) is the same element at the next draw, so a press
 *  that straddles a redraw of its column lands (AC-133). */
const drawnCards = new Map();
const incidentList = el("div", "incident-list");
const drawIncidents = incidentCards(incidentList, "board");
let incidents = [];
function keptCard(t, under, key, column) {
  const had = drawnCards.get(t.id);
  if (had?.key === key) return had.c;
  const c = card(t, under, column);
  drawnCards.set(t.id, { c, key });
  return c;
}

/** A column is drawn anew only when what it shows changed, keeping its cards that did not; a drag's card stays until
 *  it ends. */
function draw() {
  if (dragging) return;
  folds.keep(cards);
  const active = document.activeElement, focused = active?.closest?.(".card")?.dataset.id, runFocused = active?.matches(".crun");
  const filtered = narrowed(), projects = filters().project, one = projects.length === 1;
  const inks = new Map(meta.projects.map((p) => [p.id, [p.name, p.color]]));
  for (const [column, part] of columns) {
    // a session's state changes on its card alone (sessionsCame): a column is drawn anew without it, a card with it
    const have = cards.get(column), n = counts[column] ?? 0, seen = have.map((t) => JSON.stringify([{ ...t, session: t.session?.key }, inks.get(t.project)]));
    const pinned = column === "WAIT FOR HUMAN" ? incidents.filter((i) => !projects.length || projects.includes(i.project)) : [];
    if (column === "WAIT FOR HUMAN") drawIncidents(pinned);
    const shown = JSON.stringify([seen, n, !!filtered, one, pinned.length]);
    part.drawCount(counts, pinned.length);
    if (shown === part.drawn) continue;
    part.drawn = shown;
    const scroll = [part.list.scrollTop, part.col.scrollTop], keys = new Map(have.map((t, i) => [t.id, `${seen[i]}${JSON.stringify(t.session ?? null)}${one}`]));
    placeChildren(part.list, [pinned.length && incidentList, ...underParents(have).map(([t, under]) => keptCard(t, under, `${keys.get(t.id)}${under}${column}`, column)),
      !have.length && !pinned.length && el("p", "colempty", filtered ? "No tasks match" : "No tasks"),
      have.length < n && button("textkey colmore", `Show ${Math.min(PAGE, n - have.length)} more`, () => more(column))].filter(Boolean));
    [part.list.scrollTop, part.col.scrollTop] = scroll;   // a phone's column scrolls whole, its head too (boardphone.css)
  }
  const onBoard = new Set([...cards.values()].flat().map((t) => t.id));
  for (const id of drawnCards.keys()) if (!onBoard.has(id)) drawnCards.delete(id);
  queueColumn.draw(columns.get("INTEGRATION"), meta, filters().project, counts.INTEGRATION ?? 0);   // its order is the queue's (AC-193)
  if (focused && document.activeElement !== active) {
    const c = document.querySelector(`.card[data-id="${focused}"]`);
    const run = runFocused ? c?.querySelector(".crun:not(:disabled)") : null;
    (active.isConnected ? active : run?.getClientRects().length ? run : c)?.focus({ preventScroll: true });
  }
  panel.mark();
}

/** The session list changed: the pickers' sessions, the cards' rows and states come with it, no task did. */
function sessionsCame(groups) {
  const items = groups.flatMap((g) => g.items ?? []);
  meta.sessions = items.map((it) => ({ key: it.id, title: it.title }));
  liveRows = new Map(items.map((it) => [it.id, it]));
  agents.draw();
  const shown = new Map([...document.querySelectorAll(".card")].map((c) => [c.dataset.id, c]));
  for (const t of [...cards.values()].flat()) {
    const it = t.session && liveRows.get(t.session.key);
    if (!t.session || (!it && t.session.closed)) continue;
    const now = it ? liveSession(it) : { key: t.session.key, closed: true };
    const c = shown.get(t.id);
    if (JSON.stringify(now) !== JSON.stringify(t.session)) {
      t.session = now;
      if (c) showState(c.querySelector(".cfoot"), t);
    }
    if (c) showSession(c, t);
  }
}

// the page's theme with the color scheme every page shows over it (AC-12)
const colors = () => { if (meta.theme) pageColors(withScheme(meta.theme, meta.scheme)); };

async function loadMeta() {
  clearTimeout(metaWait);
  try {
    meta = await readMeta();
    failed.meta = "";
    colors();
    const gone = filters().project.filter((p) => !meta.projects.some((x) => x.id === p));
    if (gone.length) { say(`A filter named a project that is gone: ${gone.join(", ")}`); bar.setFilters({ project: filters().project.filter((p) => !gone.includes(p)) }); }
    bar.draw();
    drawPool(); needs.projects();
  } catch (e) {
    failed.meta = e.message;
    metaWait = setTimeout(loadMeta, 2000);         // its projects and filters: read again by themselves, as the columns are
  }
  banner();
}

/** A task a filter hides is said when made: it does not just vanish. terminumd says what its filters show. */
async function madeHidden(t) {
  if (!hasFilter() || t.parent) return;            // a subtask shows in its parent's window
  const { tasks } = await api(`/api/tasks?${query({ id: t.id })}`);
  if (!tasks.length) say(`${t.id} is kept; a filter hides it.`);
}

const newSession = sessionStarter({ getMeta: () => meta, slots: () => slots, addAgent: (project) => agents.add(project), askFolder });
const bar = filterBar({ getMeta: () => meta, changed: () => { load(true); side.draw(); drawPool(); }, editProject: (p) => project.open(p), newProject: () => project.open(), newSession });
/** The projects the board shows: the filter's, none named: all. */
const shownProjects = () => { const ids = filters().project; return ids.length ? meta.projects.filter((p) => ids.includes(p.id)) : meta.projects; };
const auto = autoDispatcher({ getMeta: () => meta, shownProjects, reload: loadMeta, openProject: (p) => project.open(p, "auto") });
const project = projectWindow({ getMeta: () => meta, reload: loadMeta, agents, archived: archivedWindow({ openTask }), auto, deleteProject: side.deleteProject,
  chosen: (id) => bar.setFilters({ project: [id] }), shownProjects });
/** What goes by the pool and the projects shown. */
const drawPool = () => { agents.draw(); side.limits.draw(); scheduled.draw(); project.refresh(); auto.draw(); };
const needs = taskLines($("asks"), (id) => openTask(id), say, projectOf);
const windowed = taskWindow({ getMeta: () => meta, runs, openTask, newSubtask: (t) => form.open({ parent: t.id, project: t.project }), openSchedule: (key) => scheduled.openKey(key) });
const address = taskAddress({ windowed, needs });
const form = taskForm({ getMeta: () => meta, getFilter: filters, onMade: madeHidden, onRun: runMade, slots: () => slots });

/** Run in the new-task window: at once on its agent; what stands in the way opens RUN's window, saying it. */
async function runMade(t, agent) {
  madeHidden(t);
  if (!agent) return runThem([t]);
  try {
    const started = await api(`/api/tasks/${t.id}/run`, { method: "POST", body: { agent, how: "new" } });
    if (started?.full) return void runs.open([t], { agent, how: "new" }).catch((no) => say(no.message));   // no room: RUN's window offers its queue (AC-169)
    (meta.last_agents ??= {})[t.project] = agent;
    readSoon();
  } catch (e) {
    runs.open([t], { why: e.message }).catch((no) => say(no.message));
  }
}


/** A project with no folder starts nothing: said, and its window opens at the folder (terminum-dispatcher.md AC-140). */
function askFolder(id, words) {
  say(words);
  project.open(projectOf(id));
}

/** A press on a task: its window, at its own address (kanbanroute.js). */
function openTask(id, push = true) { address.openTask(id, push); }

// A file dropped anywhere never takes the page away: on the board it starts a new task (AC-133)
document.addEventListener("dragover", (e) => { if (hasFiles(e)) e.preventDefault(); });
document.addEventListener("drop", (e) => {
  if (!hasFiles(e) || e.defaultPrevented) return;
  e.preventDefault();
  const list = [...e.dataTransfer.files];
  if (!list.length || document.querySelector("dialog[open]")) return;
  form.open();
  form.add(list);
});

// What the on-screen keyboard leaves: windows stand in it, their keys never under it (sheets.css)
const seen = window.visualViewport;
const fit = () => document.documentElement.style.setProperty("--app-h", `${Math.round(seen.height)}px`);
if (seen) { fit(); seen.addEventListener("resize", fit); }

// A phone's page wakes: what it missed is read; its WebSocket says for itself when it is gone
document.addEventListener("visibilitychange", () => { if (!document.hidden) load(); });

/** The columns are read again once a burst ends. */
let readWait = 0, windowToo = false, columnsToo = false;
function readSoon(columns = true) {
  columnsToo ||= columns;
  clearTimeout(readWait);
  readWait = setTimeout(() => { if (columnsToo) load(); if (windowToo) windowed.refresh(false, true); columnsToo = windowToo = false; }, 40);
}

const RETRY = 2000;
let unproven = RETRY, columnsRead = false;
/** Every page hears of a task's change; an open window reads again only when it shows that task; a change
 *  to its `history` alone is on no card. The socket follows the sign-in as the session page's does (conn.js): the
 *  server proved first, again after a drop; signed out, the board goes to sign in; a server down or unproved is
 *  asked again, an unproved one less and less often. It opens before the columns' first read; one opening after
 *  it reads what it missed (AC-133). `body[data-socket=open]` says it is open; `tried()` once this try ended. */
async function listen(retry = false, tried = () => {}) {
  if (retry) signin.invalidate();                  // another program may hold the port now
  const p = await signin.prove();
  if (p === "unknown") { tried(); return signIn(); }
  if (p !== "ok") { tried(); return void setTimeout(() => listen(true), p === "bad" ? (unproven = Math.min(unproven * 2, 30000)) : RETRY); }
  unproven = RETRY;
  const again = (id, history) => {
    windowToo ||= !id || windowed.shows(id);
    readSoon(!history);
  };
  const ws = socket = new WebSocket(signin.socketUrl(), signin.protocols());
  ws.onopen = () => { document.body.dataset.socket = "open"; if (columnsRead) again(); tried(); };
  ws.onmessage = (ev) => {
    const m = JSON.parse(ev.data);
    side.seen(m);
    if (m.t === "taskchange") { again(m.id, m.history); scheduled.changed(m); }
    else if (m.t === "layout") { sessionsCame(m.groups ?? []); form.refresh(); }
    else if (m.t === "build") signin.reloadOnce(m.id, () => document.querySelector("dialog[open]"));   // a draft is kept anyway
    else if (m.t === "taskmarks") needs.came(m);
    else if (m.t === "schedules") { scheduled.load(); readSoon(); }   // its tasks and the slots it keeps
    else if (m.t === "taskusage") {
      usage = m.items ?? {};
      slotsCame(m.slots);
      agents.draw();
      for (const c of document.querySelectorAll(".card")) showUsage(c, c.dataset.id);
    }
    else if (m.t === "subscriptions") { readings = m.subscriptions; agents.draw(); side.limits.draw(); }
    else if (m.t === "settings") { meta.scheme = m.page.colorScheme; colors(); }
    else if (m.t === "boardtheme") { meta.theme = m.theme; colors(); }
    else if (m.t === "projects") { clearTimeout(ws.wait); ws.wait = setTimeout(async () => { await loadMeta(); form.refresh(); again(); }, 500); }
  };
  ws.onclose = () => { tried(); delete document.body.dataset.socket; setTimeout(() => listen(true), RETRY); };
}

// the user's own stylesheet (terminum.md AC-19): the last one at once, the newest when it comes
signin.showKeptCss();
signin.loadCss();
await loadMeta();
await Promise.race([new Promise((r) => listen(false, r)), new Promise((r) => setTimeout(r, 3000))]);   // a socket that hangs holds no board
columnsRead = true;
await Promise.all([load(), scheduled.load()]);
address.route();
onIncidents((items) => { incidents = items; draw(); });
const asked = new URLSearchParams(location.search);
if (asked.get("new") === "1") {
  form.open({ session: asked.get("session"), project: asked.get("for"), parent: asked.get("parent") ?? undefined, text: takeSelection() });
  for (const k of ["new", "session", "for", "parent"]) asked.delete(k);
  history.replaceState(null, "", `/kanban/${asked.size ? `?${asked}` : ""}`);
}
