// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// The shown pane's coding agent's context compactions (terminum-agents.md AC-293): a small dot each in
// the terminal's left gutter, from its bottom corner up, in fives; past MOST the column stops growing
// and its title still says how many.
import { el } from "./listparts.js";

const MOST = 20;

/** Draws the compactions of `item` (a row of the list, or null: none shown). */
export function showCompactions(item) {
  const box = document.getElementById("compacts"), n = item?.compactions ?? 0, dots = Math.min(n, MOST);
  box.hidden = !n;
  if (!n) return;
  if (box.childElementCount !== dots) box.replaceChildren(...Array.from({ length: dots }, () => el("i")));
  box.title = box.ariaLabel = n === 1 ? "Context compacted once" : `Context compacted ${n} times`;
}
