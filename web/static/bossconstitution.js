// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// The constitution in the Boss tab (terminum-boss.md AC-320): five parts of the owner's text, each terminum's own until
// the owner writes it. terminumd counts the words, keeps what was changed and says what it refuses. What was typed and
// not saved stays with its project while the page is open: a window closed, a tab left or a refusal loses none of it. A
// part another window saved meanwhile shows both texts: neither goes unseen.
import { bossUrl } from "./bossmenu.js";
import { oneAtATime } from "./dialogs.js";
import { expandable } from "./expand.js";
import { el, part } from "./listparts.js";
import { alertLine, api, button, showError, say as toast } from "./kanbanutil.js";

const HINT = "What the Boss goes by. It is kept on this machine, outside the project's folder, and no agent's tool changes it. The Boss reads it as each of its conversations begins: after a save, Restart in its row begins one. A part you leave empty goes back to terminum's text.";

/** `box`: the project's window. */
export function constitution(box) {
  const typed = new Map();                             // a project's parts typed and not saved: key → its text, and the one it was typed `over`
  const list = el("fieldset", "integrationgroup"), count = el("span", "colempty"), error = alertLine();
  count.setAttribute("role", "status");
  list.setAttribute("aria-label", "The constitution's parts");
  const drop = button("textkey", "Discard changes", () => { typed.delete(project); showError(error, ""); draw(); });
  const once = oneAtATime(box, keep);                  // it gives the keys back as they were: what they are now is said after it
  const save = button("textkey", "Save text", async () => { await once(); foot(); });
  const node = part("details", "more", el("summary", null, "Constitution"), el("p", "colempty", HINT), list, error, part("div", "actions", count, drop, save));
  let project = null, held = null;                     // `held`: what terminumd last said of it

  const changed = () => typed.get(project)?.size > 0;
  function foot() {
    save.disabled = !changed();
    drop.hidden = !changed();
    count.textContent = changed() ? "Not saved yet" : `${held.words.toLocaleString("en-US")} of ${held.most.toLocaleString("en-US")} words`;
  }

  function row(p) {
    const own = el("span", null, p.written ? "" : "· terminum's text");
    const field = Object.assign(el("textarea", "field"), { id: `boss-${p.key}`, rows: 8 }), mine = typed.get(project)?.get(p.key);
    field.value = mine?.text ?? p.text;
    field.addEventListener("input", () => {
      const now = typed.get(project) ?? new Map();
      if (field.value === p.text) now.delete(p.key); else now.set(p.key, { text: field.value, over: now.get(p.key)?.over ?? p.text });
      typed.set(project, now);
      foot();
    });
    const label = part("label", null, `${p.title} `, own);
    label.htmlFor = field.id;
    const line = part("div", "fieldrow", label, field);
    expandable(field);
    if (mine && mine.over !== p.text) line.append(...theirs(p));
    return line;
  }

  /** What another window saved of part `p` while another text was typed here. */
  function theirs(p) {
    const text = Object.assign(el("textarea", "field"), { readOnly: true, rows: 4, value: p.text, ariaLabel: `${p.title}, as another window saved it` });
    const take = button("textkey", "Use this one", () => { typed.get(project).delete(p.key); draw(); });
    return [el("p", "colempty", "Another window saved this part meanwhile, as it stands below. Save text puts yours in its place."), text, take];
  }

  function draw() {
    list.replaceChildren(...held.parts.map(row));
    foot();
  }

  async function load(id) {
    const v = await api(`${bossUrl(id)}/constitution`);
    if (project !== id) return;
    held = v;
    draw();
  }

  async function keep() {
    const id = project, parts = Object.fromEntries([...typed.get(id)].map(([key, mine]) => [key, mine.text]));
    showError(error, "");
    try {
      const v = await api(`${bossUrl(id)}/constitution`, { method: "PUT", body: { rev: held.rev, parts } });
      typed.delete(id);
      toast("Constitution saved");
      if (project === id) { held = v; draw(); }
    } catch (e) {
      if (project !== id) return void toast(e.message);
      await load(id).catch(() => {});                  // what stands there now, under what was typed here
      showError(error, e.message);
    }
  }

  return {
    node,
    async open(id) {
      if (project !== id) { node.open = false; list.replaceChildren(); }
      project = id;
      count.textContent = "";
      showError(error, "");
      save.disabled = drop.hidden = true;
      try { await load(id); } catch (e) { if (project === id) showError(error, e.message); }
    },
  };
}
