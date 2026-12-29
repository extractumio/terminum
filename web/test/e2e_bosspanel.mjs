// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// terminum-boss.md AC-321 on the page against a fake terminumd (fake.mjs), wide and on a phone: the Boss panel's
// Decisions, reached from the Boss tab: the rows by day, newest first, with what each says; the filters; a remark kept
// with its row, one begun never lost; the next page; the seat's state while it restarts, is off or its project is gone.
import { check, runningIn, until } from "./check.mjs";
import { LIGHT, openPage, ORIGIN, pause, shot, SIZES, THEME } from "./fake.mjs";

const NOW = new Date().setHours(12, 0, 0, 0) / 1000, DAY = 86_400;   // noon: no row of today's falls on yesterday
const row = (id, kind, what, extra = {}) => ({ id, kind, what, at: NOW - (100 - id), subject: null, why: null, typed: null, outcome: "done", result: null, lasting: false, remarks: [], ...extra });
const ROWS = [
  row(9, "act", "send_to_session", { subject: "api", why: "The build is red.", typed: "Run the tests again.\nThen stop.", result: "Sent.", lasting: true }),
  row(8, "act", "stop_task", { subject: "BILL-4", why: "It loops.", outcome: "refused", result: "Not run: this turn is not the owner's." }),
  row(7, "act", "run_task", { subject: "BILL-3", why: "It is due.", outcome: "partly", result: "Its comment stays on the task. Not started: its agent is at its limit." }),
  row(6, "act", "run_task", { subject: "BILL-2", why: "<b>bold</b> " + "a".repeat(280), outcome: "unknown" }),
  row(5, "look", "Look", { result: "on plan" }),
  row(4, "wake", "Prompt", { result: "1 message" }),
  row(3, "seat", "Seat restarted", { at: NOW - 3 * DAY, result: "its agent exited", remarks: [{ text: "Seen.", at: NOW - 2 * DAY }] }),
  row(2, "act", "create_task", { at: NOW - 3 * DAY - 60, subject: "BILL-9", why: "The route is gone.", result: "Kept as BILL-9, TODO." }),
];
const OF = { "": () => true, acts: (r) => r.kind === "act", plan: (r) => r.kind === "look", wakes: (r) => r.kind === "wake", seat: (r) => r.kind === "seat" };
const json = (r, data, status = 200) => r.fulfill({ status, contentType: "application/json", body: JSON.stringify(data) });

/** What stands on the panel. */
const seen = (page) => page.evaluate(() => {
  const text = (box, sel) => box.querySelector(sel)?.innerText ?? null, tall = (n) => Math.round(n.getBoundingClientRect().height);
  const rows = [...document.querySelectorAll(".bossrow")];
  return { title: document.getElementById("bosstitle").textContent, state: document.getElementById("bossstate").textContent, error: text(document, "#bosserr:not([hidden])"), empty: text(document, ".mempty"),
    days: [...document.querySelectorAll(".bossday")].map((d) => [d.querySelector("h3").textContent, d.querySelectorAll(".bossrow").length]),
    rows: rows.map((r) => ({ what: text(r, ".bosswhat"), whom: text(r, ".bosswhom"), link: r.querySelector("a.bosswhom")?.getAttribute("href") ?? null, end: text(r, ".bossend"), lasts: text(r, ".bosslasts"), why: text(r, ".bosswhy"), typed: text(r, ".bosstyped"), result: text(r, ".bossresult"), remarks: [...r.querySelectorAll(".bosstext")].map((p) => p.innerText) })),
    ink: rows.every((r) => { const a = r.querySelector("a.bosswhom"); return !a || getComputedStyle(a).color === getComputedStyle(r).color; }),   // never the browser's blue
    on: document.querySelector("#bossfilters [aria-pressed=true]")?.textContent, more: !document.getElementById("bossmore").hidden,
    keys: Math.min(...[...document.querySelectorAll(".bosspanel :is(button, a.textkey)")].filter((b) => b.offsetWidth).map(tall)),
    wide: document.documentElement.scrollWidth <= innerWidth && rows.every((r) => r.scrollWidth <= r.clientWidth + 1), section: document.querySelector(".sections [aria-current]")?.textContent.trim() };
});

async function thePanel(browser, name, size, device) {
  const at = `(${name} ${size})`, phone = !!device.isMobile;
  const f = await openPage(browser, { device }), { page } = f;
  const state = { name: "Billing", row: { state: "on", key: "tmux:local:terminum:%9", says: "" }, rows: structuredClone(ROWS), fail: null, more: false }, asked = [];
  try {
    await page.route("**/api/messages/meta", (r) => json(r, { projects: [{ id: "b", name: "Billing", color: 0 }], theme: THEME }));
    await page.route("**/api/task-projects/b/boss/journal**", (r) => {
      const req = r.request(), url = new URL(req.url());
      asked.push([req.method(), url.pathname.split("/boss/")[1] + url.search, req.postDataJSON()]);
      if (state.fail) return json(r, { error: state.fail }, 400);
      if (req.method() === "POST") {
        const kept = { text: req.postDataJSON().text, at: NOW };
        state.rows.find((x) => String(x.id) === url.pathname.split("/").at(-2)).remarks.push(kept);
        return json(r, kept);
      }
      const older = url.searchParams.has("before");
      const rows = older ? [row(1, "act", "add_comment", { at: NOW - 3 * DAY - 90, subject: "BILL-1", why: "Asked.", result: "Comment kept on BILL-1." })] : state.rows.filter(OF[url.searchParams.get("show") ?? ""]);
      return json(r, { name: state.name, rows, more: state.more && !older, row: state.row });
    });
    await page.goto(`${ORIGIN}/boss/?project=b`);
    await page.waitForSelector(".bossrow");
    const all = await seen(page), [sent, stopped, partly, cut] = all.rows;
    check(`AC-321 ${at} the panel names its project, says the seat is on and lists the rows by day, newest first`,
      all.title === "Billing · Boss" && all.state === "The Boss is on." && all.days.length === 2 && all.days[0].join() === "Today,6" && all.days[1][1] === 2 && all.rows.map((r) => r.what).join() === "Send to session,Stop task,Run task,Run task,Look,Prompt,Seat restarted,Create task", JSON.stringify(all.days));
    check(`AC-321 ${at} a row says on whom, why, the words typed, the result and "cannot be undone" where so`,
      sent.whom === "api" && sent.link === null && sent.why === "The build is red." && sent.typed === "Run the tests again.\nThen stop." && sent.result === "Sent." && sent.lasts === "cannot be undone" && all.rows.filter((r) => r.lasts).length === 1 && stopped.link === "/kanban/BILL-4", JSON.stringify(sent));
    check(`AC-321 ${at} what was refused, done in part or left without an end says so`, [sent.end, stopped.end, partly.end, cut.end].join() === "Done,Refused,Partly done,No end recorded" && all.rows[6].end === null, JSON.stringify(all.rows.map((r) => r.end)));
    check(`AC-321 ${at} a row's words are text, never markup, its task link in the text's ink, and nothing overflows`, cut.why.startsWith("<b>bold</b> aaa") && all.wide && all.ink && all.section === "Kanban", JSON.stringify(cut));
    check(`AC-321 ${at} the keys are a finger's on a phone`, !phone || all.keys >= 44, String(all.keys));
    await shot(page, `boss-panel-${name}-${size}`);
    for (const [label, show, count] of [["Acts", "acts", 5], ["Looks on plan", "plan", 1], ["Wakes", "wakes", 1], ["The seat", "seat", 1], ["All", "", 8]]) {
      await page.getByRole("button", { name: label, exact: true }).click();
      const drawn = await until(async () => { const s = await seen(page); return s.on === label && s.rows.length === count; }, 3000);
      check(`AC-321 ${at} the filter ${label}`, drawn && (asked.at(-1)[1] === `journal${show && `?show=${show}`}`) && new URL(page.url()).searchParams.get("show") === (show || null), JSON.stringify(asked.at(-1)));
    }
    // a remark: refused with terminumd's words, kept with its row; one begun outlives a refresh, Esc drops it
    const first = page.locator(".bossrow").first(), field = first.locator("textarea");
    await first.getByRole("button", { name: "Add remark" }).click();
    await field.fill("Ask me first.");
    await page.click("#bossagain");
    await until(() => asked.at(-1)[0] === "GET" && asked.length === 7, 3000);
    await pause(page);
    check(`AC-321 ${at} a remark begun is there after a refresh`, await field.inputValue() === "Ask me first." && await field.isVisible());
    state.fail = "That row is gone: rows are kept 180 days.";
    await first.getByRole("button", { name: "Save remark" }).click();
    await until(async () => (await first.locator("[role=alert]").textContent()) === state.fail, 3000);
    check(`AC-321 ${at} a refused remark says why and keeps its words`, (await first.locator("[role=alert]").textContent()) === state.fail && await field.inputValue() === "Ask me first.");
    await shot(page, `boss-panel-remark-${name}-${size}`);
    const open = await seen(page);
    check(`AC-321 ${at} the form's keys and width fit`, open.wide && (!phone || open.keys >= 44), String(open.keys));
    state.fail = null;
    await first.getByRole("button", { name: "Save remark" }).click();
    await until(async () => (await seen(page)).rows[0].remarks.length === 1, 3000);
    check(`AC-321 ${at} a remark is kept with its row`, JSON.stringify(asked.at(-1)) === JSON.stringify(["POST", "journal/9/remarks", { text: "Ask me first." }]) && (await seen(page)).rows[0].remarks.join() === "Ask me first." && !await field.isVisible(), JSON.stringify(asked.at(-1)));
    await first.getByRole("button", { name: "Add remark" }).click();
    await field.fill("no");
    await page.keyboard.press("Escape");
    check(`AC-321 ${at} Esc closes the form with nothing sent`, !await field.isVisible() && asked.at(-1)[1] === "journal/9/remarks" && await first.getByRole("button", { name: "Add remark" }).evaluate((b) => b === document.activeElement));
    // the next page, after the last row shown
    state.more = true;
    await page.click("#bossagain");
    await page.waitForSelector("#bossmore:not([hidden])");
    await page.click("#bossmore");
    await until(async () => (await seen(page)).rows.length === 9, 3000);
    const more = await seen(page);
    check(`AC-321 ${at} Show more reads on after the last row`, asked.at(-1)[1] === "journal?before=2" && more.rows.length === 9 && !more.more && more.days[1][1] === 3, JSON.stringify(asked.at(-1)));
    state.more = false;
    // the seat restarts, stopped, is off, its project is gone: the rows stand, the state is said
    for (const [seat, project, said] of [[{ state: "stopped", says: "The Boss does not start: its agent ended with exit 1" }, "Billing", "The Boss does not start: its agent ended with exit 1"], [{ state: "off", says: "Boss is off" }, "Billing", "Boss is off"],
      [null, "Billing", "This project has no Boss."], [null, null, "This project is gone; its rows are kept 180 days."]]) {
      Object.assign(state, { row: seat, name: project });
      await page.click("#bossagain");
      check(`AC-321 ${at} the rows are read whatever the seat's state: ${said}`, await until(async () => { const s = await seen(page); return s.state === said && s.rows.length === 8; }, 3000), JSON.stringify((await seen(page)).state));
    }
    // a failed read says so and keeps the rows of the filter shown, no other's
    state.fail = "The tasks' store is busy.";
    await page.click("#bossagain");
    await until(async () => (await seen(page)).error, 3000);
    const failed = await seen(page);
    await page.getByRole("button", { name: "Wakes", exact: true }).click();
    check(`AC-321 ${at} a failed read says so; another filter's rows are not shown for this one's`, failed.error.includes(state.fail) && failed.rows.length === 8 && await until(async () => (await seen(page)).rows.length === 0, 3000), JSON.stringify(failed.error));
    Object.assign(state, { fail: null, rows: [] });
    await page.click("#bossagain");
    check(`AC-321 ${at} no row says so`, await until(async () => (await seen(page)).empty === "No wake yet.", 3000), (await seen(page)).empty);
    check(`AC-321 ${at} no error on the page (panel)`, f.errors.length === 0, f.errors.join());
    if (!phone) {
      Object.assign(state, { rows: structuredClone(ROWS), row: { state: "on", says: "" }, name: "Billing" });
      await page.unroute("**/api/messages/meta");
      await page.route("**/api/messages/meta", (r) => json(r, { projects: [], theme: LIGHT }));
      await page.goto(`${ORIGIN}/boss/?project=b`);
      await page.waitForSelector(".bossrow");
      await shot(page, `boss-panel-light-${name}-${size}`);
    }
  } finally { await f.close(); }
}

export async function webBossPanel(browser, name) {
  for (const [size, device] of SIZES) {
    runningIn(`${name} ${size}`);
    await thePanel(browser, name, size, device);
  }
}
