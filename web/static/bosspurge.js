// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// The Boss panel's Purge (terminum-boss.md AC-321): terminumd says how many rows of the journal go, until which day, and
// how many stay; the owner confirms those very rows, or is asked anew. And the links to the journals of deleted projects.
import { bossUrl } from "./bossmenu.js";
import { alertLine, button, showError } from "./kanbanutil.js";
import { el, part } from "./listparts.js";
import { $, api, dayOf, longDay } from "./msgpage.js";
import { panelUrl } from "./tasklink.js";

const rowsOf = (n) => `${n.toLocaleString("en-US")} ${n === 1 ? "row" : "rows"}`;
const day = (at) => longDay(dayOf(new Date(at * 1000)));

/** What terminumd's weighing comes to: what goes, and under it what stays. */
function asks({ rows, until, stay }) {
  const one = rows === 1, goes = rows ? `${rowsOf(rows)} ${one ? "goes" : "go"} for good, up to ${day(until)}, with your remarks on ${one ? "it" : "them"}.` : "No row can go now.";
  const kept = "what has no end yet, what the Boss is still to be told, a remark of yours among it, its answers in your place, the calls you confirmed, when you turned it on and off, and earlier purges";
  return [el("p", null, goes), ...(stay ? [el("p", "msay", `${rowsOf(stay)} ${stay === 1 ? "stays" : "stay"}: ${kept}.`)] : [])];
}

/** The question under the Purge key, of `project()`'s journal. `writing()`: a remark is being written, which a purge could
 *  take with its row; `done()`: the rows went. While a purge is under way the question stands, so its refusal is seen. */
export function purging(project, writing, done) {
  const box = $("bosspurging"), key = $("bosspurge");
  let turn = 0, of = null, going = false;                // an answer that comes after the question closed is dropped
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
    const mine = ++turn, id = of = project(), error = alertLine(), cancel = button("textkey", "Cancel", () => close());
    const cannot = (why) => {
      showError(error, why);
      open(error, part("div", "mtools", cancel));
    };
    if (writing()) return cannot("Save or cancel the remark you are writing first; All shows its row.");
    let weighed;
    try { weighed = await api(`${bossUrl(id)}/journal/purge`); } catch (e) {
      if (mine === turn) cannot(e.message);
      return;
    }
    if (mine !== turn) return;
    showError(error, refused);
    const go = button("textkey danger", `Purge ${rowsOf(weighed.rows)}`, async () => {
      going = go.disabled = cancel.disabled = true;
      let why = "";
      try { await api(`${bossUrl(id)}/journal/purge`, { method: "POST", body: { last: weighed.last, which: weighed.which } }); } catch (e) { why = e.message; }
      going = false;
      if (why && id === project()) return ask(why);      // the numbers as they are now
      if (why) return cannot(`The project you left: ${why}`);
      close(document.activeElement === document.body || box.contains(document.activeElement));
      if (id === project()) done();
    });
    const says = part("div", "bossasks", ...asks(weighed));
    says.id = "bosspurgesays";
    for (const k of [go, cancel]) k.setAttribute("aria-describedby", says.id);
    open(error, says, part("div", "mtools", ...(weighed.rows ? [go] : []), cancel));
    cancel.focus();
  }
  key.addEventListener("click", () => { if (!going) box.hidden ? ask() : close(); });
  box.addEventListener("keydown", (e) => { if (e.key === "Escape" && !going) { e.stopPropagation(); close(); } });
  return {
    /** Another project is shown: a question about the last one's rows closes. */
    moved: () => { if (!going && !box.hidden && of !== project()) close(false); },
    /** Whether a remark may begin: the question closes for it, but not a purge under way. */
    gaveWay: () => { if (!going && !box.hidden) close(false); return !going; },
  };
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
