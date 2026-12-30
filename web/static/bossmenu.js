// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// The menu and the presses of a Boss's row (terminum-boss.md AC-318): Restart, Past chapters and Turn off, or Turn on
// while it is off; no Close. Only a signed-in page may press them; a refusal is terminumd's words in a toast.
import { isOn } from "./bossrow.js";
import { askConfirm } from "./dialogs.js";
import { api } from "./kanbanutil.js";
import { when } from "./listparts.js";

/** What a chapter says in the list: its number, by which the Boss's tools name it too, when it ran, why it began, and the
 *  note it left the next one (AC-325). */
export const chapterLine = (c) => `${c.number} · ${when(c.began_at)} – ${c.ended_at ? when(c.ended_at) : "now"} · ${c.cause}${c.note ? `\n${c.note}` : ""}`;
export const NO_CHAPTERS = "No chapter yet: the first begins when its agent starts.";

/** The Boss panel of a project (bosspanel.js). */
export const panelUrl = (project) => `/boss/?project=${encodeURIComponent(project)}`;
/** Its questions to the owner, on it (bosscards.js). */
export const forYouUrl = (project) => `${panelUrl(project)}#foryou`;
/** The path of a project's Boss at terminumd. */
export const bossUrl = (project) => `/api/task-projects/${encodeURIComponent(project)}/boss`;

/** `menu`: the list's menu box (menubox.js); `showText(heading, meta, body, prose)`: a large window of plain text. */
export function bossMenu({ list, projects, menu, showText, say }) {
  const of = (li) => projects().find((p) => p.id === li.dataset.boss && p.boss);
  const tried = async (act) => { try { await act(); } catch (e) { say(e.message); } };
  const press = {
    on: (p) => tried(() => api(bossUrl(p.id), { method: "PUT", body: { on: true } })),
    off: (p) => tried(() => api(bossUrl(p.id), { method: "PUT", body: { on: false } })),
    // a Boss that does not start has nothing to lose; one that runs is asked about, as closing a pane is
    restart: (p) => tried(async () => {
      if (p.boss.state === "on" && !await askConfirm(`Restart the Boss of ${p.name}? Its agent ends at once and a new conversation begins. The old one stays under Past chapters.`, "Restart")) return;
      await api(`${bossUrl(p.id)}/restart`, { method: "POST" });
    }),
    chapters: (p) => tried(async () => {
      const { chapters } = await api(bossUrl(p.id));
      showText(`${p.name} · Boss: past chapters`, "Newest first", chapters.map(chapterLine).join("\n\n") || NO_CHAPTERS, true);
    }),
  };

  function open(li, x, y, byFinger = false) {
    const p = of(li);
    if (!p) return;
    const { button, fill, hide, box } = menu, on = isOn(p.boss);
    const item = (label, action, act) => button(label, action, () => { hide(); act(p); });
    fill(`${p.name} · Boss`,
      on ? item("Restart", "restart", press.restart) : item("Turn on", "bosson", press.on),
      item("Past chapters…", "chapters", press.chapters),
      ...(on ? [document.createElement("hr"), item("Turn off", "bossoff", press.off)] : []));
    box.dataset.for = `boss ${p.id}`;
    menu.open(x, y, byFinger);
  }

  list.addEventListener("click", (e) => {
    const li = e.target.closest("li.boss"), key = e.target.closest("[data-bosspress]");
    if (key) return void press[key.dataset.bosspress](of(li));
    const row = li && e.target.closest(".item");       // with no pane there is nothing to show: its menu
    if (row && !row.dataset.id) { const r = row.getBoundingClientRect(); open(li, r.left + 24, r.bottom); }
  });
  return { open };
}
