// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// Limits as the board's stripes and the list's widget say them (terminum-dispatcher.md AC-168, AC-304): a
// subscription window's name and level, and whose limits the session and project in view have. Pure: terminumd's numbers in.

const WEEK = 7 * 24 * 60, DAY = 1440;

/** A window's name by its length: 5h, week, month, 1d… */
export function label(minutes) {
  if (minutes === WEEK) return "week";
  if (minutes >= 28 * DAY && minutes <= 31 * DAY) return "month";
  return minutes % DAY === 0 ? `${minutes / DAY}d` : `${Math.round(minutes / 60)}h`;
}

/** A window's use: green under 40%, yellow to 90%, red over it (AC-168). */
export const level = (pct) => (pct > 90 ? "high" : pct >= 40 ? "mid" : "low");

/** Whose limits the list shows (AC-304): the kinds read on the machine of the session shown (`session`: {host ("" for
 *  this machine), agent}), its own agent's kind there even when not read, and, with `project` in view, its agents' kinds
 *  on the machines they start on and its agents that have a limit of their own; neither in view: the kinds read on this
 *  machine. `subs`: [{kind, host, reading}], those with windows, those terminumd said have none (an account with no
 *  limits, a usage command that failed): they say so, and the session's own unread ({}): "not read"; `own`:
 *  [{agent, bars: [{label, used}]}], an agent's tokens of the last 7 and 30 days in percent of its limit (AC-143). */
export function limitsOf(project, agents, readings, session = null) {
  const mine = project ? agents.filter((a) => a.project === project.id) : [];
  const on = (host) => (host ? readings?.hosts?.[host] : readings) ?? {};
  const read = (host) => Object.keys(on(host)).filter((k) => k !== "hosts").map((kind) => [host, kind]);
  const itself = (host, kind) => !!session?.agent && host === session.host && kind === session.agent;
  const pairs = [...(session?.agent ? [[session.host, session.agent]] : []), ...(session || !project ? read(session?.host ?? "") : []), ...mine.map((a) => [a.host ?? "", a.kind])];
  const seen = new Set(), subs = [];
  for (const [host, kind] of pairs) {
    const key = `${host}\n${kind}`, reading = on(host)[kind];
    if (seen.has(key)) continue;
    seen.add(key);
    if ((reading?.at != null && reading.windows?.length) || reading?.no_limits || reading?.failed || itself(host, kind)) subs.push({ kind, host, reading: reading ?? {} });
  }
  subs.sort((a, b) => a.host.localeCompare(b.host) || a.kind.localeCompare(b.kind));
  const own = mine.filter((a) => a.week_limit || a.month_limit).map((a) => ({ agent: a,
    bars: [["week", a.spent?.week, a.week_limit], ["month", a.spent?.month, a.month_limit]].filter(([, , limit]) => limit)
      .map(([label, used, limit]) => ({ label, used: ((used ?? 0) / (limit * 1e6)) * 100 })) }));
  return { subs, own };
}
