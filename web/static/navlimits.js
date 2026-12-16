// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// The limits under the session list (terminum-dispatcher.md AC-304): for the project in view, its agents' kinds'
// subscription windows on the machines they start on (none in view: this machine's), and its agents' own token
// limits. A bar a window: its fill what is used, a tick where the window stands in its time (a fill past the tick
// runs ahead of it), then when it runs out at that pace, or when it resets. Nothing known: nothing shown.
import { el } from "./listparts.js";
import { agentMark, agentName } from "./nav.js";
import { label, level, limitsOf, pace } from "./limits.js";
import { agentColor, api } from "./kanbanutil.js";

const HOUR = 3600, DAY = 24 * HOUR;
const CLOCK = new Intl.DateTimeFormat("en", { hour: "2-digit", minute: "2-digit", hour12: false });
const WEEKDAY = new Intl.DateTimeFormat("en", { weekday: "short" });
const WHOLE = new Intl.DateTimeFormat("en", { weekday: "short", hour: "2-digit", minute: "2-digit", hour12: false });
/** A time as the widget has room for it: today's by the clock, a later day's by its day. */
const short = (s, now) => (new Date(s * 1000).toDateString() === new Date(now * 1000).toDateString() ? CLOCK.format(s * 1000) : WEEKDAY.format(s * 1000));
/** How long: "40 min", "3 h", "2 days". */
const span = (s) => (s < 90 * 60 ? `${Math.max(1, Math.round(s / 60))} min` : s < 2 * DAY ? `${Math.round(s / HOUR)} h` : `${Math.round(s / DAY)} days`);

/** A bar's line: its name, the bar with its fill and tick, the percent, a note. */
function line(name, used, { elapsed = null, note = "", bad = false, title = "" } = {}) {
  const row = el("div", "limrow"), track = el("span", `limtrack ${level(used)}`), fill = el("span", "limfill");
  fill.style.width = `${Math.min(100, Math.max(0, used))}%`;
  track.append(fill);
  if (elapsed != null) {
    const tick = el("span", "limtick");
    tick.style.left = `${elapsed * 100}%`;
    track.append(tick);
  }
  row.append(el("span", "limname", name), track, el("span", "limpct", `${Math.round(used)}%`), el("span", `limnote${bad ? " bad" : ""}`, note));
  row.title = title;
  return row;
}

/** A subscription's window at `now`. */
function windowLine(w, reading, now) {
  const p = pace(w, reading.at, now), name = label(w.minutes);
  if (p.reset) return line(name, 0, { note: "reset", title: `${name}: it started anew ${WHOLE.format(w.resets_at * 1000)}; not read since.` });
  const said = `${name}: ${Math.round(w.used)}% used`, resets = w.resets_at == null ? "" : `, resets ${WHOLE.format(w.resets_at * 1000)}`;
  if (p.out == null) return line(name, w.used, { elapsed: p.elapsed, note: w.resets_at == null ? "" : `resets ${short(w.resets_at, now)}`,
    title: `${said}${resets}${p.elapsed == null ? "" : `. ${Math.round(p.elapsed * 100)}% of its time has passed: at this pace it lasts`}.` });
  const left = p.out - now;
  return line(name, w.used, { elapsed: p.elapsed, bad: true, note: left < 60 ? "used up" : `out ~${short(p.out, now)}`,
    title: `${said}${resets}. ${left < 60 ? "Used up" : `At the pace it had so far it runs out in about ${span(left)} (${WHOLE.format(p.out * 1000)})`}, ${span(w.resets_at - p.out)} before it resets.` });
}

/** `box`: the widget; `inView()`: the project in view, or null; `agents()`: every pool's agents; `readings()`:
 *  terminumd's subscription readings; `machine()`: this machine's name. */
export function navLimits({ box, inView, agents, readings, machine }) {
  function draw() {
    const p = inView(), now = Date.now() / 1000, { subs, own } = limitsOf(p, agents(), readings());
    const parts = [];
    for (const s of subs) {
      const part = el("div", `limpart${now - s.reading.at > HOUR ? " stale" : ""}`), head = el("div", "limhead");
      head.append(agentMark({ agent: s.kind }, 12), el("span", "limwho", agentName(s.kind) ?? s.kind), el("span", "limwhere", s.host || ""));
      const failed = s.reading.failed ? ` Its usage command failed ${WHOLE.format(s.reading.failed.at * 1000)}: ${s.reading.failed.why}.` : "";
      head.title = `${agentName(s.kind) ?? s.kind}'s subscription on ${s.host || machine()}, read ${WHOLE.format(s.reading.at * 1000)}.${failed}`;
      part.append(head, ...s.reading.windows.slice().sort((a, b) => a.minutes - b.minutes).map((w) => windowLine(w, s.reading, now)));
      parts.push(part);
    }
    for (const o of own) {
      const part = el("div", "limpart"), head = el("div", "limhead"), dot = el("span", "limdot");
      dot.style.background = agentColor(o.agent);
      head.append(dot, el("span", "limwho", o.agent.name), el("span", "limwhere", "tokens"));
      head.title = `${o.agent.name}'s own limits: terminum's count of its tokens in the last 7 and 30 days, of every project`;
      part.append(head, ...o.bars.map((b) => line(b.label, b.used, { bad: b.used > 100, note: b.used > 100 ? "over" : "", title: `${b.label}: ${Math.round(b.used)}% of its limit` })));
      parts.push(part);
    }
    box.hidden = !parts.length;
    if (!parts.length) return box.replaceChildren();
    const head = el("div", "limtitle");
    head.append(el("span", null, "Limits"), el("span", "limscope", p ? p.name : machine()));
    box.replaceChildren(head, ...parts);
  }
  setInterval(() => { if (!box.hidden && !document.hidden) draw(); }, 60_000);   // the ticks and forecasts move with the clock
  return { draw };
}

/** The session page's: no board here, so the pools and readings are read at its start and every ten minutes;
 *  terminumd's `subscriptions` message brings a new reading (`heard`), a change of the session shown a redraw. */
export function pageLimits({ box, inView }) {
  let agents = [], readings = {}, machine = "This machine";
  const w = navLimits({ box, inView, agents: () => agents, readings: () => readings, machine: () => machine });
  const read = async () => {
    try {
      const [meta, page] = await Promise.all([api("/api/tasks/meta"), api("/api/tasks?counts=1&limit=1")]);
      agents = meta.agents ?? [];
      machine = meta.machine || machine;
      readings = page.subscriptions ?? readings;
      w.draw();
    } catch { /* the list's own state says a server out of reach; the last numbers stay */ }
  };
  void read();
  setInterval(() => { if (!document.hidden) void read(); }, 600_000);
  return { draw: w.draw, heard(subscriptions) { readings = subscriptions ?? {}; w.draw(); } };
}
