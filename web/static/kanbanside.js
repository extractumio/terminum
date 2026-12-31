// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// The session list on the board, and the session row on a card (terminum-kanban.md AC-134, AC-135):
// the session page's widget, its code and its markup: a press opens the session on its page. Only its
// foot stays there; it shows the projects the board shows.
import { answer } from "./requests.js";
import { sessionDrawer } from "./drawer.js";
import { listTools } from "./listtools.js";
import { colored, el, markedSessions, read, write } from "./listparts.js";
import { findItem, renderNav, row, setTaskMarks } from "./nav.js";
import { listed, showTaskSessions } from "./tasksessions.js";
import { arranged, bindReorder, listOrderer, ordered } from "./reorder.js";
import { rowMenus, saveOrder } from "./rowmenu.js";
import { sessionUrl } from "./tasklink.js";
import { copyText } from "./touchcopy.js";
import { icon } from "./icons.js";
import { navSession } from "./navsession.js";
import { navLimits } from "./navlimits.js";
import { $, DEFAULT, button, say } from "./kanbanutil.js";

let opened = null;                                 // the session a press last opened
const openSession = (key) => { opened = key; location.href = sessionUrl(key); };
const store = { get: (k, d) => read(k) ?? d, set: write };

const copy = async (got) => say((await copyText(got)).said);

/** `chosen()`: the projects shown; a task's mark opens its window by `openTask`; `send(m)`: to terminumd;
 *  `newSession(p)`: + Session, a session of an agent in project `p` (terminum-dispatcher.md AC-142); `project(id)`: the
 *  board's project of that id; `agents()`: every pool's agents, `readings()`: the subscriptions' readings, for the list's limits
 *  of the one project shown, else this machine's (terminum-dispatcher.md AC-304). */
export function boardSessions({ chosen, openTask, send, narrow, newSession, project, agents, readings }) {
  const st = { groups: [], projects: [], listOrder: [] };
  const list = $("sessions"), collapsed = new Set(store.get("collapsed", []));   // the session page's: one list, one memory
  const marks = new Map();
  let drawn = "", lastLines = 0;
  const drawnGroups = () => ordered(listed(st.groups, null), store.get("groupOrder", []));
  const item = (id) => findItem(st.groups, id)?.item ?? null;
  const clone = (it) => send({ t: "clone", id: it.id });
  const tools = listTools({ send, store, groups: () => st.groups, projects: () => st.projects });
  const orderList = listOrderer(st, () => arranged(drawnGroups(), st.projects, st.listOrder).map((p) => p.id), send, () => draw(true));
  const menus = rowMenus({ list, send, item, projects: () => st.projects, clone, orderList, lastLines: () => lastLines, copy, say,
    groups: () => listed(st.groups, null),
    keepFolded: (from, to) => { if (collapsed.has(from)) { collapsed.add(to); store.set("collapsed", [...collapsed]); } } });
  // + Session: the list head's, for the one project shown, else a menu of them; a phone's (no head key) under the
  // project's sessions, while it is the one project shown
  const inView = () => (chosen().length === 1 ? project(chosen()[0]) ?? null : null);   // the one project shown: the user's choice, so + Session asks no project
  navSession({ inView, menu: menus.sessionMenu, start: newSession });
  const adhoc = button("textkey narrow-only", "Session", () => newSession(inView()));
  Object.assign(adhoc, { id: "adhocsession", title: "A session of an agent in this project, no task" });
  adhoc.setAttribute("aria-label", "New session");
  adhoc.prepend(icon("plus", 14));
  const reorder = bindReorder(list, (kind, parent, ids) => {
    if (kind === "part") orderList(ids);
    else saveOrder(send, parent, ids);
  }, () => draw(true), menus.held);

  function draw(anew = false) {
    if (reorder.busy()) { if (anew) drawn = ""; return; }   // a press or a drag is on it: drawn when that is over
    const picked = chosen(), marked = markedSessions(marks.values());
    const now = JSON.stringify([st.projects, st.listOrder, picked, [...collapsed], $("filter").value, [...marked]]);   // terminumd sends a layout only when it differs
    if (!anew && now === drawn) return;
    drawn = now;
    renderNav(list, drawnGroups(), null, $("filter").value, (id) => (item(id) ? openSession(id) : false), collapsed, toggle, marked, tools.hostMenu, copy, tools.importTmux, {
      projects: st.projects, order: st.listOrder, onClone: clone, onProjectNew: (p, last) => menus.newInProject(p, last?.id),
      onGroupNew: (g, last) => (last ? clone(last) : send({ t: "new", group: g.wid })), onProjectMenu: menus.headMenu, onProjectRename: menus.rename,
      onGroupMenu: menus.groupMenu, onMore: menus.moreTasks, agentNotice: tools.agentNotice, onReconnect: tools.reconnect, onTask: openTask, empty: "No sessions here.",
      show: (project) => !picked.length || picked.includes(project ? project.id : DEFAULT),
      boardShown: picked.length === 1 ? picked[0] : null });   // the project the board shows alone: no key to it
    adhoc.hidden = picked.length !== 1;
    list.append(adhoc);
  }

  function toggle(key) {
    if (!collapsed.delete(key)) collapsed.add(key);
    store.set("collapsed", [...collapsed]);
    draw();
  }

  sessionDrawer({ narrow, store, drawNav: () => draw(), hiddenKey: "board.sessionsHidden" });
  // the row's Plan: its pane is on the session page
  document.addEventListener("planopen", () => { if (opened) location.href = sessionUrl(opened, "plan"); });

  /** What terminumd says for the list. */
  function seen(m) {
    if (answer(m)) return;
    menus.seen(m);
    tools.seen(m);
    switch (m.t) {
      case "layout": st.groups = m.groups ?? []; tools.layoutCame(st.groups); draw(true); return;
      case "projects": st.projects = m.items ?? []; st.listOrder = m.order ?? []; draw(); document.dispatchEvent(new Event("projectsheard")); return;
      case "taskmarks": setTaskMarks(m); draw(true); return;
      case "marks": marks.clear(); for (const i of m.items ?? []) marks.set(i.id, i); draw(); return;
      case "mark": marks.set(m.item.id, m.item); draw(); return;
      case "unmark": marks.delete(m.id); draw(); return;
      case "settings": lastLines = m.page?.lastLines ?? 0; if (showTaskSessions(m.page?.taskSessions)) draw(true); return;
      case "note": say(m.msg); return;
      case "error": if (m.msg) say(m.msg); return;
    }
  }
  /** Asked as the list's own menu asks. */
  const deleteProject = (id) => { const p = st.projects.find((x) => x.id === id); if (p) menus.deleteProject(p); };
  const limits = navLimits({ box: $("navlimits"), inView, agents, readings });
  return { draw, seen, deleteProject, limits };
}

/** A card's strip: its session's own row and what the agent says it does now; `project` colors its bar. */
export function sessionStrip(item, project) {
  const strip = el("ul", "csession");
  const li = row(item, null, openSession, false, false, new Map(), { project: colored(project) ? project : null });
  if (item.plan?.doing && !item.plan.stale) {
    const doing = el("span", "cdoing", item.plan.doing);
    doing.title = item.plan.doing;
    li.querySelector(".txt").append(doing);
  }
  strip.append(li);
  strip.addEventListener("click", (e) => e.stopPropagation());   // the session, not the task's window
  return strip;
}
