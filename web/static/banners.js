// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// The banners over the terminal (#status: an error, #stall: a server that does not answer,
// #sized: a size another screen chose): one line of text and an × that puts it away until it says
// something new. `key`: what it is about (a counter's seconds are no news).
import { icon } from "./icons.js";

const $ = (id) => document.getElementById(id);

/** A banner's ×: an icon key (controls.css) that calls `onClick`. */
export function closeButton(label, onClick) {
  const x = document.createElement("button");
  x.type = "button";
  x.className = "x";
  x.setAttribute("aria-label", label);
  x.append(icon("x", 16));
  x.onclick = onClick;
  return x;
}

/** The lowest edge of what is said over the terminal (#over), no higher than `top`. */
export const underBanners = (top) => Math.max(top, ...[...document.querySelectorAll("#over > .banner")].filter((b) => !b.hidden).map((b) => b.getBoundingClientRect().bottom));

/** Shows `text` in banner `id`, or hides it (empty text: what it said is over). */
export function banner(id, text, key = text) {
  const el = $(id);
  if (!text) { el.hidden = true; delete el.dataset.away; return; }
  if (el.dataset.away === key) return;            // put away: until it says something else
  delete el.dataset.away;                       // the next message ends the old dismissal
  let line = el.querySelector(":scope > span");
  if (!line) {
    line = document.createElement("span");
    el.replaceChildren(line, closeButton("Close", () => { el.dataset.away = el.dataset.key; el.hidden = true; }));
  }
  el.dataset.key = key;
  line.textContent = text;
  el.hidden = false;
}

// AC-208. Only Codex's own review screens and named MCP failures. Never include a
// command from the pane in the advice, or take an inactive hook for a failed server.
function setupHint(rows) {
  if (!rows.some(({ txt }) => /needs? review|MCP client for `terminum`|• terminum: failed/.test(txt))) return "";
  const lines = rows.map(({ txt }) => txt.trim());
  if (lines.includes("Hooks need review") && lines.some((s) => /^(?:› )?1\. Review hooks$/.test(s)))
    return "Choose “Review hooks” or open /hooks later. Verify each Terminum command before trusting it for session status. Check tools with /mcp.";
  if (lines.some((s) => /^(?:⚠ )?\d+ hooks? needs? review before /.test(s))) {
    if (lines.some((s) => /^t trust all · enter review(?: ·|$)/.test(s)))
      return "Press Enter to inspect each hook. Here, t trusts all hooks, including those from other apps.";
    if (lines.some((s) => s.startsWith("t trust ·")))
      return "Check the full path and command. Press t only if you trust this hook. Terminum hooks report session status.";
  }
  for (let i = lines.length - 1; i >= 0; i--) {
    const s = lines[i];
    if (/^• terminum: connected\b/.test(s)) break;
    if (/^• terminum: failed\b/.test(s) || (s.includes("MCP client for") &&
        /^(?:⚠ )?MCP client for `terminum` (?:failed to start|timed out)\b/.test(s + " " + lines[i + 1])))
      return "Terminum MCP failed to start. Check /mcp verbose in Codex to troubleshoot plans and board tools.";
  }
  return "";
}

let currentHint = "";
export function codexNotice(view, gate) {
  const hint = view?.agent === "codex" && !gate.holding() ? setupHint(view.screen) : "";
  if (hint === currentHint) return;
  currentHint = hint;
  banner("codexnotice", hint);
}
