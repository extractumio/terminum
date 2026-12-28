// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// The header (AC-39): the profile's bar beside two lines: the agent's state, the title and the
// pencil; then one line: the pane's folder (its coding agent's, following it: follow.js) with a button that copies its full path, where the
// pane is in tmux (session:window, as tmux names a target), then what runs there (host, program,
// profile, titles). That last part gives way first, then the folder, down to a few letters each.
// In a narrow window a tap on the title slides the buttons aside for 3 s and shows the session's
// full name and path (peek.css).
import { el, pointerKey } from "./listparts.js";
import { agentMark, folderBar, metaLine, shownState, stateIcon } from "./nav.js";
import { icon } from "./icons.js";
import { textForm } from "./render.js";
import { following } from "./follow.js";
import { planPane } from "./planpane.js";
import { showCompactions } from "./compacts.js";

const $ = (id) => document.getElementById(id);
const PEEK = 3000;             // ms the full name and path show
const TABLET = matchMedia("(min-width: 861px) and (pointer: coarse)");   // the folder's Copy a key beside ✎ (layout.css)
const span = (cls, text) => el("span", cls, text);

/** The second line's parts, in order: the folder (and its full path, to copy), the window, the rest;
 *  `follow`: the folder its coding agent works in when it has one of its own (AC-51). */
export function headerParts(group, item, follow = following()) {
  const sub = item.sub ?? [], at = sub.findIndex((p) => /^[~/]/.test(p));
  const session = group.session ?? group.label;   // a host's group names its tmux session apart
  const where = item.index ? `${session}:${item.index}` : session;   // tmux's own target: session:window
  const rest = [...(item.host ? [item.host] : []), ...sub.filter((_, i) => i !== at)];
  if (item.profile) rest.splice(item.host ? 2 : 1, 0, item.profile);   // after the program, before the titles
  if (follow && item.agentDir) return { folder: item.agentFolder || item.agentDir, path: item.agentDir, where, rest: rest.filter(Boolean) };
  return { folder: at >= 0 ? sub[at] : null, path: item.dir || (at >= 0 ? sub[at] : null), where, rest: rest.filter(Boolean) };
}

/** copy(text): the page's Copy (input.js), the selection kept; project(): the shown session's project or null. Returns show(found). */
export function pageHeader({ narrow, copy, renaming, setAgent, send, sid, toChat, tasks, toast, onShown, project }) {
  const plan = planPane({ send, sid, toChat, tasks });   // the shown session's plan (AC-97): its progress here, its pane
  let peeking = 0, shown = null;
  const unpeek = () => { clearTimeout(peeking); peeking = 0; $("bar").classList.remove("peek"); };
  $("curfull").addEventListener("click", unpeek);
  // a coding agent's full-screen TUI (style.css): its why on hover, as a toast on a press (a phone); not the header's own click (the list)
  $("curscreenwhy").addEventListener("click", (e) => { e.stopPropagation(); toast(e.currentTarget.title, 6000); });
  const full = (title, path) => { $("curfull").querySelector(".ft").textContent = title; $("curfull").querySelector(".fp").textContent = path; };
  let last = null;
  function show(found) {
    last = found;
    onShown();                                       // what is said over the terminal follows the pane (AC-132)
    // drawn again with every change of the list: the full name and path stay up, kept current, until another session shows
    if ((found?.item.id ?? null) !== shown) unpeek();
    shown = found?.item.id ?? null;
    $("current").querySelector(".t").textContent = found ? textForm(found.item.title) : "Choose a session";
    $("curstate").replaceChildren(...[found && stateIcon(shownState(found.item))].filter(Boolean));
    setAgent(found?.item.agent ?? null);
    plan.header(found?.item ?? null);
    showCompactions(found?.item ?? null);
    $("current").querySelector(".tline .copydir")?.remove();
    if (!found) { $("cursub").replaceChildren(); $("curbar").replaceChildren(); $("curagent").replaceChildren(); full("", ""); }
    else {
      const { group: g, item: it } = found, { folder, path, where, rest } = headerParts(g, it), parts = [];
      if (folder) {
        const tablet = TABLET.matches, b = pointerKey(el("button", tablet ? "copydir icon" : "copydir")), dir = span("dir", folder);
        b.type = "button";
        b.title = b.ariaLabel = `Copy ${path}`;
        b.append(icon("copy", tablet ? 16 : 13));
        b.addEventListener("click", (e) => { e.stopPropagation(); copy(path); });   // not the header's own click (the list)
        if (tablet) $("current").querySelector(".tline").append(b);   // a key with ✎ and Plan
        parts.push(tablet ? [dir] : [dir, b]);
      }
      parts.push([span("where", where)]);
      if (rest.length) {                             // one part: it gives way as a whole, its words keep the list's colors
        const set = metaLine(rest, !!it.host);
        set.className = "set";
        parts.push([set]);
      }
      $("cursub").replaceChildren(...parts.flatMap((p, i) => (i ? [span("sep", "·"), ...p] : p)));
      $("curbar").replaceChildren(folderBar(it, true, false, project()));   // the list's bar, in its project's color as its row's; still: the list's breathes while it works
      $("curagent").replaceChildren(agentMark(it, 16));
      full(textForm(it.title), path ? (it.host ? `${it.host}:${path}` : path) : "");
    }
    document.title = found ? `${found.item.title} – terminum` : "terminum";
    if (!renaming()) $("rename").hidden = !found;
  }
  show.plan = plan;
  TABLET.addEventListener("change", () => show(last));   // the Copy's place
  // its buttons (✎, Plan, Copy) are theirs; a narrow window's title shows the full name and path (☰ opens the list)
  $("current").onclick = (e) => { if (!e.target.closest("button")) narrow.matches ? show.peek() : $("filter").focus(); };
  /** The full name and path for PEEK ms, the header's buttons slid aside; again: back at once. */
  show.peek = () => {
    if (peeking) return unpeek();
    if ($("current").hidden || !$("curfull").querySelector(".ft").textContent) return;
    $("bar").classList.add("peek");
    peeking = setTimeout(unpeek, PEEK);
  };
  return show;
}
