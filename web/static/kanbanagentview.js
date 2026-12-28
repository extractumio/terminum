// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// An agent's subscription and work (terminum-dispatcher.md AC-168, AC-143, AC-138): two stripes on its rectangle,
// its kind's windows as terminumd last heard them; in its window the same with when each resets, its tokens, and
// each live session with its tasks as links. terminumd's numbers; a window not known, reset or old says so.
import { el } from "./listparts.js";
import { agentMark, agentName } from "./nav.js";
import { agentColor, button, countOf, statusBox, thisMachine } from "./kanbanutil.js";
import { label, level, old } from "./limits.js";

const FINISHED = ["DONE", "FAILED"];

/** An agent's card's bar in its color and its head, its mark and name: the board's rectangle and + Session's tile (AC-142). */
export function agentFace(a, busy = false) {
  const bar = el("span", `pbar${busy ? " busy" : ""}`), head = el("span", "head");
  bar.style.setProperty("--dot", agentColor(a));
  head.append(agentMark({ agent: a.kind }), el("span", "t", a.name));
  return [bar, head];
}

const DAY_TIME = new Intl.DateTimeFormat("en", { weekday: "short", hour: "2-digit", minute: "2-digit", hour12: false });
/** A time as a limit's line says it: "Thu 14:40". */
export const dayTime = (s) => DAY_TIME.format(s * 1000);

/** The rows its stripes show at `now` (seconds): its windows, and a five-hour and a week row when the reading lacks one. */
function rows(reading, now) {
  const got = (reading?.windows ?? []).slice().sort((a, b) => a.minutes - b.minutes);
  const missing = reading?.no_limits ? "no limits" : known(reading) ? "none reported" : "not known";
  const out = got.map((w) => {
    const reset = w.resets_at != null && w.resets_at <= now;
    return { label: label(w.minutes), used: reset ? null : w.used, note: reset ? "reset" : `${Math.round(w.used)}%`, resets: reset ? null : w.resets_at };
  });
  if (!got.some((w) => w.minutes < 1440)) out.unshift({ label: "5h", used: null, note: missing });
  if (!got.some((w) => w.minutes >= 1440)) out.push({ label: "week", used: null, note: missing });
  return out;
}

/** Whether a reading came: terminumd may say only that its usage command failed, or that the account has no limits. */
const known = (reading) => reading?.at != null;
/** What its usage command said when the account has no subscription (an API key, Bedrock, Vertex), as a sentence; none otherwise: a state, not a failure (AC-168). */
const noLimits = (kind, reading) => (reading?.no_limits ? `Its account has no subscription limits (an API key, Bedrock or Vertex), as ${agentName(kind)}'s usage command said ${dayTime(reading.no_limits.at)}.` : "");

/** Why its usage command last failed, as a sentence; none when it did not (AC-168). */
export const failure = (reading) => (reading?.failed ? `Its usage command failed ${dayTime(reading.failed.at)}: ${reading.failed.why}.` : "");

/** The machine a reading of the same account was read on, when not the one it is shown for (AC-292); "" otherwise. */
const elsewhere = (reading) => (reading.from != null ? ` on ${reading.from || thisMachine()}, whose windows say the same account` : "");

/** Where its reading came from and when (AC-168). */
export const whence = (kind, reading) => (reading?.no_limits ? noLimits(kind, reading) : known(reading)
  ? `Read ${dayTime(reading.at)} ${reading.via === "usage" ? `by ${agentName(kind)}'s usage command` : `from a ${agentName(kind)} session`}${elsewhere(reading)}.` : "Not read yet.");

/** Its stripes: on its rectangle, or `full` in its window with when each resets. */
export function stripes(kind, reading, now, full = false) {
  const box = el("span", `agsubs${old(reading, now) ? " stale" : ""}${full ? " full" : ""}`);
  const from = [whence(kind, reading), failure(reading)].join(" ").trim();
  for (const r of rows(reading, now)) {
    const line = el("span", "agsub"), track = el("span", "agtrack"), fill = el("span", "agfill"), pct = r.used ?? 0;
    fill.style.width = `${Math.min(100, pct)}%`;
    track.classList.add(level(pct));
    track.append(fill);
    const words = full && r.resets ? `${r.note} · resets ${dayTime(r.resets)}` : r.note;
    line.append(el("span", "agsublabel", r.label), track, el("span", "agsubpct", words));
    line.title = `${r.label}: ${r.used == null ? r.note : `${r.note} used`}${r.resets ? `, resets ${dayTime(r.resets)}` : ""}; ${from}`;
    box.append(line);
  }
  return box;
}

/** Its last 7 and 30 days (AC-143): of its limit when it has one, else the tokens; past a limit in the danger color. */
function spent(a) {
  const s = a.spent, part = (word, used, limit) => (limit ? `${word} ${Math.round((used / (limit * 1e6)) * 100)}%` : `${word} ${countOf(used)}`);
  const line = el("p", "agspent", `Tokens: ${part("week", s.week, a.week_limit)} · ${part("month", s.month, a.month_limit)}`);
  line.classList.toggle("over", Boolean((a.week_limit && s.week > a.week_limit * 1e6) || (a.month_limit && s.month > a.month_limit * 1e6)));
  line.title = `${s.week.toLocaleString("en")} tokens in 7 days, ${s.month.toLocaleString("en")} in 30, of every project: terminum's own count`;
  return line;
}

/** When a session of its kind says its windows (AC-168). */
export const sessionSays = (kind) => (kind === "codex" ? "when one of its turns ends" : "through a status line running terminum statusline");
/** How a reading comes, when none has. */
export const howTo = (kind) => `${agentName(kind)}'s limits come from its usage command (dispatcher.usageCommands in settings.json), hourly and as its tasks run and end, and from a session ${sessionSays(kind)} (docs/USAGE.md).`;

/** A task as a link: its status and ID, then its title; a press opens its window. */
function taskLink(t, openTask) {
  const li = el("li", "agtask");
  li.append(statusBox(t, openTask), button("linklike", t.title, () => openTask(t.id)));
  return li;
}

/** One session: its project, what it does, Open and Let go; under it what it works on and what it finished. */
function session(s, { projectName, doing, openTask, openSession, letGo }) {
  const li = el("li", "agsession"), head = el("div", "agsesshead");
  head.append(el("span", "agsessname", [projectName(s.project), doing(s)].filter(Boolean).join(" · ")));
  if (s.key) head.append(button(null, "Open session", () => openSession(s.key)));
  if (!s.supervisor) head.append(button(null, "Let go", () => letGo(s, li)));
  li.append(head);
  const list = s.list ?? [];
  for (const [title, tasks] of [["Working on", list.filter((t) => !FINISHED.includes(t.status))], ["Finished, session open", list.filter((t) => FINISHED.includes(t.status))]]) {
    if (!tasks.length) continue;
    const ul = el("ul", "agtasks");
    ul.setAttribute("aria-label", title);
    ul.append(...tasks.map((t) => taskLink(t, openTask)));
    li.append(el("h4", null, title), ul);
  }
  if (!list.length) li.append(el("p", "hint", s.supervisor ? "Supervisor investigation" : "+ Session: no task"));
  return li;
}

/** What its window shows over its settings: `sessions` its live ones; `ctx`: projectName, doing, openTask, openSession, letGo. */
export function agentView(a, reading, sessions, ctx) {
  const now = Date.now() / 1000, box = el("div", "agview");
  box.append(el("h3", null, `${agentName(a.kind)} subscription`), stripes(a.kind, reading, now, true));
  const said = known(reading) ? `${whence(a.kind, reading)} One reading for every ${agentName(a.kind)} agent on ${a.host ?? thisMachine()}.` : reading?.no_limits ? whence(a.kind, reading) : howTo(a.kind);
  box.append(el("p", "hint", said));
  if (reading?.failed) box.append(el("p", "hint agsubfail", failure(reading)));
  box.append(spent(a), el("h3", null, "Sessions"));
  if (!sessions.length) box.append(el("p", "hint", "No live session."));
  else {
    const ul = el("ul", "agsessions");
    ul.append(...sessions.map((s) => session(s, ctx)));
    box.append(ul);
  }
  return box;
}
