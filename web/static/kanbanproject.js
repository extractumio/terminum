// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// A project's window (terminum-kanban.md AC-139): a new empty one, or one to change: its name, server,
// folder (typed, or chosen in its picker), the letters of its tasks' IDs (AC-148), the language its agents write
// in on the board (terminum-dispatcher.md AC-166), the template its agents write tasks by (AC-145), Auto-Dispatch
// (AC-170), memory limits, integration (terminum-integration.md AC-186) and the Boss (terminum-boss.md AC-318), the pool's keys beside them. The bar's
// cog opens it for the one project shown. terminumd checks what is kept and says what is wrong.
import { oneAtATime } from "./dialogs.js";
import { bossWindow } from "./kanbanboss.js";
import { ciPanel } from "./kanbanci.js";
import { folderPicker } from "./kanbanfolder.js";
import { integrationWindow } from "./kanbanintegration.js";
import { supervisorWindow } from "./kanbansupervisor.js";
import { $, DEFAULT, api, fillSelect, hostOptions, oneProject, say as toast } from "./kanbanutil.js";

/** `agents`: the agents' section; `archived`: its Archived list (AC-118); `auto`: Auto-Dispatch's tab (kanbanauto.js);
 *  `deleteProject(id)`: asks, as the session list's menu does; `chosen(id)`: a project just made is shown;
 *  `shownProjects()`: the projects the board shows. */
export function projectWindow({ getMeta, reload, agents, archived, auto, deleteProject, chosen, shownProjects }) {
  const box = $("projectbox"), picker = folderPicker(), integration = integrationWindow({ getMeta });
  const supervisor = supervisorWindow({ getMeta }), ci = ciPanel(box), boss = bossWindow(box);
  let shown = null;

  const say = (text) => { $("projecterror").textContent = text; $("projecterror").hidden = !text; };
  /** The template its agents write tasks by: its own, else the default (AC-145). */
  const templateOf = (p) => p?.template ?? getMeta().task_template ?? "";
  /** A number field: empty is none. */
  const numberOrNull = (id) => ($(id).value === "" ? null : Number($(id).value));

  /** Its memory limits (terminum-dispatcher.md AC-128), a tab: empty goes by the global ones; 0 turns one off. */
  function openLimits(project) {
    const { projects, limits: all = [], global_limits: global } = getMeta();
    const now = all.find((l) => l.project === project);
    $("limitsfor").textContent = `For ${projects.find((p) => p.id === project)?.name ?? project}; empty goes by the global one, 0 turns one off.`;
    $("limitwarn").placeholder = `${global.warn} (global)`;
    $("limitend").placeholder = `${global.end} (global)`;
    $("limitwarn").value = now?.warn ?? "";
    $("limitend").value = now?.end ?? "";
    $("limitserror").hidden = true;
    const kept = async (body) => {
      try {
        await api(`/api/task-projects/${project}/limits`, { method: "PUT", body });
        toast("Memory limits kept");
        await reload();
      } catch (e) { $("limitserror").textContent = e.message; $("limitserror").hidden = false; }
    };
    $("limitsok").onclick = () => kept({ warn: numberOrNull("limitwarn"), end: numberOrNull("limitend") });
    $("limitsglobal").onclick = () => kept({ warn: null, end: null });
  }

  /** The window's tabs (General, Agents, Auto-Dispatch, CI/CD, Integration, Boss, Supervisor, Memory limits, Archived): one shown, each filled as it is
   *  chosen; a new project has General alone. Done and Delete are General's. */
  const tabs = [...$("projecttabs").querySelectorAll("[role=tab]")], panels = [...box.querySelectorAll(".projpanel")];
  function show(tab) {
    for (const t of tabs) t.setAttribute("aria-selected", String(t.dataset.tab === tab));
    for (const p of panels) p.hidden = p.dataset.tab !== tab;
    const general = tab === "general";
    // each tab's own keys stand in the window's foot, always in view
    $("projectok").hidden = !general;
    $("autook").hidden = tab !== "auto";
    $("integrationok").hidden = tab !== "integration";
    $("limitsok").hidden = $("limitsglobal").hidden = tab !== "limits";
    $("projectdelete").hidden = !general || !shown || shown.id === DEFAULT;
    if (tab === "ci") ci.open(shown.id);
    else ci.hide();
    if (tab === "auto") auto.fill(shown);
    if (tab === "limits") openLimits(shown.id);
    if (tab === "integration") integration.open(shown.id);
    if (tab === "boss") boss.open(shown.id);
    else boss.hide();
    if (tab === "supervisor") supervisor.open(shown.id);
    else supervisor.hide();
    if (tab === "archived") archived.open(shown);
    if (tab === "agents") drawAgents();
  }
  for (const t of tabs) t.addEventListener("click", () => show(t.dataset.tab));
  /** The folder's field as tall as its path: a long one reads whole, on a phone too (AC-139). */
  const fit = () => { const f = $("projectdir"); f.style.height = "auto"; f.style.height = `${f.scrollHeight}px`; };
  $("projectdir").addEventListener("input", fit);
  const drawAgents = () => {
    const rows = shown ? agents.rows(shown.id) : [];
    $("projectagentlist").replaceChildren(...rows);
    $("projectagentlist").hidden = !rows.length;
  };

  /** `p` to change, as terminumd says it now, none for a new one, on its `tab`. Default's place is fixed: only its limits change. */
  async function open(p = null, tab = "general") {
    if (p) {
      await reload();
      p = getMeta().projects.find((x) => x.id === p.id) ?? p;
    }
    shown = p;
    const real = p?.id !== DEFAULT;
    // its own server stays a choice even when terminumd no longer lists it: a save never moves it unasked
    const hosts = getMeta().hosts, own = p?.host;
    fillSelect($("projecthost"), hostOptions(own && !hosts.includes(own) ? [...hosts, own] : hosts), own ?? "");
    $("projecthost").disabled = !real;               // Default's place is fixed; a project's may move (AC-139)
    $("projectname").value = p?.name ?? "";
    $("projectdir").value = p?.dir ?? "";
    $("projectatonce").value = p?.agent_limit ?? "";
    $("projectprefix").value = p?.prefix ?? "";
    $("projectlanguage").value = p?.language ?? "";
    $("projecttemplate").value = templateOf(p);
    $("projecthead").textContent = p ? p.name : "New project";
    $("projectok").textContent = p ? "Done" : "Create";
    $("projectfields").hidden = !real;
    $("projectnodir").hidden = !p || !real || !!p.dir;      // terminum-dispatcher.md AC-140
    $("projecttabs").hidden = !p;
    say("");
    box.showModal();
    // its tab once the open dialog's style is resolved: a panel shown in the same style pass as a closed dialog's
    // `visibility: hidden` (motion.css, where there is no `overlay`) gives way keeps `hidden` in WebKit for good
    void box.offsetWidth;
    show(p ? tab : "general");
    fit();
    if (real && (!p || tab === "general")) $(p && !p.dir ? "projectdir" : "projectname").focus();
  }

  /** Its letters, language and template, only those changed: a refusal says why and keeps the window. */
  function ownSettings(p) {
    const prefix = $("projectprefix").value.trim().toUpperCase(), template = $("projecttemplate").value;
    const body = {};
    if (prefix && prefix !== (p?.prefix ?? "")) body.prefix = prefix;
    if (template !== templateOf(p)) body.template = template;
    const language = $("projectlanguage").value.trim();
    if (language !== (p?.language ?? "")) body.language = language;
    return body;
  }

  /** Created, the window stays, with the pool's keys; else what changed is kept and it closes. One at a time. */
  const keep = oneAtATime(box, async () => {
    const name = $("projectname").value, dir = $("projectdir").value, host = $("projecthost").value;
    const atOnce = { limit: numberOrNull("projectatonce") };
    try {
      if (shown) {
        await api(`/api/task-projects/${shown.id}/agents-at-once`, { method: "PUT", body: atOnce });   // refused first: nothing else changes
        if (shown.id !== DEFAULT) await api(`/api/task-projects/${shown.id}`, { method: "PATCH", body: { name, dir, ...(host !== (shown.host ?? "") && { host }), ...ownSettings(shown) } });   // the board hears of it
        return box.close();
      }
      // made first, its limit then: refused, the window stays on the new project, saying why
      const own = ownSettings(null);
      const { id } = await api("/api/task-projects", { method: "POST", body: { name, dir, host } });
      await reload();
      chosen(id);
      await open(getMeta().projects.find((p) => p.id === id));
      await api(`/api/task-projects/${id}/agents-at-once`, { method: "PUT", body: atOnce });
      if (Object.keys(own).length) {
        await api(`/api/task-projects/${id}`, { method: "PATCH", body: own });
        await open(getMeta().projects.find((p) => p.id === id));
      }
    } catch (e) { say(e.message); }
  });

  box.addEventListener("close", supervisor.reset);
  box.addEventListener("close", ci.hide);
  box.addEventListener("close", boss.hide);
  $("projectok").addEventListener("click", keep);
  $("autook").addEventListener("click", oneAtATime(box, async () => { if (await auto.save()) box.close(); }));
  /** The bar's cog: the window of the one project shown; several: which one is the human's to say. */
  $("projectcog").addEventListener("click", () => {
    const p = oneProject(shownProjects(), "edit its settings");
    if (p) open(p);
  });
  box.addEventListener("keydown", (e) => {
    if (e.key !== "Enter" || e.isComposing || !e.target.matches("input, #projectdir")) return;
    const tab = e.target.closest(".projpanel")?.dataset.tab;
    if (tab === "general") { e.preventDefault(); keep(); }   // a folder is one line; the template has many
    if (tab === "supervisor") e.preventDefault();            // do not implicitly press Cancel while editing
  });
  $("projectpick").addEventListener("click", () => picker.open($("projecthost").value, $("projectdir").value, (path) => { $("projectdir").value = path; fit(); }));
  $("projectaddagent").addEventListener("click", () => agents.add(shown.id));
  $("projecttemplatereset").addEventListener("click", () => { $("projecttemplate").value = templateOf(null); });
  $("projectdelete").addEventListener("click", () => { box.close(); deleteProject(shown.id); });
  /** What terminumd now says of the pool. */
  const refresh = () => { if (box.open && shown) drawAgents(); };
  /** The window of project `id` on its `tab`, as an address asks (kanbanroute.js). */
  const openId = (id, tab) => {
    const p = getMeta().projects.find((x) => x.id === id);
    if (p) open(p, tabs.some((t) => t.dataset.tab === tab) ? tab : undefined);
    else toast("That project is not on the board any more.");
  };
  return { open, openId, refresh };
}
