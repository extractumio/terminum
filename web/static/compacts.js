// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// The shown pane's coding agent's context compactions (terminum-agents.md AC-293): a small dot each in
// the terminal's left gutter, from its bottom corner up; past MOST the column stops growing and its
// title still says how many.
const MOST = 24;

/** Draws the compactions of `item` (a row of the list, or null: none shown). */
export function showCompactions(item) {
  const box = document.getElementById("compacts"), n = item?.compactions ?? 0;
  box.hidden = !n;
  if (box.childElementCount !== Math.min(n, MOST)) box.replaceChildren(...Array.from({ length: Math.min(n, MOST) }, () => document.createElement("i")));
  box.title = box.ariaLabel = n === 1 ? "Context compacted once" : `Context compacted ${n} times`;
}
