// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// What the Boss panel lists above its journal until it is over: the texts kept for sessions that cannot take them now,
// each with its Cancel (terminum-boss.md AC-322), and the processes sessions leave running, each mark with its Remove
// (AC-332). terminumd keeps and ends them; the page shows them, and sends the press.
import { bossUrl } from "./bossmenu.js";
import { alertLine, button, showError, stamp } from "./kanbanutil.js";
import { el, part } from "./listparts.js";
import { $, api } from "./msgpage.js";

/** What stands for a `session` until `t.until`, its `lines`, and the key `label`, `aria` in full, that takes it away at
    `path`; refused, it stays and says why. */
function standing(t, lines, [label, aria, path], reload) {
  const box = el("article", "bossrow"), error = alertLine();
  const key = button("textkey", label, async () => {
    key.disabled = true;
    showError(error, "");
    try { await api(path, { method: "DELETE" }); } catch (e) {
      key.disabled = false;
      return showError(error, e.message);
    }
    reload();
  });
  key.setAttribute("aria-label", aria);
  box.append(part("div", "bossline1", el("strong", "bosswhom", t.session), el("span", "bosswhen", `until ${stamp(t.until)}${t.past ? ", which has passed" : ""}`)), ...lines, error, key);
  return box;
}

const text = (t, project) => [[el("p", "bosstyped", t.text), ...(t.reason ? [el("p", "bosswhy", t.reason)] : []), el("p", "msay", `It waits: ${t.why}.`)],
  ["Cancel", `Cancel the text for ${t.session}`, `${bossUrl(project)}/texts/${t.id}`]];

const mark = (m, project) => [[el("p", "bosstext", m.what), el("p", "msay", `${m.runs ? `It holds ${m.runs}` : "Kept by its time alone"}. Marked by ${m.by === "boss" ? "the Boss" : "the session"}.`)],
  ["Remove", `Remove the mark of ${m.session}: ${m.what}`, `${bossUrl(project)}/marks/${m.id}`]];

/** Draws what terminumd answered of `project`: `kept` texts and `expected` processes, a part with none not shown. */
export function drawKept({ kept = [], expected = [] }, project, reload) {
  for (const [section, list, all, of] of [["bosskept", "bosstexts", kept, text], ["bossexpected", "bossmarks", expected, mark]]) {
    $(section).hidden = !all.length;
    $(list).replaceChildren(...all.map((t) => standing(t, ...of(t, project), reload)));
  }
}
