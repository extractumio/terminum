// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// The Boss panel's Measure (terminum-boss.md AC-329): what the Boss is judged by, the last 7 and 28 days beside the 28
// before it was first turned on. terminumd counts every number; here they become words. One it has no source for says so,
// and is never a zero; one whose source began within the period says since when.
import { bossUrl } from "./bossmenu.js";
import { countOf, showError } from "./kanbanutil.js";
import { el, part } from "./listparts.js";
import { $, api, dayOf, hours, shortDay } from "./msgpage.js";
import { percent } from "./dashkit.js";

const DAY = 86_400;
const long = (s) => (s >= 2 * DAY ? `${(s / DAY).toFixed(1)} days` : hours(s * 1000));
const tenth = (n) => (n >= 10 ? String(Math.round(n)) : n > 0 && n < 0.05 ? "under 0.1" : String(Math.round(n * 10) / 10));
const none = (words) => ({ words, none: true });
const day = (at) => shortDay(dayOf(new Date(at * 1000)));

/** A number of the days the Boss was on: `a_day`, or what there is where that was under a day. */
const daily = (a_day, count, say, on) => (a_day != null ? { words: say(a_day) } : on ? { words: say(count), more: "so far, in under a day" } : none("The Boss was off"));

/** Each row: its name, what it counts, where its numbers stand in a period, and them in words. */
const ROWS = [
  ["A wait for you, median", "each stay of a task in WAIT FOR HUMAN, up to the period's end", "waits", (w) => (w.count ? { words: long(w.median) } : none("No wait"))],
  ["The longest wait", null, "waits", (w) => (w.count ? { words: long(w.longest) } : none("No wait"))],
  ["Waits over 24 hours", null, "waits", (w) => ({ words: `${w.over_day} of ${w.count}` })],
  ["Its answers in your place", "to a task's question, by a standing rule", "answers", (a) => ({ words: String(a.count) })],
  ["Of them you reversed", null, "answers", (a) => (!a.count ? none("No answer") : { words: a.few ? `${a.reversed} of ${a.count}` : percent(a.reversed / a.count) })],
  ["Its texts within 60 s of your key", "typed into a session where you had just typed on terminum's page: must be none", "texts", (t) => ({ words: `${t.at_a_key} of ${t.count}`, bad: t.at_a_key > 0 })],
  ["Tokens a look", "on average: input, output and what is written to the cache", "looks",
    (l) => (l.counted == null ? none(l.count ? "Not read" : "No look") : { words: countOf(l.counted), more: `and ${countOf(l.cache_read)} read from the cache${l.read < l.count ? `, in ${l.read} of ${l.count} looks` : ""}` })],
  ["Looks a day", null, "looks", (l, p) => daily(l.a_day, l.count, tenth, p.on)],
  ["Its tokens a day", "all its turns, counted as a look's", "spent", (s, p) => daily(s.a_day, s.count, (n) => countOf(Math.round(n)), p.on)],
  ["Their share of the project's", "of its tokens and those of the runs terminum started; sessions you opened are not counted", "spent",
    (s) => (s.share == null ? none("Not known") : { words: s.share > 0 && s.share < 0.01 ? "under 1%" : percent(s.share) })],
];

function cell(p, of, words) {
  const from = p[of], said = from === undefined ? { ...none("–"), title: "There was no Boss then" } : from === null ? { ...none("Not known"), title: "Nothing was recorded of it then" } : words(from, p);
  const td = el("td", said.none ? "none" : said.bad ? "bad" : null, said.words);
  if (said.title) td.title = said.title;
  const more = [said.more, from?.since && `since ${day(from.since)}`].filter(Boolean);
  if (more.length) td.append(el("small", null, more.join(", ")));
  return td;
}

/** A column's head: its days, where it begins later than they do, and how many of them the Boss was on. */
function head(p, words, on_since) {
  const th = part("th", null, words), whole = p.to - p.from;
  th.scope = "col";
  const notes = p.on === undefined ? [`up to ${day(on_since)}`] : [p.from === on_since && `from ${day(on_since)}, its first day`, whole - p.on > DAY / 20 && (p.on ? `on for ${tenth(p.on / DAY)} of its ${tenth(whole / DAY)} days` : "off all this time")].filter(Boolean);
  th.append(...notes.map((n) => el("small", null, n)));
  return th;
}

function table({ on_since, periods, before }) {
  const cols = [...periods, before], names = [...periods.map((p) => `Last ${p.days} days`), `${before.days} days before the Boss`];
  const what = part("th", null, el("span", null, "What is counted"));
  what.scope = "col";
  const rows = ROWS.map(([name, note, of, words]) => {
    const th = part("th", null, name, ...(note ? [el("small", null, note)] : []));
    th.scope = "row";
    return part("tr", null, th, ...cols.map((p) => cell(p, of, words)));
  });
  return part("table", "bossnumbers", part("colgroup", null, ...["", ...cols].map(() => el("col"))),
    part("thead", null, part("tr", null, what, ...cols.map((p, n) => head(p, names[n], on_since)))), part("tbody", null, ...rows));
}

/** The tab of `project`'s panel; `load()` reads it anew and tells `seat` what terminumd says of it. An answer that comes
 *  after a newer reading, or once the tab is not `shown`, is dropped. */
export function measure(project, shown, seat) {
  let shownFor = null, readings = 0;
  async function load() {
    const id = project(), mine = ++readings, late = () => mine !== readings || !shown();
    try {
      const got = await api(`${bossUrl(id)}/measure`);
      if (late()) return;
      showError($("bossmeasureerr"), "");
      seat(got);
      $("bossnumbers").replaceChildren(got.on_since == null ? el("p", "msay", "There is nothing to measure: this project's Boss was never turned on.") : table(got));
      shownFor = id;
    } catch (e) {
      if (late()) return;
      showError($("bossmeasureerr"), `The numbers could not be read: ${e.message}`);
      if (shownFor !== id) $("bossnumbers").replaceChildren();
    }
  }
  return { load };
}
