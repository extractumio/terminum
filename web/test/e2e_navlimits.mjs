// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// terminum-dispatcher.md AC-304 against a fake terminumd (fake.mjs): under the session list, the limits of the
// shown session's machine and project: its agents' kinds' subscription windows, a bar each with its fill
// and when it resets, and its agents' own token limits; a session on a host: that host's kinds; none in view: this
// machine's kinds; a new reading redraws it; nothing read: nothing shown.
import { check, runningIn, until } from "./check.mjs";
import { drawn, fakeBoard, group, item, LAYOUT, openPage, ORIGIN, PHONE, WIDE } from "./fake.mjs";

const ID = (n) => `tmux:local:terminum:%${n}`, ON_HOST = "tmux:devbox.example:default:%5";
const H = 3600;
const PROJECTS = [{ id: "pa", name: "API", color: 0, host: null, dir: "/workspace/api", members: [ID(1)] },
  { id: "pb", name: "Docs", color: 3, host: "devbox.example", dir: "/workspace/docs", members: [] }];
const AGENTS = [{ id: "a1", project: "pa", name: "Claude", kind: "claude", color: 0, line: "claude", at_once: 2, host: null, spent: { week: 0, month: 0 } },
  { id: "a2", project: "pa", name: "Second Claude", kind: "claude", color: 1, line: "claude", at_once: 1, host: null, week_limit: 40, month_limit: 100, spent: { week: 10e6, month: 118e6 } },
  { id: "a3", project: "pb", name: "Codex", kind: "codex", color: 2, line: "codex", at_once: 1, host: "devbox.example", spent: { week: 0, month: 0 } }];
const json = (r, data) => r.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify(data) });

const shown = (page) => page.evaluate(() => {
  const box = document.getElementById("navlimits"), list = document.getElementById("sessions").getBoundingClientRect(), foot = document.querySelector(".nav-foot").getBoundingClientRect(), r = box.getBoundingClientRect();
  return { hidden: box.hidden || !r.height, line: Math.round(box.querySelector(".limparts")?.getBoundingClientRect().width ?? 0), left: Math.round(box.querySelector(".limparts")?.getBoundingClientRect().left ?? 0), scope: box.querySelector(".limscope")?.textContent, between: r.top >= list.bottom - 1 && r.bottom <= (foot.height ? foot.top + 1 : document.getElementById("nav").getBoundingClientRect().bottom - 8), h: Math.round(r.height),
    titleGap: box.querySelector(".limhost, .limpart") ? Math.round(box.querySelector(".limhost, .limpart").getBoundingClientRect().top - box.querySelector(".limtitle").getBoundingClientRect().bottom) : null,
    hosts: [...box.querySelectorAll(".limhost")].map((h) => h.textContent), inside: [...box.querySelectorAll(".limpart, .limhost, .limsaid")].every((e) => e.getBoundingClientRect().right <= r.right && e.scrollWidth <= e.clientWidth),
    parts: [...box.querySelectorAll(".limpart")].map((p) => ({ top: Math.round(p.getBoundingClientRect().top), left: Math.round(p.getBoundingClientRect().left), right: Math.round(p.getBoundingClientRect().right), who: p.querySelector(".limwho")?.textContent ?? /^(.*?)(?:'s subscription)? on /.exec(p.title)?.[1], where: p.querySelector(".limwhere")?.textContent ?? "", host: p.closest(".limgroup")?.querySelector(".limhost").textContent ?? "", hostTop: Math.round(p.closest(".limgroup")?.querySelector(".limhost").getBoundingClientRect().bottom ?? 0), said: p.querySelector(".limsaid")?.textContent ?? "", saidTop: Math.round(p.querySelector(".limsaid")?.getBoundingClientRect().top ?? 0), tip: p.title, markTip: p.querySelector(".agmark")?.title, dot: ((d) => d && [getComputedStyle(d).backgroundColor, getComputedStyle(d, "::before").width, getComputedStyle(d, "::before").backgroundColor])(p.querySelector(".limdot")), stale: p.classList.contains("stale"), named: !!p.querySelector(".limwho")?.getBoundingClientRect().width, rowTop: p.querySelector(".limwin") ? Math.round(p.querySelector(".limwin").getBoundingClientRect().top - p.getBoundingClientRect().top) : null,
      raised: p.querySelector(".limhead img") && getComputedStyle(p.querySelector(".limhead img")).transform, art: ((i) => i && p.querySelector(".limtrack") && +(i.getBoundingClientRect().top - p.querySelector(".limtrack").getBoundingClientRect().top).toFixed(1))(p.querySelector(".limhead img")), mark: ((m) => ({ top: Math.round(m.top), w: Math.round(m.width), h: Math.round(m.height) }))(p.querySelector(".limhead > :first-child").getBoundingClientRect()), mid: Math.round(p.getBoundingClientRect().top + p.getBoundingClientRect().height / 2),
      rows: [...p.querySelectorAll(".limwin")].map((l) => { const t = l.querySelector(".limtrack");
        return { name: l.querySelector(".limname").textContent, pct: `${/(\d+)%/.exec(l.title)?.[1] ?? 0}%`, pcts: l.querySelectorAll(".limpct").length, trackTop: Math.round(t.getBoundingClientRect().top), capTop: Math.round(l.querySelector(".limcap").getBoundingClientRect().top), under: l.querySelector(".limname").getBoundingClientRect().top >= t.getBoundingClientRect().bottom && Math.round(l.querySelector(".limname").getBoundingClientRect().left) === Math.round(t.getBoundingClientRect().left) && Math.round(l.querySelector(".limnote").getBoundingClientRect().right) === Math.round(t.getBoundingClientRect().right), note: l.querySelector(".limnote").textContent, bad: l.querySelector(".limnote").classList.contains("bad"),
          level: t.className.replace("limtrack ", ""), fill: Math.round(l.querySelector(".limfill").getBoundingClientRect().width / t.getBoundingClientRect().width * 100),
          track: Math.round(t.getBoundingClientRect().width), ticks: l.querySelectorAll(".limtick").length, title: l.title }; }) })) };
});

export async function webNavLimits(browser, name) {
  runningIn(`${name} 1400×900`);
  const at = `(${name})`, now = Math.floor(Date.now() / 1000);
  // Claude Code here: 60% of five hours with 2 of them gone (ahead of its time), 20% of a week half gone
  let subscriptions = { claude: { at: now, via: "session", windows: [{ minutes: 10080, used: 20, resets_at: now + 84 * H }, { minutes: 300, used: 60, resets_at: now + 3 * H }] },
    hosts: { "devbox.example": { codex: { at: now - 3 * H, via: "usage", windows: [{ minutes: 43200, used: 95, resets_at: now - 60 }] } } } };
  const f = await openPage(browser, { device: WIDE });
  const { page } = f;
  await page.route("**/api/tasks/meta", (r) => json(r, { projects: PROJECTS.map(({ members, ...p }) => p), users: [], sessions: [], hosts: [], last_agents: {}, agents: AGENTS, machine: "mac.example" }));
  await page.route("**/api/tasks?*", (r) => json(r, { tasks: [], counts: {}, slots: { agents: {}, full: [], full_projects: [] }, subscriptions }));
  await page.reload();
  await drawn(page);
  f.say({ t: "projects", items: PROJECTS, order: [] });
  const api = await until(async () => (await shown(page)).scope === "API") && await shown(page);
  const [sub, own] = api?.parts ?? [], [five, week] = sub?.rows ?? [];
  check(`AC-304 ${at} the shown session's project: its kind's subscription once for its two agents, between the list and its foot, the shortest window first`,
    api && !api.hidden && api.between && api.parts.length === 2 && sub.who === "Claude Code" && !sub.stale && five.name === "5h" && week.name === "week", JSON.stringify(api));
  check(`AC-304 ${at} compact: a subscription's mark stands beside its first line, its name in the hover alone, Claude Code's drawing (3px down in its file) raised so its top is the bars', its two windows on one line, each name and note under its bar's ends, the percent in the hover; the mark's own hover the part's, not its name alone; an agent's own limits keep its name over them`,
    sub && !sub.named && sub.markTip === sub.tip && /^Claude Code's subscription on mac\.example\. Read \w+ \d\d:\d\d from a Claude Code session\.$/.test(sub.tip) && sub.rowTop === 0 && sub.art < -2.5 && sub.art > -3.5 && five.trackTop === week.trackTop && five.capTop === week.capTop && sub.rows.every((r) => r.under && !r.pcts) && own && own.named && own.rowTop > 8, JSON.stringify([sub?.named, sub?.rowTop, own?.named, own?.rowTop]));
  const laid = (v) => JSON.stringify(v && [v.titleGap, ...v.parts.map((q) => [q.top, q.left, q.right, q.rows.map((r) => r.track)])]);
  // a part is a column of two, the line's 16px gap between them, or the whole line, from the widget's left
  const half = (v, q) => Math.abs((q.right - q.left) - (v.line - 16) / 2) <= 1, whole = (v, q) => Math.abs(v.line - (q.right - q.left)) <= 1 && q.left === v.left;
  const readable = (v) => v.parts.every((q) => q.rows.every((r) => r.track >= 32));
  check(`AC-304 ${at} a narrow list: one part under another, each across the widget, each bar wide enough to read, the title clear of the first`,
    sub && own && own.top > sub.top && api.parts.every((q) => whole(api, q)) && readable(api) && api.titleGap >= 12, JSON.stringify([api?.line, laid(api)]));
  await page.evaluate(() => document.documentElement.style.setProperty("--nav-w", "560px"));
  const wide = await until(async () => { const v = await shown(page); return v.parts[0].right <= v.parts[1].left; }) && await shown(page);
  check(`AC-304 ${at} a list wide enough: the parts side by side on one line, neither over the other, each bar still wide enough to read`,
    wide && wide.parts[0].right <= wide.parts[1].left && readable(wide) && wide.h < api.h, laid(wide));
  check(`AC-304 ${at} side by side: each part half the line, the two columns from the widget's edge to its edge`, wide && wide.parts.every((q) => half(wide, q)) && wide.parts[0].left === wide.left && wide.parts[1].right === wide.left + wide.line, JSON.stringify([wide?.line, laid(wide)]));
  // three parts whose rooms a line of this width holds (124, 124 and 228px with two 16px gaps in 516): two columns still
  const one = (kind, used) => ({ [kind]: { at: now, via: "usage", windows: [{ minutes: 10080, used, resets_at: now + 84 * H }] } });
  f.say({ t: "subscriptions", subscriptions: { ...one("claude", 20), ...one("codex", 40) } });
  const three = await until(async () => (await shown(page)).parts.length === 3) && await shown(page);
  check(`AC-304 ${at} three parts a line could hold: two columns, the third under the first, never three in a line`,
    three && three.parts.every((q) => half(three, q)) && three.parts[0].top === three.parts[1].top && three.parts[2].top > three.parts[0].top && three.parts[0].left === three.left && three.parts[2].left === three.left, JSON.stringify([three?.line, laid(three)]));
  // a one-window part and a two-window one whose rooms one line holds (124 and 228px with a 16px gap in 416), where
  // half the line (200px) is the first's room alone
  f.say({ t: "subscriptions", subscriptions: one("claude", 20) });
  await page.evaluate(() => document.documentElement.style.setProperty("--nav-w", "460px"));
  const mixed = await until(async () => { const v = await shown(page); return v.line === 416 && v.parts.length === 2; }) && await shown(page);
  check(`AC-304 ${at} a part of one window and a part of two that one line could hold, half the line the first's room alone: the first a half, the second the whole line under it, neither between the two widths`,
    mixed && half(mixed, mixed.parts[0]) && mixed.parts[0].left === mixed.left && whole(mixed, mixed.parts[1]) && mixed.parts[1].top > mixed.parts[0].top && mixed.inside && readable(mixed), JSON.stringify([mixed?.line, laid(mixed)]));
  f.say({ t: "subscriptions", subscriptions });
  await until(async () => (await shown(page)).parts[0].rows.length === 2);
  check(`AC-304 ${at} side by side on one grid: a mark in a box of one size from its bars' top, the bars' ends where their captions' are, the two parts' bars at one height`,
    wide && wide.parts[0].mark.w === 14 && wide.parts[0].mark.h === 14 && wide.parts[0].mark.top === wide.parts[0].rows[0].trackTop && wide.parts.every((q) => q.rows.every((r) => r.under)) && wide.parts[0].rows[0].trackTop === wide.parts[1].rows[0].trackTop, JSON.stringify(wide?.parts.map((q) => [q.mark, q.mid, q.rows.map((r) => [r.trackTop, r.capTop, r.under])])));
  await page.evaluate(() => document.documentElement.style.removeProperty("--nav-w"));
  check(`AC-304 ${at} a window used ahead of its time: its fill and yellow, no mark on its bar, still when it resets, by the clock today, no forecast`,
    five && five.pct === "60%" && five.fill === 60 && five.level === "mid" && five.ticks === 0 && !five.bad && /^resets (\d\d:\d\d|[A-Z][a-z]{2})$/.test(five.note) && /^5h: 60% used, resets .*\.$/.test(five.title) && !/out/.test(five.note + five.title), JSON.stringify(five));
  check(`AC-304 ${at} a window that lasts: green, its reset's day`, week && week.pct === "20%" && week.level === "low" && !week.bad && /^resets [A-Z][a-z]{2}$/.test(week.note) && /^week: 20% used, resets /.test(week.title), JSON.stringify(week));
  check(`AC-304 ${at} an agent's own token limits: its name by a round dot of its color, its week and month in percent, one over its limit said so`,
    own && own.who === "Second Claude" && own.where === "tokens" && own.dot[0] === "rgba(0, 0, 0, 0)" && own.dot[1] === "8px" && own.dot[2] !== own.dot[0] && JSON.stringify(own.rows.map((r) => [r.name, r.pct, r.note, r.level])) === '[["week","25%","","low"],["month","118%","over","high"]]' && own.rows[1].fill === 100, JSON.stringify(own));
  // a session in no project: this machine's kinds
  await page.click(`#sessions .item[data-id="${ID(2)}"]`).catch(() => page.click("#sessions .item:nth-of-type(2)"));
  const mac = await until(async () => (await shown(page)).scope === "mac.example") && await shown(page);
  check(`AC-304 ${at} no project in view: this machine's kinds that were read, no agent's own`, mac && mac.parts.length === 1 && mac.parts[0].who === "Claude Code", JSON.stringify(mac));
  // a Claude Code session on a host: that host's kinds, not this machine's; back to a session here: this machine's
  f.say({ t: "layout", groups: [...LAYOUT, group("devbox.example", [item(ON_HOST, "fix", { host: "devbox.example", agent: "claude", sub: ["claude", "~/fix"] })], { host: "devbox.example" })] });
  await until(() => page.evaluate((id) => !!document.querySelector(`#sessions .item[data-id="${id}"]`), ON_HOST));
  await page.click(`#sessions .item[data-id="${ON_HOST}"]`);
  const there = await until(async () => (await shown(page)).scope === "devbox.example") && await shown(page);
  const [unread, codex] = there?.parts ?? [];
  check(`AC-304 ${at} a session on a host: the widget names the host and holds its kinds, none of this machine's, the title's machine not named again; its own agent, not read there, says "not read" with no bar, its hover how a reading comes`,
    there && there.parts.length === 2 && !there.hosts.length && unread.who === "Claude Code" && unread.said === "not read" && !unread.rows.length && /^Claude Code on devbox\.example: not read yet\..*terminum statusline/.test(unread.tip)
      && codex.who === "Codex" && codex.rows[0]?.name === "month", JSON.stringify(there));
  check(`AC-304 ${at} a narrow list, parts of one window: half the line is not their room, so each keeps the whole line`,
    there && codex.top > unread.top && there.parts.every((q) => whole(there, q)), JSON.stringify([there?.line, laid(there)]));
  // that session in API, whose agents start on this machine: two machines in view
  f.say({ t: "projects", items: [{ ...PROJECTS[0], members: [ID(1), ON_HOST] }, PROJECTS[1]], order: [] });
  const two = await until(async () => (await shown(page)).scope === "API · devbox.example") && await shown(page);
  const names = (v) => JSON.stringify(v?.parts.map((q) => [q.host, q.who, q.said || q.rows.map((r) => r.name).join(" ")]));
  check(`AC-304 ${at} parts of two machines in view: each machine's parts under its name, this machine's first, the agents' own limits after them under no machine's name`,
    two && JSON.stringify(two.hosts) === '["mac.example","devbox.example"]'
      && names(two) === '[["mac.example","Claude Code","5h week"],["devbox.example","Claude Code","not read"],["devbox.example","Codex","month"],["","Second Claude","week month"]]', names(two));
  check(`AC-304 ${at} two machines, a narrow list: a machine's name over its parts, one part under another, nothing cut at the widget's edge, the title clear of the first name`,
    two && two.inside && two.titleGap >= 12 && two.titleGap < 16 && two.parts.every((q, i) => q.top >= q.hostTop && (!i || q.top > two.parts[i - 1].top)) && readable(two), laid(two));
  await page.evaluate(() => document.documentElement.style.setProperty("--nav-w", "560px"));
  const twoWide = await until(async () => { const v = await shown(page); return v.parts[1].right <= v.parts[2].left; }) && await shown(page);
  const [, said2, codex2] = twoWide?.parts ?? [];
  check(`AC-304 ${at} two machines, a list wide enough: a machine's parts side by side on its own line, each line from the widget's left, a part with no windows saying why from its neighbor's bars' top, nothing cut`,
    twoWide && twoWide.inside && said2.top === codex2.top && said2.left === twoWide.parts[0].left && twoWide.parts[0].top < said2.top && said2.saidTop === codex2.rows[0].trackTop && readable(twoWide), JSON.stringify([laid(twoWide), said2?.saidTop, codex2?.rows[0]?.trackTop]));
  check(`AC-304 ${at} a part alone on its line: no wider than half the line, in the left column of the two under it, the agents' own as well`,
    twoWide && [twoWide.parts[0], twoWide.parts[3]].every((q) => half(twoWide, q) && q.left === twoWide.left && q.right <= codex2.left) && half(twoWide, said2) && half(twoWide, codex2), JSON.stringify([twoWide?.line, laid(twoWide)]));
  await page.evaluate(() => document.documentElement.style.removeProperty("--nav-w"));
  f.say({ t: "projects", items: PROJECTS, order: [] });
  await page.click(`#sessions .item[data-id="${ID(2)}"]`);
  const back = await until(async () => (await shown(page)).scope === "mac.example") && await shown(page);
  check(`AC-304 ${at} another session shown, on this machine: this machine's again`, back && back.parts.length === 1 && back.parts[0].who === "Claude Code" && !back.parts[0].said, JSON.stringify(back));
  // a new reading comes
  subscriptions = { claude: { at: now - 1.5 * H, via: "usage", windows: [{ minutes: 300, used: 96, resets_at: now + 3 * H }] } };
  f.say({ t: "subscriptions", subscriptions });
  const told = await until(async () => (await shown(page)).parts[0]?.rows[0]?.pct === "96%") && await shown(page);
  check(`AC-304 ${at} terminumd's new reading redraws it: over 90% red; the week its account does not report has no line; an hour and a half old, between two hourly readings, not faded`,
    told && told.parts[0].rows.length === 1 && !told.parts[0].stale && told.parts[0].rows[0].level === "high", JSON.stringify(told));
  // a host's project: its host's reading, old and its window reset since
  f.say({ t: "subscriptions", subscriptions: { hosts: { "devbox.example": { codex: { at: now - 3 * H, via: "usage", windows: [{ minutes: 43200, used: 95, resets_at: now - 60 }] } } } } });
  const none = await until(async () => (await shown(page)).hidden) && await shown(page);
  check(`AC-304 ${at} nothing read for what is in view: nothing shown, no room taken`, none && none.hidden && none.h === 0, JSON.stringify(none));
  f.say({ t: "subscriptions", subscriptions: { claude: { no_limits: { at: now - 60 } }, codex: { failed: { at: now - 60, why: "codex app-server: not signed in" } } } });
  const said = await until(async () => !(await shown(page)).hidden) && await shown(page);
  const [bare, failed] = said?.parts ?? [];
  check(`AC-304 ${at} a kind with no windows says why beside its mark and draws no bar: an account with no limits, a usage command that failed; Claude Code's mark, raised beside bars, in its box's middle beside words`,
    said && said.parts.length === 2 && said.inside && said.parts.every((q) => q.mark.w === 14 && !q.rows.length) && bare.who === "Claude Code" && bare.said === "no limits" && /no subscription limits/.test(bare.tip) && bare.raised === "none"
      && failed.who === "Codex" && failed.said === "not read" && /failed .*not signed in/.test(failed.tip), JSON.stringify(said));
  f.say({ t: "subscriptions", subscriptions: { hosts: { "devbox.example": { codex: { at: now - 3 * H, via: "usage", windows: [{ minutes: 43200, used: 95, resets_at: now - 60 }] } } } } });
  f.say({ t: "projects", items: [PROJECTS[0], { ...PROJECTS[1], members: [ID(2)] }], order: [] });
  const host = await until(async () => (await shown(page)).scope === "Docs") && await shown(page);
  check(`AC-304 ${at} a host's project, a session on this machine shown: its host's reading under the host's name, faded when over two hours old, a window reset since said so, a month named`,
    host && JSON.stringify(host.hosts) === '["devbox.example"]' && host.parts.length === 1 && host.parts[0].who === "Codex" && host.parts[0].host === "devbox.example" && /^Codex's subscription on devbox\.example\. Read \w+ \d\d:\d\d by Codex's usage command\.$/.test(host.parts[0].tip) && host.parts[0].stale
      && JSON.stringify(host.parts[0].rows.map((r) => [r.name, r.pct, r.note])) === '[["month","0%","reset"]]', JSON.stringify(host));
  // this machine read the same account since (AC-292): the host shows that reading and says where it was read
  f.say({ t: "subscriptions", subscriptions: { hosts: { "devbox.example": { codex: { at: now - 60, via: "session", from: "", windows: [{ minutes: 10080, used: 77, resets_at: now + 84 * H }] } } } } });
  const lent = await until(async () => (await shown(page)).parts[0]?.rows[0]?.pct === "77%") && await shown(page);
  check(`AC-292 ${at} a reading of the same account read on another machine: shown under the host's name, not faded, its hover naming the machine that read it`,
    lent && lent.parts[0].host === "devbox.example" && !lent.parts[0].stale && /^Codex's subscription on devbox\.example\. Read \w+ \d\d:\d\d from a Codex session on mac\.example, whose windows say the same account\.$/.test(lent.parts[0].tip), JSON.stringify(lent?.parts[0]));
  check(`no page error ${at}`, f.errors.length === 0, f.errors.join("; "));
  await f.close();

  // the board: the one project it shows, else this machine
  const claude = { claude: { at: now, via: "session", windows: [{ minutes: 300, used: 60, resets_at: now + 3 * H }] } };
  const b = await openPage(browser, { device: WIDE, url: "/kanban/?project=pa" });
  await fakeBoard(b.page, { meta: () => ({ projects: PROJECTS.map(({ members, ...p }) => p), users: [], sessions: [], hosts: [], last_agents: {}, agents: AGENTS, machine: "mac.example" }), tasks: () => [], counts: {}, subscriptions: () => claude });
  await b.page.goto(`${ORIGIN}/kanban/?project=pa`);
  await b.page.waitForSelector("#navnew", { state: "visible" });
  const board = await until(async () => (await shown(b.page)).parts.length === 2) && await shown(b.page);
  check(`AC-304 ${at} the board with one project shown: its limits under the list, the subscription and the agent's own`,
    board && !board.hidden && board.between && board.parts.length === 2 && board.parts[0].rows[0].pct === "60%" && board.parts[1].who === "Second Claude", JSON.stringify(board));
  check(`no page error ${at} Kanban`, b.errors.length === 0, b.errors.join("; "));
  await b.close();

  // a phone has none
  runningIn(`${name} 390×844`);
  const p = await openPage(browser, { device: PHONE });
  await p.page.route("**/api/tasks/meta", (r) => json(r, { projects: PROJECTS.map(({ members, ...q }) => q), users: [], sessions: [], hosts: [], last_agents: {}, agents: AGENTS, machine: "mac.example" }));
  await p.page.route("**/api/tasks?*", (r) => json(r, { tasks: [], counts: {}, slots: { agents: {}, full: [], full_projects: [] }, subscriptions: claude }));
  await p.page.reload();
  await drawn(p.page);
  p.say({ t: "projects", items: PROJECTS, order: [] });
  const drawnThere = await until(() => p.page.evaluate(() => !!document.querySelector("#navlimits .limpart")));
  const phone = await p.page.evaluate(() => getComputedStyle(document.getElementById("navlimits")).display);
  check(`AC-304 (${name} 390×844) a phone shows no widget, though it was read`, drawnThere && phone === "none", JSON.stringify({ drawnThere, phone }));
  await p.close();
}
