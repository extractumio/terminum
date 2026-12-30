// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// A card of the Boss's that holds a call (terminum-boss.md AC-333): what it does in words and the call exactly, with Confirm
// and Decline, one press counting; closed, what became of it. The journal shows a confirmed call as exactly.
import { bossUrl } from "./bossmenu.js";
import { alertLine, button, showError, stamp } from "./kanbanutil.js";
import { el, part } from "./listparts.js";
import { api } from "./msgpage.js";

/** How a confirmed call ended, by its row of the journal. */
const ENDS = { done: "Done", partly: "Partly done", refused: "Not run", running: "Under way", unknown: "Outcome not known" };
const UNKNOWN = "terminum stopped while it ran, and does not run it again.";

/** The call itself, as it runs: its tool, and its arguments whole, no character changed (`el` dresses arrows). */
export const exactly = (call) => Object.assign(el("pre", "bosscall"), { textContent: `${call.tool} ${JSON.stringify(call.arguments, null, 2)}` });

const callOf = (act, label) => part("div", "bossasks", el("h4", null, label), el("p", "bosstext", act.says), exactly(act.call));

/** The part of an open card under what it is about. `answered(list)`: the cards as they stand after a press; `again()`: read anew. */
export function pressable(project, card, answered, again) {
  const error = alertLine();
  const key = (cls, words, how, name) => {
    const k = button(cls, words, async () => {
      for (const each of keys) each.disabled = true;
      showError(error, "");
      try { answered((await api(`${bossUrl(project)}/cards/${card.id}/${how}`, { method: "POST", body: {} })).cards); } catch (e) {
        for (const each of keys) each.disabled = false;
        showError(error, e.message);
        again();                              // the press may have counted, or another page's before it
      }
    });
    k.setAttribute("aria-label", name);
    return k;
  };
  const keys = [key("textkey primary", "Confirm", "confirm", `Confirm card ${card.id}: run this call`), key("textkey", "Decline", "decline", `Decline card ${card.id}`)];
  return [callOf(card.act, "What Confirm runs"), el("p", "msay", "Confirm runs it once, as it stands here. Decline, or 7 days with no press, runs nothing, and the Boss is told."), error, part("div", "mtools", ...keys)];
}

/** What became of a closed card's call: the owner's press, or what closed it with none, and how the call ended. */
export function became({ answer, act }) {
  const pressed = ["confirmed", "declined"].includes(act.how), said = act.outcome === "unknown" ? UNKNOWN : act.result;
  const how = pressed ? part("div", "bossremark", el("p", "msay", "You"), el("p", "bosstext", answer)) : el("p", "bosstext", answer);
  return [callOf(act, "Its call"), how, ...(act.outcome ? [part("div", "bossasks", el("p", `bossend ${act.outcome}`, ENDS[act.outcome]), ...(said ? [el("p", "bosstext", said)] : []))] : [])];
}
