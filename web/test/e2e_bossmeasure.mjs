// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// terminum-boss.md AC-329 on the page against a fake terminumd (fake.mjs), wide and on a phone: the Boss panel's Measure,
// its two periods beside the 28 days before the Boss; the small count; a number with no source, never a zero; no price;
// a failed read; a project that never had a Boss. The numbers themselves: `boss::measure::tests` in terminumd.
import { check, runningIn, until } from "./check.mjs";
import { faint } from "./e2e_bosspanel.mjs";
import { LIGHT, openPage, ORIGIN, shot, SIZES, THEME } from "./fake.mjs";

const DAY = 86_400, NOW = new Date().setHours(12, 0, 0, 0) / 1000, ON = NOW - 10 * DAY;
const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const day = (at) => { const t = new Date(at * 1000); return `${t.getDate()} ${MONTHS[t.getMonth()]}`; };
const period = (days, from, on, more) => ({ days, from, to: NOW, on, ...more });
const TOLD = {
  name: "Billing", row: { state: "on", says: "" }, on_since: ON,
  periods: [
    period(7, NOW - 7 * DAY, 7 * DAY, { waits: { count: 3, median: 1500, longest: 26 * 3600, over_day: 1, since: null }, answers: { count: 4, reversed: 1, few: true }, texts: { count: 12, at_a_key: 0, since: null },
      looks: { count: 98, read: 98, counted: 1501, cache_read: 45_001, a_day: 2.5 }, spent: { count: 7000, a_day: 1000, share: 0.25, since: null } }),
    period(28, ON, 8 * DAY, { waits: { count: 5, median: 4 * 3600, longest: 6 * DAY, over_day: 2, since: null }, answers: { count: 40, reversed: 5, few: false }, texts: { count: 30, at_a_key: 2, since: ON + DAY },
      looks: { count: 20, read: 19, counted: 990, cache_read: 12, a_day: 0.04 }, spent: { count: 8, a_day: 1, share: 0.004, since: ON + 2 * DAY } }),
  ],
  before: { days: 28, waits: { count: 2, median: 5 * DAY, longest: 5 * DAY, over_day: 1, since: null } },
};
const NOTHING = { waits: null, answers: { count: 0, reversed: 0, few: true }, texts: null, looks: { count: 0, read: 0, counted: null, cache_read: null, a_day: null }, spent: null };
/** Turned on an hour ago, before terminum kept anything of the project. */
const YOUNG = { ...TOLD, on_since: NOW - 3600, periods: [7, 28].map((days) => period(days, NOW - 3600, 3600, NOTHING)), before: { days: 28, waits: null } };
const WANT = [
  ["25 min", "4.0 h", "5.0 days"], ["26.0 h", "6.0 days", "5.0 days"], ["1 of 3", "2 of 5", "1 of 2"], ["4", "40", "–"], ["1 of 4", "13%", "–"],
  ["0 of 12", `2 of 30|since ${day(ON + DAY)}`, "–"], ["1.5k|and 45k read from the cache", "990|and 12 read from the cache, in 19 of 20 looks", "–"], ["2.5", "under 0.1", "–"],
  ["1k", `1|since ${day(ON + 2 * DAY)}`, "–"], ["25%", `under 1%|since ${day(ON + 2 * DAY)}`, "–"],
];
const json = (r, data, status = 200) => r.fulfill({ status, contentType: "application/json", body: JSON.stringify(data) });

const seen = (page) => page.evaluate(() => {
  const said = (n) => [...n.childNodes].map((c) => c.textContent).join("|"), cells = [...document.querySelectorAll(".bossnumbers :is(th, td)")];
  return {
    shown: !!document.getElementById("bossmeasure").offsetHeight, decisions: !!document.getElementById("bossdecisions").offsetHeight, state: document.getElementById("bossstate").textContent, title: document.querySelector("h1").textContent,
    tabs: [...document.querySelectorAll("#bosstabs [role=tab]")].map((b) => [b.textContent, b.getAttribute("aria-selected"), b.getBoundingClientRect().height]),
    head: [...document.querySelectorAll(".bossnumbers thead th")].map(said), rows: [...document.querySelectorAll(".bossnumbers tbody tr")].map((r) => [...r.querySelectorAll("td")].map(said)),
    names: [...document.querySelectorAll(".bossnumbers tbody th")].map((n) => n.firstChild.textContent), bad: [...document.querySelectorAll(".bossnumbers .bad")].map((n) => n.firstChild.textContent),
    text: document.getElementById("bossmeasure").innerText, error: document.querySelector("#bossmeasureerr:not([hidden])")?.textContent ?? "",
    fits: document.documentElement.scrollWidth <= innerWidth && cells.every((c) => c.scrollWidth <= c.clientWidth + 1),
  };
});

async function theMeasure(browser, name, size, device) {
  const at = `(${name} ${size})`, phone = !!device.isMobile, f = await openPage(browser, { device }), { page } = f;
  const state = { told: TOLD, fail: null, hold: null }, asked = [];
  try {
    await page.route("**/api/messages/meta", (r) => json(r, { projects: [{ id: "b", name: "Billing", color: 0 }], theme: THEME }));
    await page.route("**/api/task-projects/b/boss/**", async (r) => {
      const what = new URL(r.request().url()).pathname.split("/").at(-1), { hold, told } = state;
      asked.push(what);
      if (what === "measure" && hold) { await hold; return json(r, told); }
      if (what === "measure") return state.fail ? json(r, { error: state.fail }, 400) : json(r, state.told);
      return json(r, what === "cards" ? { cards: [], tasks: [] } : { name: "Billing", rows: [], more: false, row: TOLD.row, kept: [] });
    });
    await page.goto(`${ORIGIN}/boss/?project=b`);
    await until(async () => (await seen(page)).state, 3000);
    const first = await seen(page);
    check(`AC-329 ${at} the panel opens on Decisions; nothing is counted for a tab not shown`, first.decisions && !first.shown && first.tabs.map((t) => t.slice(0, 2).join()).join("|") === "Decisions,true|Measure,false" && !asked.includes("measure") && (!phone || first.tabs.every((t) => t[2] >= 44)), JSON.stringify(first.tabs));
    await page.getByRole("tab", { name: "Measure" }).click();
    await page.waitForSelector(".bossnumbers");
    const now = await seen(page);
    check(`AC-329 ${at} Measure stands alone, at an address of its own, under the seat's state`, now.shown && !now.decisions && page.url().includes("tab=measure") && now.title === "Billing · Boss" && now.state === "The Boss is on.", JSON.stringify([page.url(), now.state, now.title]));
    check(`AC-329 ${at} the last 7 and 28 days stand beside the 28 before the Boss, each saying where it begins and how long the Boss was on`,
      JSON.stringify(now.head) === JSON.stringify(["What is counted", "Last 7 days", `Last 28 days|from ${day(ON)}, its first day|on for 8 of its 10 days`, `28 days before the Boss|up to ${day(ON)}`]), JSON.stringify(now.head));
    WANT.forEach((want, n) => check(`AC-329 ${at} ${now.names[n]}: ${want.join(" / ")}`, now.rows[n]?.join(" / ") === want.join(" / "), JSON.stringify(now.rows[n])));
    check(`AC-329 ${at} only a text typed at a human's key is alarming, and no price is shown`, now.bad.join() === "2 of 30" && now.rows.length === WANT.length && !/[$€]|cost|price/i.test(now.text), JSON.stringify(now.bad));
    check(`AC-329 ${at} the table fits`, now.fits);
    await shot(page, `boss-measure-${name}-${size}`);
    state.told = YOUNG;
    await page.click("#bossagain");
    await until(async () => (await seen(page)).rows[0]?.[0] === "Not known", 3000);
    const young = await seen(page);
    check(`AC-329 ${at} a number with no source says so and is never a zero`, [0, 5, 8, 9].every((n) => young.rows[n].slice(0, 2).join() === "Not known,Not known") && young.rows[0][2] === "Not known" && young.rows[4][0] === "No answer" && young.rows[6][0] === "No look" && young.rows[7][0] === "0|so far, in under a day", JSON.stringify(young.rows));
    // two readings answered in the other order: the older one, of another state, comes last
    let answer;
    Object.assign(state, { hold: new Promise((done) => { answer = done; }), told: { ...TOLD, row: { state: "stopped", says: "Too late" } } });
    await page.click("#bossagain");
    Object.assign(state, { hold: null, told: { ...YOUNG, periods: YOUNG.periods.map((p) => ({ ...p, from: ON - DAY, on: 0 })) } });
    await page.click("#bossagain");
    await until(async () => /off all this time/.test((await seen(page)).text), 3000);
    answer();
    await page.waitForTimeout(200);
    const last = await seen(page);
    check(`AC-329 ${at} a period the Boss was off in says so, and an older answer come late changes nothing`, last.head[1] === "Last 7 days|off all this time" && last.rows[7][0] === "The Boss was off" && last.state === "The Boss is on.", JSON.stringify([last.head, last.state]));
    state.fail = "The tasks' store is busy.";
    await page.click("#bossagain");
    check(`AC-329 ${at} a failed read says so and keeps what was read`, await until(async () => (await seen(page)).error.includes(state.fail), 3000) && (await seen(page)).rows.length === WANT.length, (await seen(page)).error);
    Object.assign(state, { fail: null, told: { name: "Billing", row: null, on_since: null } });
    await page.click("#bossagain");
    check(`AC-329 ${at} a project that never had a Boss has nothing to measure`, await until(async () => /never turned on/.test((await seen(page)).text), 3000) && !(await seen(page)).error, (await seen(page)).text);
    await page.goBack();
    check(`AC-329 ${at} Back leads to Decisions`, await until(async () => (await seen(page)).decisions && !(await seen(page)).shown, 3000), page.url());
    if (!phone) {
      state.told = TOLD;
      await page.unroute("**/api/messages/meta");
      await page.route("**/api/messages/meta", (r) => json(r, { projects: [], theme: LIGHT }));
      await page.goto(`${ORIGIN}/boss/?project=b&tab=measure`);
      await page.waitForSelector(".bossnumbers");
      const pale = await faint(page, [".bossnumbers thead th", ".bossnumbers tbody th", ".bossnumbers td", ".bossnumbers small", ".bossnumbers .none", ".bossnumbers .bad"]);
      check(`AC-329 ${at} its address opens it, and every text is readable in a light theme`, pale.length === 0, JSON.stringify(pale));
      await shot(page, `boss-measure-light-${name}-${size}`);
    }
    check(`AC-329 ${at} no error on the page (measure)`, f.errors.length === 0, f.errors.join());
  } finally { await f.close(); }
}

export async function webBossMeasure(browser, name) {
  for (const [size, device] of SIZES) {
    runningIn(`${name} ${size}`);
    await theMeasure(browser, name, size, device);
  }
}
