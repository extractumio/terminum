// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// A project's Boss in the session list (terminum-boss.md AC-318): the first row of its project's group on every page,
// a gold crown, terminumd's words under it with the one press they offer; greyed while the Boss is off, and drawn
// also while it has no pane. What its presses and its menu do: bossmenu.js.
import { icon } from "./icons.js";
import { el, pointerKey } from "./listparts.js";

const CROWNS = {
  boss: { cls: "mgr boss", label: "Boss", title: "Boss: it runs its project for you" },
  manager: { cls: "mgr", label: "Manager", title: "Manager: it runs its project by terminum's tools" },
};

/** The one press a state offers under its words: its label and what bossmenu.js does for it. */
const OFFERS = { stopped: ["Restart", "restart"], off: ["Turn on", "on"] };
/** What a press terminumd's words offer by themselves is called (AC-325). */
const PRESSES = { restart: "Restart" };

/** Whether the Boss is on, its agent running or not starting. */
export const isOn = (boss) => boss.state === "on" || boss.state === "stopped";

/** The project's `rows` with its seat's first, wherever a drag left it. */
export function bossFirst(project, rows) {
  const at = project.boss?.key ? rows.findIndex((it) => it.id === project.boss.key) : -1;
  return at > 0 ? [rows[at], ...rows.slice(0, at), ...rows.slice(at + 1)] : rows;
}

/** The project's rows as the list draws them: the seat's knows it is the Boss's; one with no pane now (off, or being
 *  started) stands with no ID, which nothing shows, moves or closes. */
export function withSeat(project, rows) {
  if (!project.boss) return rows;
  const seat = { title: `${project.name} · Boss`, boss: project.boss };
  if (rows[0] && rows[0].id === project.boss.key) return [{ ...rows[0], ...seat }, ...rows.slice(1)];
  return [{ id: "", agent: "claude", sub: [], ...seat }, ...rows];
}

/** A row's crown: the Boss's, or its project's manager's, terminumd's word (terminum-agents.md AC-174); null: neither. */
export function crownOf(item) {
  const of = item.boss ? CROWNS.boss : item.manager ? CROWNS.manager : null;
  if (!of) return null;
  const crown = el("span", of.cls);
  crown.append(icon("crown", 12));
  crown.title = of.title;
  crown.setAttribute("role", "img");
  crown.setAttribute("aria-label", of.label);
  return crown;
}

/** Under a session's row while a text of its project's Boss waits for it (AC-322). */
export const waitsLine = () => el("p", "bossline", "A Boss's message waits");

/** The seat's row `li` of `project`: its state, and terminumd's words with their press. */
export function dressSeat(li, boss, project) {
  li.classList.add("boss");
  li.classList.toggle("off", !isOn(boss));
  li.dataset.boss = project.id;
  if (!boss.says) return;
  const line = el("p", "bossline" + (boss.state === "stopped" ? " bad" : ""));
  line.append(el("span", null, boss.says));
  const [label, action] = boss.press ? [PRESSES[boss.press], boss.press] : OFFERS[boss.state] ?? [];
  if (label) {
    const key = pointerKey(el("button", "linklike", label));
    key.type = "button";
    key.dataset.bosspress = action;
    line.append(" · ", key);
  }
  li.append(line);
}
