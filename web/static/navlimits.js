// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// The limits under the session list (terminum-dispatcher.md AC-304): for the project in view, its agents' kinds'
// subscription windows on the machines they start on (none in view: this machine's), and its agents' own token
// limits, side by side where the list has the width. A window is a bar, its fill what is used, over a caption: its
// name, then when it runs out at the pace it had, or when it resets; its hover says the percent and how much of its
// time has passed. A part's windows stand in one line. A subscription's head is its
// mark beside its lines, its name in the hover; with two machines in view each keeps its name and host over its
// lines. A kind with no windows says why in its head: its account has no limits, or its usage command failed.
// Nothing known: nothing shown.
import { el } from "./listparts.js";
import { agentMark, agentName } from "./nav.js";
import { label, level, limitsOf, pace } from "./limits.js";
import { agentColor, api, readMeta, thisMachine } from "./kanbanutil.js";
import { dayTime, failure, whence } from "./kanbanagentview.js";

const HOUR = 3600, DAY = 24 * HOUR;
const CLOCK = new Intl.DateTimeFormat("en", { hour: "2-digit", minute: "2-digit", hour12: false });
const WEEKDAY = new Intl.DateTimeFormat("en", { weekday: "short" });
/** A time as the widget has room for it: today's by the clock, a later day's by its day. */
const short = (s, now) => (new Date(s * 1000).toDateString() === new Date(now * 1000).toDateString() ? CLOCK.format(s * 1000) : WEEKDAY.format(s * 1000));
/** How long: "40 min", "3 h", "2 days". */
const span = (s) => (s < 90 * 60 ? `${Math.max(1, Math.round(s / 60))} min` : s < 2 * DAY ? `${Math.round(s / HOUR)} h` : `${Math.round(s / DAY)} days`);

/** A window: its bar with its fill, under it its name and a note; the percent in its hover. */
function line(name, used, { note = "", bad = false, title = "" } = {}) {
  const row = el("div", "limwin"), cap = el("span", "limcap"), track = el("span", `limtrack ${level(used)}`), fill = el("span", "limfill");
  fill.style.width = `${Math.min(100, Math.max(0, used))}%`;
  track.append(fill);
  cap.append(el("span", "limname", name), el("span", `limnote${bad ? " bad" : ""}`, note));
  row.append(track, cap);
  row.title = title;
  return row;
}

/** `part` with its head and its windows in one line; `--n`: how many, for the room it asks (navlimits.css). */
function filled(part, head, wins) {
  part.append(head);
  if (!wins.length) return part;
  const row = el("div", "limwins");
  row.append(...wins);
  part.style.setProperty("--n", wins.length);
  part.append(row);
  return part;
}

/** A subscription's window at `now`. */
function windowLine(w, reading, now) {
  const p = pace(w, reading.at, now), name = label(w.minutes);
  if (p.reset) return line(name, 0, { note: "reset", title: `${name}: it started anew ${dayTime(w.resets_at)}; not read since.` });
  const said = `${name}: ${Math.round(w.used)}% used`, resets = w.resets_at == null ? "" : `, resets ${dayTime(w.resets_at)}`;
  if (p.out == null) return line(name, w.used, { note: w.resets_at == null ? "" : `resets ${short(w.resets_at, now)}`,
    title: `${said}${resets}${p.elapsed == null ? "" : `. ${Math.round(p.elapsed * 100)}% of its time has passed: at this pace it lasts`}.` });
  const left = p.out - now;
  return line(name, w.used, { bad: true, note: left < 60 ? "used up" : `out ~${short(p.out, now)}`,
    title: `${said}${resets}. ${left < 60 ? "Used up" : `At the pace it had so far it runs out in about ${span(left)} (${dayTime(p.out)})`}, ${span(w.resets_at - p.out)} before it resets.` });
}

/** `box`: the widget; `inView()`: the project in view, or null; `agents()`: every pool's agents; `readings()`:
 *  terminumd's subscription readings. */
export function navLimits({ box, inView, agents, readings }) {
  function draw() {
    const p = inView(), now = Date.now() / 1000, { subs, own } = limitsOf(p, agents(), readings());
    const parts = [], oneHost = new Set(subs.map((s) => s.host)).size < 2;   // else a part's host's name tells it apart
    for (const s of subs) {
      const windows = s.reading.at != null ? s.reading.windows ?? [] : [], who = agentName(s.kind) ?? s.kind;
      const part = el("div", `limpart${windows.length && now - s.reading.at > HOUR ? " stale" : ""}${windows.length && oneHost ? " marked" : ""}`), head = el("div", "limhead");
      head.append(agentMark({ agent: s.kind }, 12), el("span", "limwho", who), el("span", "limwhere", s.host || ""));
      if (!windows.length) head.append(el("span", "limsaid", s.reading.no_limits ? "no limits" : "not read"));
      head.title = windows.length ? `${who}'s subscription on ${s.host || thisMachine()}, read ${dayTime(s.reading.at)}. ${failure(s.reading)}`.trim()
        : `${who} on ${s.host || thisMachine()}. ${s.reading.no_limits ? whence(s.kind, s.reading) : failure(s.reading)}`;
      parts.push(filled(part, head, windows.slice().sort((a, b) => a.minutes - b.minutes).map((w) => windowLine(w, s.reading, now))));
    }
    for (const o of own) {
      const part = el("div", "limpart"), head = el("div", "limhead"), dot = el("span", "limdot");
      dot.style.background = agentColor(o.agent);
      head.append(dot, el("span", "limwho", o.agent.name), el("span", "limwhere", "tokens"));
      head.title = `${o.agent.name}'s own limits: terminum's count of its tokens in the last 7 and 30 days, of every project`;
      parts.push(filled(part, head, o.bars.map((b) => line(b.label, b.used, { bad: b.used > 100, note: b.used > 100 ? "over" : "", title: `${b.label}: ${Math.round(b.used)}% of its limit` }))));
    }
    box.hidden = !parts.length;
    if (!parts.length) return box.replaceChildren();
    const head = el("div", "limtitle");
    head.append(el("span", null, "Limits"), el("span", "limscope", p ? p.name : thisMachine()));
    const row = el("div", "limparts");
    row.append(...parts);
    box.replaceChildren(head, row);
  }
  setInterval(() => { if (!box.hidden && !document.hidden) draw(); }, 60_000);   // the forecasts move with the clock
  return { draw };
}

/** The session page's: no board here, so the readings are read once at its start, then come by terminumd's
 *  `subscriptions` message (`heard`); the pools (the agents' tokens) at its start and every ten minutes in sight;
 *  the list or the projects changed (`seen`), or another session shown (`draw`): the project in view may be another.
 *  A server out of reach: the list's own state says so, the last numbers stay. */
export function pageLimits({ box, inView }) {
  let agents = [], readings = {};
  const w = navLimits({ box, inView, agents: () => agents, readings: () => readings });
  const pools = () => readMeta().then((meta) => { agents = meta.agents ?? []; w.draw(); }, () => {});
  void pools();
  api("/api/tasks?counts=1&limit=1").then((page) => { readings = page.subscriptions ?? readings; w.draw(); }, () => {});
  setInterval(() => { if (!document.hidden) void pools(); }, 600_000);
  return { draw: w.draw,
    /** Every message of terminumd's: a new reading; a layout or the projects, drawn once the page has taken them. */
    seen(m) {
      if (m.t === "subscriptions") { readings = m.subscriptions ?? {}; w.draw(); }
      else if (m.t === "layout" || m.t === "projects") queueMicrotask(w.draw);
    } };
}
