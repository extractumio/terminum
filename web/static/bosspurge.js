// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// The Boss panel's Purge (terminum-boss.md AC-321): terminumd says how many rows of the journal go, until which day, and
// how many stay; the owner confirms those very rows, or is asked anew. And the links to the journals of deleted projects.
import { bossUrl } from "./bossmenu.js";
import { alertLine, button, countOf, showError } from "./kanbanutil.js";
import { el, part } from "./listparts.js";
import { $, api, dayOf, longDay } from "./msgpage.js";
import { panelUrl } from "./tasklink.js";

const rowsOf = (n) => `${countOf(n)} ${n === 1 ? "row" : "rows"}`;
const day = (at) => longDay(dayOf(new Date(at * 1000)));

/** What terminumd's weighing comes to: what goes, and under it what stays. */
function asks({ rows, until, stay }) {
  const one = rows === 1, goes = rows ? `${rowsOf(rows)} ${one ? "goes" : "go"} for good, up to ${day(until)}, with your remarks on ${one ? "it" : "them"}.` : "No row can go now.";
  const kept = "what has no end yet, what the Boss is still to be told, a remark of yours among it, its answers in your place, the calls you confirmed, when you turned it on and off, and earlier purges";
  return [el("p", null, goes), ...(stay ? [el("p", "msay", `${rowsOf(stay)} ${stay === 1 ? "stays" : "stay"}: ${kept}.`)] : [])];
}

/** The question under `project`'s Purge key. `writing()`: a remark is being written; `done()`: the rows went. */
export function purging(project, writing, done) {
  const box = $("bosspurging"), key = $("bosspurge");
  let turn = 0;                                         // an answer that comes after the question closed is dropped
  function close(focus = true) {
    turn++;
    box.hidden = true;
    box.replaceChildren();
    key.setAttribute("aria-expanded", "false");
    if (focus) key.focus();
  }
  function open(...parts) {
    box.replaceChildren(...parts);
    box.hidden = false;
    key.setAttribute("aria-expanded", "true");
  }
  /** Asks; `refused`: why the last press did not count. */
  async function ask(refused = "") {
    const mine = ++turn, id = project(), error = alertLine(), cancel = button("textkey", "Cancel", () => close());
    showError(error, refused);
    if (writing()) {
      showError(error, "Save or cancel the remark you are writing first.");
      return open(error, part("div", "mtools", cancel));
    }
    let weighed;
    try { weighed = await api(`${bossUrl(id)}/journal/purge`); } catch (e) {
      if (mine !== turn) return;
      showError(error, e.message);
      return open(error, part("div", "mtools", cancel));
    }
    if (mine !== turn) return;
    const go = button("textkey danger", `Purge ${rowsOf(weighed.rows)}`, async () => {
      go.disabled = cancel.disabled = true;
      try { await api(`${bossUrl(id)}/journal/purge`, { method: "POST", body: { last: weighed.last, which: weighed.which } }); } catch (e) {
        if (mine === turn) ask(e.message);              // the numbers as they are now
        return;
      }
      if (mine === turn) close();
      if (id === project()) done();
    });
    open(error, ...asks(weighed), part("div", "mtools", ...(weighed.rows ? [go] : []), cancel));
    cancel.focus();
  }
  key.addEventListener("click", () => (box.hidden ? ask() : close()));
  box.addEventListener("keydown", (e) => { if (e.key === "Escape" && !box.querySelector("button:disabled")) { e.stopPropagation(); close(); } });
  return { close: () => close(false) };
}

/** The `deleted` projects whose rows are still kept, each a link to its journal; the one shown, `project`, is none. */
export function drawDeleted(deleted = [], project) {
  const others = deleted.filter((d) => d.id !== project);
  $("bossdeleted").hidden = !others.length;
  $("bossgone").replaceChildren(...others.map(({ id, name, at }) => {
    const link = el("a", null, name || `Project ${id}`);
    link.href = panelUrl(id);
    return part("li", null, link, el("span", "bosswhen", `last row ${day(at)}`));
  }));
}
