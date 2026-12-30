// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// The Boss panel's For you (terminum-boss.md AC-326): each question the Boss asks its owner, open first, in the shape of an
// agent's question: what it is about, why a person decides, what the Boss recommends, the other options, what happens
// with no answer. One press answers, or the owner's own words; what is typed goes with either. Then the answered ones.
import { bossUrl } from "./bossmenu.js";
import { alertLine, button, onSend, showError, stamp } from "./kanbanutil.js";
import { el, part } from "./listparts.js";
import { $, api } from "./msgpage.js";

/** What is typed on a card and not sent, by its ID; kept while the page is open, over a list read anew and an answer of
 *  another browser's. */
const typed = new Map();
let drawn = "";

const labelled = (label, text) => part("div", "bossasks", el("h4", null, label), el("p", "bosstext", text));

/** An open card. `answered(list)`: the cards as they stand after an answer; `again()`: read anew. */
function open(project, card, answered, again) {
  const box = el("article", "bossrow bosscard"), error = alertLine(), keys = [];
  box.dataset.card = card.id;
  const field = Object.assign(el("textarea", "field"), { rows: 3, value: typed.get(card.id) ?? "", placeholder: "Your own words" });
  field.setAttribute("aria-label", `Your answer to card ${card.id}`);
  const busy = (on) => { for (const key of keys) key.disabled = on; field.readOnly = on; if (!on) mine(); };
  /** `chosen`: the option's words; what is typed goes under them. */
  const send = async (chosen = "") => {
    const answer = [chosen, field.value.trim()].filter(Boolean).join("\n\n");
    if (!answer || field.readOnly) return;
    busy(true);
    showError(error, "");
    try {
      const got = await api(`${bossUrl(project)}/cards/${card.id}`, { method: "POST", body: { answer } });
      typed.delete(card.id);
      answered(got.cards);
    } catch (e) {
      busy(false);
      showError(error, e.message);
      if (e.message.includes("already")) { typed.set(card.id, answer); again(); }       // another browser's: this one stands beside it
    }
  };
  const key = (cls, words, chosen, name) => {
    const k = button(cls, words, () => send(chosen));
    k.setAttribute("aria-label", name);
    keys.push(k);
    return k;
  };
  const own = key("textkey", "Send", "", `Send your own words on card ${card.id}`);
  function mine() { own.disabled = !field.value.trim(); }
  field.addEventListener("input", () => { typed.set(card.id, field.value); mine(); });
  onSend(field, () => send());
  mine();
  const others = card.options.map((words) => part("li", "bosschoice", el("p", "bosstext", words), key("textkey", "Choose this", words, `Choose: ${words}`)));
  box.append(part("div", "bossline1", el("strong", null, `Card ${card.id}`), el("span", "bosswhen", stamp(card.at))),
    el("p", "bossabout", card.about), labelled("Why you", card.why_you),
    part("div", "bosschoice first", labelled("The Boss recommends", card.recommended), key("textkey primary", "Take it", `As you recommend: ${card.recommended}`, "Take what the Boss recommends")),
    ...(others.length ? [part("div", "bossasks", el("h4", null, "Or"), part("ul", "bossoptions", ...others))] : []),
    el("p", "msay", card.default_at ? `With no answer by ${stamp(card.default_at)} the Boss goes on with what it recommends.` : "It waits for your answer, however long."),
    part("div", "bossform", field, error, part("div", "mtools", own)));
  return box;
}

const unsent = (card) => typed.get(card.id)?.trim() ?? "";

const closed = (card) => part("article", "bossrow", part("div", "bossline1", el("strong", null, `Card ${card.id}`), el("span", "bosswhen", `answered ${stamp(card.answered_at)}`)),
  el("p", "bossabout", card.about), part("div", "bossremark", el("p", "msay", "You"), el("p", "bosstext", card.answer)),
  ...(unsent(card) ? [labelled("Not sent: it was answered before, from another page", unsent(card))] : []));

/** The part of `project`'s panel; `load()` reads it anew. A list that says what is shown already is not drawn again. */
export function forYou(project) {
  function draw(cards) {
    const now = JSON.stringify([project(), cards]);
    if (now === drawn) return;
    drawn = now;
    const [asked, over] = [cards.filter((c) => c.answer === null), cards.filter((c) => c.answer !== null)];
    $("bosscards").replaceChildren(...(asked.length ? asked.map((c) => open(project(), c, draw, load)) : [el("p", "msay", "Nothing waits for you.")]));
    $("bossanswered").hidden = !over.length;
    if (over.some(unsent)) $("bossanswered").open = true;
    $("bosspast").replaceChildren(...over.map(closed));
  }
  async function load() {
    const id = project();
    try {
      const { cards } = await api(`${bossUrl(id)}/cards`);
      if (id !== project()) return;
      showError($("bosscarderr"), "");
      draw(cards);
    } catch (e) { showError($("bosscarderr"), `The questions could not be read: ${e.message}`); }
  }
  return { load };
}
