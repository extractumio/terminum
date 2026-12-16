// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// + Session (terminum-dispatcher.md AC-142): a project's agent with no task, its session shown once it opens; the
// agent last used there first, the only one at once. Several are offered as tiles, the board's agent cards, each
// with its kind, effort, slots and command, in a window as wide as they need and centered. The list head's key
// names no project, so with several projects its window says which one and lets it be changed.
import { agentName, metaLine } from "./nav.js";
import { agentFace } from "./kanbanagentview.js";
import { el } from "./listparts.js";
import { sessionUrl } from "./tasklink.js";
import { $, agentsOf, api, say, slotsUsed } from "./kanbanutil.js";

const MOST_ACROSS = 4;                             // tiles on a line: more go to the next, rows kept even

/** An agent's tile: a submit key whose value is its id. */
function tile(a, counted, last) {
  const b = el("button", "item agentcard");
  b.type = "submit";
  b.value = a.id;
  const [bar, head] = agentFace(a), txt = el("span", "txt");
  if (last) head.append(el("small", "aglast", "last used"));
  const used = slotsUsed(counted, a);
  txt.append(head, metaLine([agentName(a.kind), ...(a.effort ? [a.effort] : []), `${used} of ${a.at_once} at once`], false), el("span", "agline", a.command));
  b.append(bar, txt);
  b.title = a.line;                                // the whole command it runs
  return b;
}

/** What + Session can start in project `p` now: {agents, last}, the one last used there first, or {why, fix}: the
 *  words that say why none, and what puts it right ("agents", "folder"; none: only waiting does). */
function offer(p, meta, now) {
  if (!p.dir) return { why: `${p.name} has no folder: set it in its window.`, fix: "folder" };
  const last = meta.last_agents?.[p.id], own = agentsOf(meta, p.id), free = own.filter((a) => !now.full.includes(a.id));
  if (!own.length) return { why: `${p.name} has no agents: add one on the board.`, fix: "agents" };
  if (now.full_projects.includes(p.id)) return { why: `${p.name} is at its limit of agents at once.` };
  if (!free.length) return { why: "Every agent is at its limit." };
  return { agents: [...free.filter((a) => a.id === last), ...free.filter((a) => a.id !== last)], last };
}

/** The window: `p`'s agents as tiles; with `projects` (several), the project is said first and can be changed there,
 *  its agents or why it has none below. {project, agent} for the tile pressed, or null for Cancel, × and Esc. */
function pickAgent(p, projects, meta, now) {
  const box = $("agentpick"), list = $("agentpicklist"), why = $("agentpickwhy"), sel = $("agentpickproject");
  if (box.open) return null;                       // a second press while it stands: one window, one start
  const show = (q) => {
    const o = offer(q, meta, now), agents = o.agents ?? [];
    list.replaceChildren(...agents.map((a) => tile(a, now, a.id === o.last)));
    box.style.setProperty("--across", agents.length ? Math.ceil(agents.length / Math.ceil(agents.length / MOST_ACROSS)) : 1);
    why.textContent = o.why ?? "";
    why.hidden = !o.why;
    return list.firstChild;
  };
  $("agentpicktitle").textContent = projects.length ? "A new session" : `A session in ${p.name}`;
  $("agentpickin").hidden = !projects.length;
  sel.replaceChildren(...projects.map((q) => Object.assign(el("option", "", q.name), { value: q.id, selected: q.id === p.id })));
  const chosen = () => projects.find((q) => String(q.id) === sel.value) ?? p;
  sel.onchange = () => show(chosen());
  const first = show(p);
  box.returnValue = "";
  box.showModal();
  (first ?? sel).focus();
  return new Promise((resolve) => box.addEventListener("close", () => {
    resolve(box.returnValue && box.returnValue !== "cancel" ? { project: chosen(), agent: box.returnValue } : null);
  }, { once: true }));
}

/** `slots()`: who is at a limit; `addAgent(project)`: the agents' window, for a new one of that project; `askFolder(id, words)`: a project with no folder.
 *  The starter: (p, choose) starts in project `p`; `choose` (the list head's key, which names no project itself): with several
 *  projects the window always opens, says the project and lets it be changed (AC-142). */
export function sessionStarter({ getMeta, slots, addAgent, askFolder }) {
  return async (p, choose = false) => {
    const meta = getMeta(), now = slots(), projects = choose && meta.projects?.length > 1 ? meta.projects : [];
    const o = offer(p, meta, now);
    let project = p, agent = o.agents?.length === 1 ? o.agents[0].id : null;
    if (!projects.length && o.why) return o.fix === "folder" ? askFolder(p.id, o.why) : o.fix === "agents" ? addAgent(p.id) : say(o.why);
    if (projects.length || !agent) {
      const picked = await pickAgent(p, projects, meta, now);
      if (!picked) return;
      ({ project, agent } = picked);
    }
    try {
      const { key } = await api(`/api/task-projects/${project.id}/session`, { method: "POST", body: { agent } });
      (meta.last_agents ??= {})[project.id] = agent;
      location.href = sessionUrl(key);
    } catch (e) { say(e.message); }
  };
}
