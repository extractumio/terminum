// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// The page's toast: a short message at the top, where the eye is, never over an agent's input at
// the bottom: 12 px under the terminal's top (whatever the header's height), under the bookmark bar
// or the Paused chip when one shows there; under the header while the terminal is hidden (a
// phone's Files). Clicks go through it (style.css).
import { underBanners } from "./banners.js";

const $ = (id) => document.getElementById(id);
const GAP = 12;
let timer = 0;

/** Where the toast's top goes in #main, or "" (style.css's) when nothing is laid out. */
function top() {
  const term = $("term"), bar = $("bar");
  const from = term?.offsetParent ? term.offsetTop : bar?.offsetParent ? bar.offsetTop + bar.offsetHeight : null;
  if (from === null) return "";
  const over = ["markbar", "paused"].map($).filter((e) => e && !e.hidden && e.offsetParent);   // the board has neither
  const said = underBanners(0) - ($("main")?.getBoundingClientRect().top ?? 0) + 8;   // what is said over the terminal; a page without #main (the Message history) from its top
  return `${Math.max(from + GAP, said, ...over.map((e) => e.offsetTop + e.offsetHeight + 8))}px`;
}

/** Shows `text` for `ms`. */
export function toast(text, ms = 1800) {
  const el = $("toast");
  el.style.top = top();
  el.textContent = text;
  el.hidden = false;
  if (el.popover) {                                // over an open window: the top layer
    if (el.matches(":popover-open")) el.hidePopover();
    el.showPopover();
  }
  clearTimeout(timer);
  timer = setTimeout(() => { el.hidden = true; if (el.popover) el.hidePopover(); }, ms);
}
