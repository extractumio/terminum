// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// A report's words as its pane shows and passes them on (terminum-reports.md AC-268, AC-270): pure, no page.
// A routine's result names its type in an Outcome section (terminum-schedules.md AC-162), which terminumd reads as
// its type (reports/sources.rs kind_of); the type stands as the label beside the title, so the pane does not show
// that word again in the body.

const TYPED = ["ok", "attention", "failed"];       // the types an Outcome's word gives (kind_of)
const TASK_BODY_MOST = 20000;                      // characters of a body Create task copies: the rest is the report's, by its ID
const FENCE = /^ {0,3}(`{3,}|~{3,})/;
// a line as terminumd reads a section's heading (tasks/closeout.rs head, after_name): past Markdown's marks
const MARKS = /^[#*_\-+>\s]*(?:\d+[.)][#*_\-+>\s]*)?/;
const headOf = (line) => line.replace(MARKS, "").trimEnd();
const isHtml = (body) => /^\s*(<!doctype html|<html)/i.test(body);
/** What follows "Outcome" on its heading's line ("" when nothing), or null when `line` heads no Outcome section. */
function afterOutcome(line) {
  const h = headOf(line);
  return /^outcome(?=$|[:*_])/i.test(h) ? h.slice(7).replace(/^[:*_ ]+/, "") : null;
}

/** `body` without the Outcome's line and its type's word `kind`, wherever terminumd found them: a heading
 *  ("## Outcome", "## Outcome: attention") or a label ("Outcome: attention", "**Outcome:** attention"), the word on its
 *  line or the next (a list item's too). Words after the type's and a separator ("attention: the queue is paused")
 *  stay in its place. A Markdown body only; an Outcome naming no type, or saying more after it, stays whole. */
export function withoutOutcome(body, kind) {
  if (!TYPED.includes(kind) || isHtml(body) || !/outcome/i.test(body)) return body;
  const lines = body.split("\n");
  let fence = null, at = -1, said = null;
  for (let i = 0; i < lines.length && at < 0; i++) {
    const f = FENCE.exec(lines[i]);
    if (f && (!fence || f[1][0] === fence[0] && f[1].length >= fence.length)) { fence = fence ? null : f[1]; continue; }
    if (!fence && (said = afterOutcome(lines[i])) !== null) at = i;
  }
  if (at < 0) return body;
  let wordAt = at;
  if (!said) {
    wordAt = lines.findIndex((l, i) => i > at && l.trim());
    if (wordAt < 0) return body;
    said = headOf(lines[wordAt]);
  }
  // the type's word, then nothing or a separator and more words; "Attention needed for…" is no such word
  const word = /^[*_`]*([A-Za-z]+)[*_`]*(?:\s*$|\s*[.:;,—–-][*_`\s]*)/.exec(said);
  if (!word || word[1].toLowerCase() !== kind) return body;
  const rest = said.slice(word[0].length).trim();
  const blankSeam = !rest && !lines[at - 1]?.trim() && !lines[wordAt + 1]?.trim();   // one blank line where it stood, not two
  const kept = [...lines.slice(0, at), ...(rest ? [rest] : []), ...lines.slice(wordAt + (blankSeam ? 2 : 1))];
  return kept.join("\n").replace(/^\n+/, "");
}

/** The new-task window's title and text from report `r` (Create task): room above for the human's own words, then
 *  the report by its ID (a key that opens it, AC-273) and its title, then its body as the pane shows it: a Markdown
 *  body up to 20,000 characters, an HTML document by its summary alone. */
export function taskOf(r) {
  let body = isHtml(r.body ?? "") ? r.summary ?? "" : withoutOutcome(r.body ?? "", r.kind).trim();
  if (body.length > TASK_BODY_MOST) body = `${body.slice(0, TASK_BODY_MOST)}\n\n… (cut here: the whole of it is ${r.id})`;
  return { title: r.title, text: `\n\n---\n\nFrom report ${r.id}: ${r.title}\n\n${body}\n` };
}

/** The first prompt of a new session asked about report `id` (Ask): the human's words, then fixed words naming the
 *  report by its ID only, as a dropped task's ID is (terminum-dispatcher.md AC-204); never the report's own text. */
export function askWords(id, text) {
  return `${text.trim()}\n\nThis is about report ${id}: read it by execute_tool("get_report", {"id": "${id}"}), and answer below it by execute_tool("append_to_report", {"id": "${id}", "text": ...}).`;
}
