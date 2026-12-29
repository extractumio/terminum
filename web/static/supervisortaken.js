// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// AC-240: what the Supervisor decided without the owner, each with its keys, and its questions that wait on the board.
import { oneAtATime } from "./dialogs.js";
import { $, alertLine, api, button, renderInto, showError, stamp } from "./kanbanutil.js";
import { el } from "./listparts.js";
import { taskUrl } from "./tasklink.js";
import { copyText } from "./touchcopy.js";
import { actions, part } from "./supervisorfields.js";

const idOf = (entry) => `decided-${entry.id}`;

function prose(text, look = "markdown wrap") {
  const box = el("div", look);
  renderInto(box, text, { comment: true });
  return box;
}

/** One key and what happens after it; `act` as terminumd says: its own press, a place to open, words to copy. */
function key(entry, { id, label, next, act, recommended }, press, said) {
  const words = recommended ? `${label} (recommended)` : label;
  const node = act.open ? el("a", "textkey", words) : button("textkey", words, act.copy
    ? async () => { said.textContent = (await copyText(act.copy)).said; }
    : () => press(entry, id));
  if (act.open) node.href = act.open;
  const hint = el("p", "msay wrap", next);
  hint.id = `${idOf(entry)}-${id}`;
  node.setAttribute("aria-describedby", hint.id);
  return part("li", "sv-stack", actions(node), hint);
}

function row(entry, press) {
  const { title, happened, decided, keys, chosen, chosen_at, came, gone, at } = entry;
  const said = el("p", "msay"), error = alertLine();
  said.setAttribute("role", "status");
  const panel = part("details", "sv-panel",
    el("summary", "sv-touch", `${title} · ${chosen ? `You chose “${chosen}”` : stamp(at)}`),
    part("div", "sv-stack", prose(happened), prose(decided),
      ...(chosen ? [prose(`${stamp(chosen_at)}: you chose “${chosen}”.${came ? ` ${came}` : ""}`)] : []),
      ...(gone ? [el("p", "wrap", gone)] : []),
      ...(keys.length ? [part("ul", "sv-stack sv-choices", ...keys.map((k) => key(entry, k, press, said)))] : []), said, error));
  panel.id = idOf(entry);
  panel.showError = (words) => showError(error, words);
  return panel;
}

// kept while the page stands, as each refresh draws anew: folded, the open entries, how many More had listed, whose
// press the focus follows
let folded = false, listed = 0, pressed = null;
const open = new Set();

/** The list, its first page as the screen's reading gave it; a press posts, then `refresh` reads the screen again. */
function decided(first, path, refresh) {
  const box = part("div", "sv-stack"), list = part("div", "sv-stack"), error = alertLine(), summary = el("summary", "sv-touch");
  let after = null, count = 0;
  const press = oneAtATime(box, async (entry, id) => {
    const panel = $(idOf(entry));
    panel.showError("");
    try {
      await api(`${path}/decided/${entry.id}`, { method: "POST", body: { key: id } });
      pressed = panel.id;
      await refresh();
    } catch (e) { panel.showError(e.message); }
  });
  const more = button("textkey", "More", oneAtATime(box, async () => {
    const at = count;
    await older();
    list.children[at]?.querySelector("summary").focus();
  }));
  function add(page) {
    for (const entry of page.entries) {
      const panel = row(entry, press);
      panel.open = open.has(panel.id);
      panel.addEventListener("toggle", () => open[panel.open ? "add" : "delete"](panel.id));
      list.append(panel);
    }
    count += page.entries.length;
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
    while (count < wanted && after != null) await older();
    if (pressed) $(pressed)?.querySelector("summary").focus();
    pressed = null;
  }
  add(first);
  box.append(el("p", "msay wrap", "Nobody had to answer these: nothing changed, and the Supervisor went on. Press a key where you want it otherwise."),
    list, error, actions(more));
  const panel = part("details", "sv-panel", summary, box);
  panel.id = "sv-decided";
  panel.open = !folded;
  panel.addEventListener("toggle", () => { folded = !panel.open; });
  requestAnimationFrame(restore);
  return panel;
}

/** AC-240: the two kinds of question that still wait for the owner stand on the board, each linked by its title. */
function waiting(decisions) {
  if (!decisions.length) return null;
  const items = decisions.map(({ task, title }) => {
    const link = el("a", "textkey", `${task} · ${title}`);
    link.href = taskUrl(task);
    return part("li", null, link);
  });
  return part("details", "sv-panel", el("summary", "sv-touch", `Decisions waiting (${items.length})`), part("ul", "sv-stack sv-evidence", ...items));
}

export function decisionCards(data, path, refresh) {
  const taken = data.taken ?? { entries: [], next: null };
  return [waiting(data.decisions ?? []), taken.entries.length ? decided(taken, path, refresh) : null];
}
