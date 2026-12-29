// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// A task's window has its own address on the board, /kanban/TERM-7 (terminum-kanban.md AC-133, AC-148): Back closes
// it, a task that is not there is said, a name it had (T-12, its key's start) stands as the one it has now. Another
// page asks for one of the board's other windows by a parameter (tasklink.js), which leaves the address.
import { $, say } from "./kanbanutil.js";
import { takeSelection } from "./tasklink.js";

/** The window another page asked for: a new task's (AC-106), an agent's or a routine's (AC-150), a project's on one of
 *  its tabs (terminum-supervisor.md AC-240). */
export function openAsked({ form, agents, scheduled, project }) {
  const asked = new URLSearchParams(location.search), took = (k) => { const v = asked.get(k); asked.delete(k); return v; };
  const fresh = took("new") === "1", agent = took("agent"), routine = took("routine"), settings = took("settings"), tab = took("tab");
  if (fresh) form.open({ session: took("session"), project: took("for"), parent: took("parent") ?? undefined, text: takeSelection() });
  else if (agent) agents.openId(agent);
  else if (routine) scheduled.openKey(routine);
  else if (settings) project.openId(settings, tab ?? undefined);
  else return;
  history.replaceState(null, "", `/kanban/${asked.size ? `?${asked}` : ""}`);
}

/** The task the address names: terminumd finds it by its ID, one it had or its key's start, or says there is none. */
const addressed = () => /^\/kanban\/([A-Za-z0-9_-]+)$/.exec(location.pathname)?.[1];

/** windowed: kanbanwin.js's window; needs: tasklines.js's lines of tasks that wait. */
export function taskAddress({ windowed, needs }) {
  // a close's own Back lands later (a popstate): a window opened before it stays, at its address
  let backing = false, reopened = null;
  /** Its window has its own address: Back closes it, a task that is not there is said. */
  function openTask(id, push = true) {
    if (backing) reopened = id;
    // one step of Back for the window, whichever tasks it showed
    if (push) history[addressed() ? "replaceState" : "pushState"]({ win: true }, "", `/kanban/${id}${location.search}`);
    needs.opened(id);
    windowed.open(id).then((applied) => {
      if (applied && addressed() === id && windowed.shownId() !== id) history.replaceState(history.state, "", `/kanban/${windowed.shownId()}${location.search}`);
    }, (e) => {
      say(e.message);
      history.replaceState(null, "", `/kanban/${location.search}`);
    });
  }

  async function route() {
    if (backing) {
      const id = reopened ?? ($("taskbox").open ? windowed.shownId() : null);
      backing = false;
      reopened = null;
      if (id) history.pushState({ win: true }, "", `/kanban/${id}${location.search}`);
      return;
    }
    const id = addressed();
    if (id) { if (!windowed.shows(id)) openTask(id, false); return; }
    // Back cancels even an opening read; an edit not saved is asked about and keeps its address if kept.
    if (!await windowed.tryClose()) history.pushState({ win: true }, "", `/kanban/${windowed.shownId()}${location.search}`);
  }
  addEventListener("popstate", route);

  $("taskbox").addEventListener("close", () => {
    if (!addressed()) return;
    if (history.state?.win) { backing = true; history.back(); }
    else history.replaceState(null, "", `/kanban/${location.search}`);
  });
  return { openTask, route };
}
