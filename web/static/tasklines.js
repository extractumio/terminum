// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// A task that needs a human (terminum-kanban.md AC-117): a line as a waiting agent's, on both pages,
// and how many on Kanban in the page's head: those waiting for a human in yellow, those failed in red. terminumd says which lines are up and keeps which a human
// closed or saw, so every browser shows the same; a line being closed stays hidden while the close goes. A question of a
// project's Boss has its line and its count here too (terminum-boss.md AC-326).
import { bossUrl } from "./bossmenu.js";
import { icon } from "./icons.js";
import { el, iconButton, plural, tagProject } from "./listparts.js";
import { kanbanLinks } from "./sections.js";
import { api } from "./kanbanutil.js";
import { openReport } from "./reportlink.js";
import { forYouUrl } from "./tasklink.js";

/** Lines in `box`; `open(id)` shows a task (its window then says it was seen); `say(text)` tells a refused close;
 *  `project(id)`: the project of that id the page knows, which names a line (terminumd says a task's: AC-117). */
export function taskLines(box, open, say, project = () => null) {
  let last = [], up = new Map();   // the lines due; those shown, each with its element
  const closing = new Set();       // keys sent or kept by terminumd, until its lines leave them out

  function line(l) {
    const c = el("div", "ask taskline");
    c.dataset.task = l.id;
    const go = el("button", "go"), mark = el("span", `state ${l.failed ? "failed" : "waiting"}`);
    go.type = "button";
    mark.append(icon(l.failed ? "triangle-alert" : "circle-help", 14));
    go.append(mark, el("span", "what", l.words));
    // a critical report's line opens the report (terminum-reports.md AC-271), a Boss's question its card
    go.addEventListener("click", () => (l.card ? location.assign(forYouUrl(l.project)) : l.report ? openReport(l.id) : open(l.id)));
    c.append(go, iconButton("x", "x", "Close this line", "Close this line", () => shut(l.id, l.key)));
    return tag(l, c);
  }

  /** The line's project as the page knows it: its dot and name (AC-39), the whole of a cut name in the key's title. */
  function tag(l, c) {
    const full = tagProject(c, l.project ? project(l.project) : null), title = full ? `Open ${l.id} (${full})` : `Open ${l.id}`, go = c.querySelector(".go");
    if (go.title !== title) go.title = title;
    return c;
  }

  /** Told to terminumd, which tells every page: the lines of `id` hidden here meanwhile, back on a refusal. `key`:
   *  the line closed; none: the line the task has now is seen (its window opened). */
  function shut(id, key) {
    const hid = last.filter((l) => l.id === id && (!key || l.key === key) && !closing.has(l.key)).map((l) => l.key);
    if (key && !hid.length) return;
    for (const k of hid) closing.add(k);
    draw();
    const of = last.find((l) => l.id === id), whose = of?.card ? `${bossUrl(of.project)}/cards/${of.card}` : `/api/${of?.report ? "reports" : "tasks"}/${encodeURIComponent(id)}`;
    api(`${whose}/seen`, { method: "POST", body: key ? { key } : {} }).catch((e) => {
      if (!hid.length) return;                    // nothing shown went: the window says its own failures
      for (const k of hid) closing.delete(k);
      draw();
      say(`${id}'s line: ${e.message}`);
    });
  }

  function draw() {
    for (const c of up.values()) c.remove();
    up = new Map(last.filter((l) => !closing.has(l.key)).map((l) => [l, line(l)]));
    box.append(...up.values());
    box.hidden = !box.childElementCount;
  }

  return {
    /** terminumd's `taskmarks`: the lines due, and how many cards wait for a human and how many failed. */
    came(m) {
      last = m.lines ?? [];
      const now = new Set(last.map((l) => l.key));
      for (const k of closing) if (!now.has(k)) closing.delete(k);
      draw();
      for (const a of kanbanLinks()) {
        a.querySelector(".taskneeds")?.remove();
        const badges = el("span", "taskneeds");
        for (const [kind, n, says] of [["waiting", m.waiting, m.waiting === 1 ? "waits for you" : "wait for you"], ["failed", m.failed, "failed"]]) {
          if (!n) continue;
          const b = el("span", `taskneed ${kind}`, n);
          const asked = (kind === "waiting" && m.asked) || 0, tasks = n - asked;
          b.title = `${[tasks && plural(tasks, "task"), asked && plural(asked, "question of a Boss", "questions of a Boss")].filter(Boolean).join(" and ")} ${says}`;
          badges.append(b);
        }
        if (badges.childElementCount) a.append(badges);
      }
    },
    /** The page's projects came or changed: the lines follow in place, as a waiting session's (AC-39). */
    projects() { for (const [l, c] of up) tag(l, c); },
    /** A task's window opened: its line is seen, in every browser. */
    opened(id) { shut(id); },
  };
}
