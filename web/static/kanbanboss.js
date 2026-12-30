// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// The Boss tab of a project's window (terminum-boss.md AC-318, AC-319): whether a landing on the target reaches
// production, the agent that holds the seat (only those that can), Turn on and Turn off in the window's foot, its
// constitution (bossconstitution.js), its past chapters. Each answer is kept as it is given; terminumd says what stands and what is refused.
import { constitution } from "./bossconstitution.js";
import { NO_CHAPTERS, bossUrl, chapterLine } from "./bossmenu.js";
import { oneAtATime } from "./dialogs.js";
import { el, part } from "./listparts.js";
import { panelUrl } from "./tasklink.js";
import { $, alertLine, api, button, fillSelect, showError, say as toast } from "./kanbanutil.js";

const ANSWERS = [["no", "No", "What lands waits for a release."], ["yes", "Yes", "What lands is live for its users."]];
const FITS = "Claude Code alone can hold the seat: terminum starts it with terminum's tools and nothing else. A change is taken at its next start.";

/** `box`: the project's window. Its panel and its key are made here, before the window counts its panels. */
export function bossWindow(box) {
  const text = el("p", "colempty", "A session of the project that acts for you by terminum's tools alone: it reads its tasks, runs, numbers, sessions and text files, writes tasks and starts them on your agents. It has no shell and changes no file.");
  const state = el("p", "bosssays"), error = alertLine();
  state.setAttribute("role", "status");
  const radios = ANSWERS.map(([value, title, means]) => {
    const input = Object.assign(el("input"), { type: "radio", name: "bossproduction", value });
    return { input, choice: part("label", "choice", input, el("span", "choicetitle", title), el("span", "choicetext", means)) };
  });
  const open_ = el("p", "colempty", "Not answered: it counts as Yes.");
  const lands = el("p", "colempty");                      // what follows of the answer (AC-327)
  const question = part("fieldset", "choicebox", el("legend", null, "Does a landing on the target reach production?"), part("div", "choices", ...radios.map((r) => r.choice)), open_, lands);
  const agent = Object.assign(el("select", "field"), { id: "bossagent" });
  const agentRow = part("label", "fieldrow", "Agent in the seat ", agent, el("span", "colempty", FITS));
  const journal = el("a", "textkey", "Decisions");       // what it did, in the Boss panel
  const list = el("ul"), chapters = part("details", "more", el("summary", null, "Past chapters"), list);
  const laws = constitution(box);
  const fields = part("div", "integrationgroup", question, agentRow, laws.node, chapters);
  const panel = Object.assign(part("section", "projpanel", text, state, part("p", null, journal), fields, error), { id: "bosspanel", hidden: true });
  panel.dataset.tab = "boss";
  panel.setAttribute("role", "tabpanel");
  panel.setAttribute("aria-labelledby", "projectboss");
  $("integrationpanel").after(panel);
  const key = Object.assign(button("", "", () => press()), { id: "bossok", hidden: true });
  $("integrationok").after(key);
  let project = null, shown = null;

  /** What terminumd answered, drawn; the constitution alone waits unsaved, and draws itself. */
  function draw(v) {
    shown = v;
    const row = v.row, says = v.on ? row?.says || "The Boss is on." : v.refused ?? (row?.says || "The Boss is off.");
    state.textContent = says;
    state.classList.toggle("bad", row?.state === "stopped");
    fields.hidden = !!v.refused;
    for (const { input } of radios) input.checked = v.production === (input.value === "yes");
    open_.hidden = v.production !== null;
    lands.textContent = v.production === false ? "The Boss may tell a session to land: nothing holds its work back."
      : v.integration ? "A commit of the Boss's work is held in the integration queue until you release it on the board."
      : "Landings here are not held: turn integration on, or the Boss's sessions land by their own permission.";
    lands.classList.toggle("bad", v.production !== false && !v.integration);
    const fit = v.agents.filter((a) => a.fits);
    fillSelect(agent, [...(v.agent ? [] : [["", fit.length ? "Choose an agent" : "No Claude Code agent in this project"]]), ...fit.map((a) => [a.id, a.name])], v.agent ?? "");
    list.replaceChildren(...(v.chapters.length ? v.chapters.map((c) => el("li", "bosschapter", chapterLine(c))) : [el("li", null, NO_CHAPTERS)]));
    key.textContent = v.on ? "Turn off" : "Turn on";
    key.classList.toggle("primary", !v.on);
    key.hidden = panel.hidden || (!!v.refused && !v.on);  // one that is on can always be turned off
  }

  async function open(id) {
    project = id;
    journal.href = panelUrl(id);
    const first = shown === null;
    if (first) fields.hidden = key.hidden = true;      // until terminumd's answer stands in them
    try {
      const v = await api(bossUrl(id));
      if (project === id && !panel.hidden) draw(v);
    } catch (e) { if (project === id) showError(error, e.message); }
  }

  const keep = async (body, kept) => {
    const id = project;
    showError(error, "");
    try {
      const v = await api(bossUrl(id), { method: "PUT", body });
      if (kept) toast(kept);
      if (project === id && !panel.hidden) draw(v);
    } catch (e) {
      if (project !== id || panel.hidden) return void toast(e.message);   // its tab is gone: another project's stays as it is
      await open(id);                                  // back to what stands
      showError(error, e.message);
    }
  };
  const press = oneAtATime(box, () => keep({ on: !shown.on }));
  for (const { input } of radios) input.addEventListener("change", () => keep({ production: input.value === "yes" }, "Answer kept"));
  agent.addEventListener("change", () => agent.value && keep({ agent: agent.value }, "Agent kept"));
  // the seat's row changed (it started, stopped, ended): the tab says the same
  document.addEventListener("projectsheard", () => { if (box.open && !panel.hidden) open(project); });

  return {
    open(id) { shown = null; showError(error, ""); state.textContent = ""; laws.open(id); return open(id); },
    hide() { key.hidden = true; project = null; },
  };
}
