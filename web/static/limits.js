// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// Limits as the board's stripes and the list's widget say them (terminum-dispatcher.md AC-168, AC-304): a
// subscription window's name and level, how it goes against its time (where it stands in its window, and when it
// runs out at the pace it had so far), and whose limits a project in view has. Pure: terminumd's numbers in.

const WEEK = 7 * 24 * 60, DAY = 1440;
const SOON = 600;            // seconds of a window before its pace says anything
const EARLY = 0.03;          // or this part of it, whichever is longer

/** A window's name by its length: 5h, week, month, 1d… */
export function label(minutes) {
  if (minutes === WEEK) return "week";
  if (minutes >= 28 * DAY && minutes <= 31 * DAY) return "month";
  return minutes % DAY === 0 ? `${minutes / DAY}d` : `${Math.round(minutes / 60)}h`;
}

/** A window's use: green under 40%, yellow to 90%, red over it (AC-168). */
export const level = (pct) => (pct > 90 ? "high" : pct >= 40 ? "mid" : "low");

/** How window `w` ({minutes, used, resets_at}), read at `at`, goes at `now` (seconds):
 *  reset: it started anew since; elapsed: the part of its time gone (0 to 1), null when it says no reset;
 *  out: when it is used up at the pace it had from its start to its reading, if that comes before it resets
 *  (never before `now`), else null: it lasts, or too little of it has passed to say. */
export function pace(w, at, now) {
  if (w.resets_at == null) return { reset: false, elapsed: null, out: null };
  if (w.resets_at <= now) return { reset: true, elapsed: null, out: null };
  const len = w.minutes * 60, start = w.resets_at - len, gone = at - start;
  const elapsed = Math.min(1, Math.max(0, (now - start) / len));
  if (w.used >= 100) return { reset: false, elapsed, out: now };
  if (w.used <= 0 || gone < Math.max(SOON, len * EARLY)) return { reset: false, elapsed, out: null };
  const out = at + ((100 - w.used) * gone) / w.used;
  return { reset: false, elapsed, out: out < w.resets_at ? Math.max(out, now) : null };
}

/** Whose limits the list shows (AC-304). With `project` in view: its agents' kinds on the machines they start on,
 *  and its agents that have a limit of their own; with none: the kinds read on this machine. `subs`:
 *  [{kind, host ("" for this machine), reading}], those with windows, and those terminumd said have none (an
 *  account with no limits, a usage command that failed): they say so; `own`: [{agent, bars: [{label, used}]}],
 *  an agent's tokens of the last 7 and 30 days in percent of its limit (AC-143). */
export function limitsOf(project, agents, readings) {
  const mine = project ? agents.filter((a) => a.project === project.id) : [];
  const pairs = project ? mine.map((a) => [a.host ?? "", a.kind]) : Object.keys(readings ?? {}).filter((k) => k !== "hosts").map((k) => ["", k]);
  const seen = new Set(), subs = [];
  for (const [host, kind] of pairs) {
    const key = `${host}\n${kind}`, reading = (host ? readings?.hosts?.[host] : readings)?.[kind];
    if (seen.has(key)) continue;
    seen.add(key);
    if ((reading?.at != null && reading.windows?.length) || reading?.no_limits || reading?.failed) subs.push({ kind, host, reading });
  }
  subs.sort((a, b) => a.host.localeCompare(b.host) || a.kind.localeCompare(b.kind));
  const own = mine.filter((a) => a.week_limit || a.month_limit).map((a) => ({ agent: a,
    bars: [["week", a.spent?.week, a.week_limit], ["month", a.spent?.month, a.month_limit]].filter(([, , limit]) => limit)
      .map(([label, used, limit]) => ({ label, used: ((used ?? 0) / (limit * 1e6)) * 100 })) }));
  return { subs, own };
}
