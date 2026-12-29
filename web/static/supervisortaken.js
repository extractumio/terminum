// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// AC-240: what the Supervisor decided without the owner, each with its keys, and its questions that wait on the board.
import { oneAtATime } from "./dialogs.js";
import { $, alertLine, api, button, renderInto, showError, stamp } from "./kanbanutil.js";
import { el } from "./listparts.js";
import { copyText } from "./touchcopy.js";
import { actions, keptOpen, ownerKeys, part, taskLink } from "./supervisorfields.js";

// kept while the page stands, as each refresh draws anew: the open entries, how many More had listed, whose press the
// focus follows
const open = new Set();
let listed = 0, pressed = null;

function prose(text) {
  const box = el("div", "markdown wrap");
  renderInto(box, text, { comment: true });
  return box;
}

/** One key and what happens after it; `act` as terminumd says: its own press, a place to open, words to copy. */
function key(panel, { id, label, next, act, recommended }, press, said) {
  const words = recommended ? `${label} (recommended)` : label;
  const node = act.open ? el("a", "textkey", words) : button("textkey", words, act.copy
    ? async () => { said.textContent = (await copyText(act.copy)).said; }
    : () => press(id, next));
  if (act.open) node.href = act.open;
  const hint = el("p", "msay wrap", next);
  hint.id = `${panel.id}-${id}`;
  node.setAttribute("aria-describedby", hint.id);
  return part("li", "sv-stack", actions(node), hint);
}

/** What an open entry shows; `box` holds the whole list, where one press runs at a time. */
function body(panel, entry, path, box, refresh) {
  const { happened, decided, keys, chosen, chosen_at, came, gone } = entry;
  const said = el("p", "msay");
  said.setAttribute("role", "status");
  const { error, press } = ownerKeys(() => { pressed = panel.id; return refresh(); }, box);
  // with what the page said the key does: terminumd refuses one that would do something else by now
  const choose = (id, next) => press(`${path}/decided/${entry.id}`, { key: id, next });
  return part("div", "sv-stack", prose(happened), prose(decided),
    ...(chosen ? [el("p", "wrap", `${stamp(chosen_at)}: you chose “${chosen}”.`)] : []), ...(came ? [prose(came)] : []),
    ...(gone ? [el("p", "wrap", gone)] : []),
    ...(keys.length ? [part("ul", "sv-stack sv-choices", ...keys.map((k) => key(panel, k, choose, said)))] : []), said, error);
}

function row(entry, ...rest) {
  const { id, title, chosen, at } = entry;
  const panel = part("details", "sv-panel", el("summary", "sv-touch", `${title} · ${chosen ? `You chose “${chosen}”` : stamp(at)}`));
  panel.id = `decided-${id}`;
  const draw = () => { if (panel.open && panel.children.length === 1) panel.append(body(panel, entry, ...rest)); };
  panel.open = open.has(panel.id);
  draw();
  panel.addEventListener("toggle", () => {
    open[panel.open ? "add" : "delete"](panel.id);
    draw();
  });
  return panel;
}

/** The list, its first page as the screen's reading gave it; a press posts, then `refresh` reads the screen again. */
function decided(first, path, refresh) {
  const box = part("div", "sv-stack"), list = part("div", "sv-stack"), error = alertLine(), summary = el("summary", "sv-touch");
  let after = null;
  const more = button("textkey", "More", oneAtATime(box, async () => {
    const at = list.children.length;
    await older();
    list.children[at]?.querySelector("summary").focus();
  }));
  function add(page) {
    list.append(...page.entries.map((entry) => row(entry, path, box, refresh)));
    const count = list.children.length;
    listed = Math.max(listed, count);
    after = page.next;
    more.hidden = after == null;
    summary.textContent = `Decided without you (${count}${after == null ? "" : "+"})`;
  }
  async function older() {
    showError(error, "");
    try { add(await api(`${path}/decided?${new URLSearchParams({ before: after })}`)); }
    catch (e) { after = null; showError(error, e.message); }
  }
  /** What More had listed is listed again, and the focus goes back to the entry pressed. */
  async function restore() {
    const wanted = listed;
    while (list.children.length < wanted && after != null) await older();
    if (pressed) $(pressed)?.querySelector("summary").focus();
    pressed = null;
  }
  add(first);
  box.append(el("p", "msay wrap", "Nobody had to answer these: nothing changed, and the Supervisor went on. Press a key where you want it otherwise."),
    list, error, actions(more));
  requestAnimationFrame(restore);
  return keptOpen(part("details", "sv-panel", summary, box), "sv-decided", true);
}

/** AC-240: the two kinds of question that still wait for the owner stand on the board, each linked by its title. */
function waiting(decisions) {
  if (!decisions.length) return null;
  return part("details", "sv-panel", el("summary", "sv-touch", `Decisions waiting (${decisions.length})`),
    part("ul", "sv-stack sv-evidence", ...decisions.map(({ task, title }) => part("li", null, taskLink(task, `${task} · ${title}`)))));
}

export function decisionCards(data, path, refresh) {
  const taken = data.taken ?? { entries: [], next: null };
  return [waiting(data.decisions ?? []), taken.entries.length ? decided(taken, path, refresh) : null];
}
