// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// A report's words as its pane shows and passes them on (terminum-reports.md AC-268, AC-270): pure, no page.
// A routine's result names its type in an Outcome section (terminum-schedules.md AC-162); the type stands as the
// label beside the title, so that section's word is not shown again in the body.

const TYPED = ["ok", "attention", "failed"];       // the types an Outcome's word gives (reports/sources.rs kind_of)
const HEADING = /^ {0,3}(#{1,6})\s+(.*?)\s*#*\s*$/;
const FENCE = /^ {0,3}(```|~~~)/;
const isHtml = (body) => /^\s*(<!doctype html|<html)/i.test(body);

/** `body` without the Outcome section that only names its type `kind`: the heading goes and its type's word with
 *  it; any further words of that section stay where it stood. A Markdown body only; any other type or body as it is. */
export function withoutOutcome(body, kind) {
  if (!TYPED.includes(kind) || isHtml(body)) return body;
  const lines = body.split("\n");
  let fenced = false, start = -1, level = 0, end = lines.length;
  for (let i = 0; i < lines.length; i++) {
    if (FENCE.test(lines[i])) fenced = !fenced;
    const h = !fenced && HEADING.exec(lines[i]);
    if (!h) continue;
    if (start >= 0 && h[1].length <= level) { end = i; break; }
    if (start < 0 && /^outcome$/i.test(h[2].replace(/[*_`]/g, ""))) { start = i; level = h[1].length; }
  }
  if (start < 0) return body;
  const said = lines.slice(start + 1, end).join("\n").trim();
  const word = /^[*_`]*([A-Za-z]+)[*_`.:;,—–\s-]*/.exec(said);
  if (!word || word[1].toLowerCase() !== kind) return body;   // its Outcome says something else: kept whole
  const rest = said.slice(word[0].length).trim();
  return [...lines.slice(0, start), ...(rest ? [rest, ""] : []), ...lines.slice(end)].join("\n").replace(/^\n+/, "");
}

/** The new-task window's title and text from report `r` (Create task): room above for the human's own words, then
 *  the report by its ID (a key that opens it, AC-273), its title and its body as the pane shows it. */
export function taskOf(r) {
  const body = withoutOutcome(r.body ?? "", r.kind).trim();
  return { title: r.title, text: `\n\n---\n\nFrom report ${r.id}: ${r.title}\n\n${body}\n` };
}

/** The first prompt of a new session asked about report `id` (Ask): the human's words, then fixed words naming the
 *  report by its ID only, as a dropped task's ID is (terminum-dispatcher.md AC-204); never the report's own text. */
export function askWords(id, text) {
  return `${text.trim()}\n\nThis is about report ${id}: read it by execute_tool("get_report", {"id": "${id}"}), and answer below it by execute_tool("append_to_report", {"id": "${id}", "text": ...}).`;
}
