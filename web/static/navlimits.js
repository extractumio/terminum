// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// The limits under the session list (terminum-dispatcher.md AC-304): the subscription windows of the machine the
// shown session runs on and, for the project in view, of its agents' kinds on the machines they start on (neither in
// view: this machine's), and its agents' own token limits, side by side where the list has the width. A window is a
// bar, its fill what is used, over a caption: its name, then when it resets; its hover says the percent. A part's
// windows stand in one line. A subscription's head is its mark beside its lines, its name in the hover; a kind with no
// windows says why where its lines would be: its account has no limits, its usage command failed, or the shown
// session's own kind was not read on its machine. With two machines in view each machine's parts stand under its
// name, the agents' own limits after them. Nothing known: nothing shown.
import { el } from "./listparts.js";
import { agentMark, agentName } from "./nav.js";
import { label, level, limitsOf } from "./limits.js";
import { agentColor, api, readMeta, thisMachine } from "./kanbanutil.js";
import { dayTime, failure, old, sessionSays, whence } from "./kanbanagentview.js";

const CLOCK = new Intl.DateTimeFormat("en", { hour: "2-digit", minute: "2-digit", hour12: false });
const WEEKDAY = new Intl.DateTimeFormat("en", { weekday: "short" });
/** A time as the widget has room for it: today's by the clock, a later day's by its day. */
const short = (s, now) => (new Date(s * 1000).toDateString() === new Date(now * 1000).toDateString() ? CLOCK.format(s * 1000) : WEEKDAY.format(s * 1000));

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

/** `part` with its head and its windows in one line, or `said` in their place; `--n`: how many windows, for the room
 *  it asks (navlimits.css). */
function filled(part, head, wins, said = "") {
  part.append(head);
  if (!wins.length) { part.append(el("span", "limsaid", said)); return part; }
  const row = el("div", "limwins");
  row.append(...wins);
  part.style.setProperty("--n", wins.length);
  part.append(row);
  return part;
}

/** A line of parts, side by side while each has its room. */
function lineOf(parts) {
  const row = el("div", "limparts");
  row.append(...parts);
  return row;
}

/** A subscription's window at `now`: what is used and when it resets; its reset time passed: started anew. */
function windowLine(w, now) {
  const name = label(w.minutes);
  if (w.resets_at == null) return line(name, w.used, { title: `${name}: ${Math.round(w.used)}% used.` });
  if (w.resets_at <= now) return line(name, 0, { note: "reset", title: `${name}: it started anew ${dayTime(w.resets_at)}; not read since.` });
  return line(name, w.used, { note: `resets ${short(w.resets_at, now)}`, title: `${name}: ${Math.round(w.used)}% used, resets ${dayTime(w.resets_at)}.` });
}

/** Why a kind has no reading on `host` ("" for this machine), and how one comes. */
const unread = (kind, who, host) => `${who} on ${host || thisMachine()}: not read yet. A ${who} session there says it ${sessionSays(kind)}; its usage command runs there for a pool's ${who} agent${host ? ` that names ${host}` : ""} (docs/USAGE.md).`;

/** `box`: the widget; `inView()`: the project in view, or null; `shown()`: the shown session's machine and agent
 *  ({host, agent}, host "" for this machine), or null (the board's: none); `agents()`: every pool's agents;
 *  `readings()`: terminumd's subscription readings. */
export function navLimits({ box, inView, shown = () => null, agents, readings }) {
  function draw() {
    const p = inView(), here = shown(), now = Date.now() / 1000, { subs, own } = limitsOf(p, agents(), readings(), here);
    const byHost = new Map(), mine = [];   // a machine's parts by its name ("" for this machine), then the agents' own
    for (const s of subs) {
      const windows = s.reading.at != null ? s.reading.windows ?? [] : [], who = agentName(s.kind) ?? s.kind;
      const part = el("div", `limpart marked${windows.length && old(s.reading, now) ? " stale" : ""}`), head = el("div", "limhead"), mark = agentMark({ agent: s.kind }, 12);
      mark.removeAttribute("title");   // the part's hover says more: its name, its machine, its reading
      head.append(mark);
      const on = s.host || thisMachine();
      part.title = windows.length ? `${who}'s subscription on ${on}, read ${dayTime(s.reading.at)}. ${failure(s.reading)}`.trim()
        : s.reading.no_limits ? `${who} on ${on}. ${whence(s.kind, s.reading)}` : s.reading.failed ? `${who} on ${on}. ${failure(s.reading)}` : unread(s.kind, who, s.host);
      byHost.set(s.host, [...(byHost.get(s.host) ?? []), filled(part, head, windows.slice().sort((a, b) => a.minutes - b.minutes).map((w) => windowLine(w, now)), s.reading.no_limits ? "no limits" : "not read")]);
    }
    for (const o of own) {
      const part = el("div", "limpart"), head = el("div", "limhead"), dot = el("span", "limdot");
      dot.style.setProperty("--dot", agentColor(o.agent));
      head.append(dot, el("span", "limwho", o.agent.name), el("span", "limwhere", "tokens"));
      part.title = `${o.agent.name}'s own limits: terminum's count of its tokens in the last 7 and 30 days, of every project`;
      mine.push(filled(part, head, o.bars.map((b) => line(b.label, b.used, { bad: b.used > 100, note: b.used > 100 ? "over" : "", title: `${b.label}: ${Math.round(b.used)}% of its limit` }))));
    }
    box.hidden = !byHost.size && !mine.length;
    if (box.hidden) return box.replaceChildren();
    const head = el("div", "limtitle");
    head.append(el("span", null, "Limits"), el("span", "limscope", (p ? [p.name, here?.host] : [here?.host || thisMachine()]).filter(Boolean).join(" · ")));
    if (byHost.size < 2) return box.replaceChildren(head, lineOf([...byHost.values()].flat().concat(mine)));
    const groups = [...byHost].map(([host, parts]) => {   // else a part's machine is told by the name over its line
      const g = el("div", "limgroup");
      g.append(el("div", "limhost", host || thisMachine()), lineOf(parts));
      return g;
    });
    box.replaceChildren(head, ...groups, ...(mine.length ? [lineOf(mine)] : []));
  }
  setInterval(() => { if (!box.hidden && !document.hidden) draw(); }, 60_000);   // a reset's day becomes its hour, a window passes its reset
  return { draw };
}

/** The session page's: no board here, so the readings are read once at its start, then come by terminumd's
 *  `subscriptions` message (`heard`); the pools (the agents' tokens) at its start and every ten minutes in sight;
 *  the list or the projects changed (`seen`), or another session shown (`draw`): the project in view, or the shown
 *  session's machine or agent, may be another. `shown()`: the shown session's row, or null. A server out of reach: the
 *  list's own state says so, the last numbers stay. */
export function pageLimits({ box, inView, shown }) {
  let agents = [], readings = {}, drawnFor;
  const here = () => { const it = shown(); return it && { host: it.host ?? "", agent: it.agent ?? null }; };
  const w = navLimits({ box, inView, shown: here, agents: () => agents, readings: () => readings });
  const view = () => JSON.stringify([inView() ?? null, here()]);
  const draw = () => { drawnFor = view(); w.draw(); };
  const pools = () => readMeta().then((meta) => { agents = meta.agents ?? []; draw(); }, () => {});
  void pools();
  api("/api/tasks?counts=1&limit=1").then((page) => { readings = page.subscriptions ?? readings; draw(); }, () => {});
  setInterval(() => { if (!document.hidden) void pools(); }, 600_000);
  return { draw,
    /** Every message of terminumd's: a new reading; a layout or the projects, drawn once the page has taken them,
     *  only when what is in view is another or changed (a layout comes at every change of the list). */
    seen(m) {
      if (m.t === "subscriptions") { readings = m.subscriptions ?? {}; draw(); }
      else if (m.t === "layout" || m.t === "projects") queueMicrotask(() => { if (view() !== drawnFor) draw(); });
    } };
}
