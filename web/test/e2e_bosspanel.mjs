// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// terminum-boss.md AC-321 on the page against a fake terminumd (fake.mjs), wide and on a phone: the Boss panel's
// Decisions, reached from the Boss tab: the rows by day, newest first, with what each says; the filters; a remark kept
// with its row, one begun never lost; the next page; the seat's state while it restarts, is off or its project is gone.
// And AC-322's texts kept for sessions, each with its Cancel; AC-332's marks, each with its Remove; AC-324's looks, with their tokens and the acts made in them.
import { check, runningIn, until } from "./check.mjs";
import { contrast } from "../static/contrast.js";
import { LIGHT, openPage, ORIGIN, shot, SIZES, THEME } from "./fake.mjs";

const NOW = new Date().setHours(12, 0, 0, 0) / 1000, DAY = 86_400;   // noon: no row of today's falls on yesterday
export const row = (id, kind, what, extra = {}) => ({ id, kind, what, at: NOW - (100 - id), task: null, session: null, why: null, typed: null, outcome: "done", result: null, lasting: false, remarks: [], ...extra });
const ROWS = [
  row(9, "act", "send_to_session", { session: "api", why: "The build is red.", typed: "Run the tests again.\nThen stop.", result: "Sent.", lasting: true }),
  row(8, "act", "stop_task", { task: "BILL-4", why: "It loops.", outcome: "refused", result: "Not run: this turn is not the owner's.", look: NOW - 95 }),
  row(7, "act", "run_task", { task: "BILL-3", why: "It is due.", outcome: "partly", result: "Its comment stays on the task. Not started: its agent is at its limit." }),
  row(6, "act", "run_task", { task: "BILL-2", why: "<b>bold</b> " + "a".repeat(280), outcome: "unknown" }),
  row(5, "look", "Look", { result: "on plan", tokens: { input: 3, cache_read: 61200, cache_write: 1450, output: 6 } }),
  row(42, "wake", "Task waits for a human", { at: NOW - 96, task: "BILL-2", outcome: "waits" }),
  row(41, "wake", "Turn ended", { at: NOW - 96, session: "api", outcome: "refused", result: "Not given: the session went on." }),
  row(4, "wake", "Turn ended", { session: "api", result: "Given to the Boss with a prompt." }),
  row(3, "seat", "Seat restarted", { at: NOW - 3 * DAY, why: "its agent exited", remarks: [{ id: 1, text: "Seen.", at: NOW - 2 * DAY }] }),
  row(2, "act", "create_task", { at: NOW - 3 * DAY - 60, task: "BILL-9", why: "The route is gone.", result: "Kept as BILL-9, TODO." }),
];
const OF = { "": () => true, acts: (r) => r.kind === "act", plan: (r) => r.kind === "look", wakes: (r) => r.kind === "wake", seat: (r) => r.kind === "seat" };
const json = (r, data, status = 200) => r.fulfill({ status, contentType: "application/json", body: JSON.stringify(data) });

/** A press answered when the test says: `gate.open()`. */
export function gate() {
  let open;
  const shut = new Promise((done) => { open = done; });
  return { shut, open };
}

const KINDS = [".bosswhat", ".bosswhen", ".bossend.refused", ".bossend.done", ".bosslasts", ".bosswhy", ".bosstyped", ".bossresult", ".bosstext", ".bossremark .msay", ".bossday h3", ".bossform .field", "#bossstate"];
/** The `kinds` of the panel's text whose ink is under WCAG's 4.5 on what stands behind them, or that are not there. */
export const faint = async (page, kinds = KINDS) => (await page.evaluate((kinds) => {
  const dot = Object.assign(document.createElement("canvas"), { width: 1, height: 1 }).getContext("2d", { willReadFrequently: true });
  const over = (...colors) => {                          // a canvas's pixel: any color form, an ink's own alpha on its ground
    for (const c of ["#fff", ...colors]) { dot.fillStyle = c; dot.fillRect(0, 0, 1, 1); }
    return `#${[...dot.getImageData(0, 0, 1, 1).data].slice(0, 3).map((v) => v.toString(16).padStart(2, "0")).join("")}`;
  };
  return kinds.map((sel) => {
    const n = document.querySelector(sel), grounds = [];
    for (let up = n; up; up = up.parentElement) grounds.unshift(getComputedStyle(up).backgroundColor);
    return [sel, n && over(...grounds, getComputedStyle(n).color), over(...grounds)];
  });
}, kinds)).map(([sel, ink, on]) => [sel, ink && contrast(ink, on)]).filter(([, ratio]) => !(ratio >= 4.5));

const TEXTS = [{ id: 4, session: "api · Fix the importer", text: "Apply only findings of P1 and above.\nThen land.", reason: "four rounds, only P3 left", why: "the agent is working", at: NOW - 60, until: NOW + DAY },
  { id: 5, session: "docs", text: "<i>Stop</i> " + "b".repeat(300), reason: "", why: "its input box holds a draft", at: NOW, until: NOW + DAY }];

/** AC-322: the texts kept for sessions, each with its Cancel, which a refusal keeps with terminumd's words. */
async function theTexts(page, at, phone, state, asked, name, size) {
  const kept = () => page.evaluate(() => ({ shown: !!document.getElementById("bosskept").offsetHeight, rows: [...document.querySelectorAll("#bosstexts .bossrow")].map((r) => r.innerText),
    keys: Math.min(...[...document.querySelectorAll("#bosstexts button")].map((b) => b.getBoundingClientRect().height)), wide: document.documentElement.scrollWidth <= innerWidth && [...document.querySelectorAll("#bosstexts .bossrow")].every((r) => r.scrollWidth <= r.clientWidth + 1),
    error: document.querySelector("#bosstexts [role=alert]:not([hidden])")?.textContent ?? "" }));
  check(`AC-322 ${at} with no kept text the panel has no such part`, !(await kept()).shown);
  state.kept = TEXTS;
  await page.click("#bossagain");
  await until(async () => (await kept()).rows.length === 2, 3000);
  const two = await kept();
  check(`AC-322 ${at} a kept text says for whom, until when, its words, why it is sent and why it waits`, two.shown && ["api · Fix the importer", "until ", "Apply only findings of P1 and above.\nThen land.", "four rounds, only P3 left", "It waits: the agent is working."].every((w) => two.rows[0].includes(w)) && two.rows[1].includes("<i>Stop</i>") && two.wide && (!phone || two.keys >= 44), JSON.stringify(two));
  await shot(page, `boss-panel-kept-${name}-${size}`);
  const cancel = page.getByRole("button", { name: "Cancel the text for api · Fix the importer" });
  state.refuse = "It is being typed now.";
  await cancel.click();
  check(`AC-322 ${at} a refused Cancel says why, the text there still`, await until(async () => (await kept()).error === state.refuse, 3000) && (await kept()).rows.length === 2 && await cancel.isEnabled());
  delete state.refuse;
  await cancel.click();
  check(`AC-322 ${at} Cancel asks terminumd and takes it off the panel`, await until(async () => (await kept()).rows.length === 1, 3000) && asked.some(([method, path]) => method === "DELETE" && path === "texts/4"), JSON.stringify(asked.slice(-2)));
  state.kept = [];
  await page.click("#bossagain");
  await until(async () => !(await kept()).shown, 3000);
}

const MARKS = [{ id: 3, session: "api · Train the model", what: "training run 14, <b>about</b> 6 days", until: NOW + 5 * DAY, past: false, by: "session", runs: "python3 (pid 4312)" },
  { id: 4, session: "docs", what: "a build on another machine " + "c".repeat(170), until: NOW - 60, past: true, by: "boss", runs: null }];

/** AC-332: the processes sessions leave running, each mark with its Remove, which a refusal keeps with terminumd's words. */
async function theMarks(page, at, phone, state, asked, name, size) {
  const marks = () => page.evaluate(() => { const rows = [...document.querySelectorAll("#bossmarks .bossrow")];
    return { shown: !!document.getElementById("bossexpected").offsetHeight, rows: rows.map((r) => r.innerText), keys: Math.min(...rows.map((r) => r.querySelector("button").getBoundingClientRect().height)),
      wide: document.documentElement.scrollWidth <= innerWidth && rows.every((r) => r.scrollWidth <= r.clientWidth + 1), error: document.querySelector("#bossmarks [role=alert]:not([hidden])")?.textContent ?? "" }; });
  check(`AC-332 ${at} with nothing left running the panel has no such part`, !(await marks()).shown);
  state.expected = MARKS;
  await page.click("#bossagain");
  await until(async () => (await marks()).rows.length === 2, 3000);
  const two = await marks(), [first, second] = two.rows;
  check(`AC-332 ${at} a mark says the session, what, until when, what it holds and who marked it`, two.shown && ["api · Train the model", "until ", "training run 14, <b>about</b> 6 days", "It holds python3 (pid 4312). Marked by the session."].every((w) => first.includes(w)) && !first.includes("passed")
    && second.includes(", which has passed") && second.includes("Kept by its time alone. Marked by the Boss.") && two.wide && (!phone || two.keys >= 44), JSON.stringify(two));
  await shot(page, `boss-panel-marks-${name}-${size}`);
  const remove = page.getByRole("button", { name: "Remove the mark of api · Train the model: training run 14, <b>about</b> 6 days" });
  state.refuse = "That mark stands no more: its process ended, or it was removed.";
  await remove.click();
  check(`AC-332 ${at} a refused Remove says why`, await until(async () => (await marks()).error === state.refuse, 3000) && (await marks()).rows.length === 2 && await remove.isEnabled());
  delete state.refuse;
  await remove.click();
  check(`AC-332 ${at} Remove asks terminumd and takes the mark off the panel`, await until(async () => (await marks()).rows.length === 1, 3000) && asked.some(([method, path]) => method === "DELETE" && path === "marks/3"), JSON.stringify(asked.slice(-2)));
  state.expected = [];
  await page.click("#bossagain");
  await until(async () => !(await marks()).shown, 3000);
}

/** What stands on the panel. */
const seen = (page) => page.evaluate(() => {
  const text = (box, sel) => box.querySelector(sel)?.innerText ?? null, tall = (n) => Math.round(n.getBoundingClientRect().height);
  const rows = [...document.querySelectorAll("#bossrows .bossrow")];
  return { title: document.getElementById("bosstitle").textContent, state: document.getElementById("bossstate").textContent, error: text(document, "#bosserr:not([hidden])"), empty: text(document, ".mempty"),
    days: [...document.querySelectorAll("#bossrows .bossday")].map((d) => [d.querySelector("h3").textContent, d.querySelectorAll(".bossrow").length]),
    rows: rows.map((r) => ({ what: text(r, ".bosswhat"), whom: text(r, ".bosswhom"), link: r.querySelector("a.bosswhom")?.getAttribute("href") ?? null, end: text(r, ".bossend"), lasts: text(r, ".bosslasts"), notes: [...r.querySelectorAll("span.bosswhen, p.bosswhen")].map((n) => n.innerText), why: text(r, ".bosswhy"), typed: text(r, ".bosstyped"), result: text(r, ".bossresult"), remarks: [...r.querySelectorAll(".bosstext")].map((p) => p.innerText) })),
    ink: rows.every((r) => { const a = r.querySelector("a.bosswhom"); return !a || getComputedStyle(a).color === getComputedStyle(r).color; }),   // never the browser's blue
    on: document.querySelector("#bossfilters [aria-pressed=true]")?.textContent, more: !document.getElementById("bossmore").hidden,
    keys: Math.min(...[...document.querySelectorAll(".bosspanel :is(button, a.textkey)")].filter((b) => b.offsetWidth).map(tall)),
    wide: document.documentElement.scrollWidth <= innerWidth && rows.every((r) => r.scrollWidth <= r.clientWidth + 1), section: document.querySelector(".sections [aria-current]")?.textContent.trim() };
});

async function thePanel(browser, name, size, device) {
  const at = `(${name} ${size})`, phone = !!device.isMobile;
  const f = await openPage(browser, { device }), { page } = f;
  const state = { name: "Billing", row: { state: "on", key: "tmux:local:terminum:%9", says: "" }, rows: structuredClone(ROWS), kept: [], expected: [], fail: null, more: false, hold: null }, asked = [];
  try {
    await page.route("**/api/messages/meta", (r) => json(r, { projects: [{ id: "b", name: "Billing", color: 0 }], theme: THEME }));
    await page.route("**/api/task-projects/b/boss/journal**", async (r) => {
      const req = r.request(), url = new URL(req.url());
      asked.push([req.method(), url.pathname.split("/boss/")[1] + url.search, req.postDataJSON()]);
      if (state.fail) return json(r, { error: state.fail }, 400);
      const held = state.hold?.(req.method(), url);
      if (req.method() === "POST") {
        await held;
        const kept = { id: asked.length + 10, text: req.postDataJSON().text, at: NOW };
        state.rows.find((x) => String(x.id) === url.pathname.split("/").at(-2)).remarks.push(kept);
        return json(r, kept);
      }
      const older = url.searchParams.has("before");
      const rows = older ? [row(1, "act", "add_comment", { at: NOW - 3 * DAY - 90, task: "BILL-1", why: "Asked.", result: "Comment kept on BILL-1." })] : structuredClone(state.rows.filter(OF[url.searchParams.get("show") ?? ""]));   // as they stand at the ask
      await held;
      return json(r, { name: state.name, gone: !state.name, rows, more: state.more && !older, row: state.row, kept: state.kept, expected: state.expected });
    });
    for (const [what, list] of [["texts", "kept"], ["marks", "expected"]]) await page.route(`**/api/task-projects/b/boss/${what}/*`, (r) => {
      const id = new URL(r.request().url()).pathname.split("/").at(-1);
      asked.push([r.request().method(), `${what}/${id}`, null]);
      if (state.refuse) return json(r, { error: state.refuse }, 400);
      state[list] = state[list].filter((t) => String(t.id) !== id);
      return json(r, { gone: Number(id) });
    });
    await page.route("**/api/task-projects/b/boss/cards", (r) => json(r, { cards: [], tasks: [] }));   // e2e_bosscards.mjs
    await page.goto(`${ORIGIN}/boss/?project=b`);
    await page.waitForSelector(".bossrow");
    const all = await seen(page), [sent, stopped, partly, cut] = all.rows;
    check(`AC-321 ${at} the panel names its project, says the seat is on and lists the rows by day, newest first`,
      all.title === "Billing · Boss" && all.state === "The Boss is on." && all.days.length === 2 && all.days[0].join() === "Today,8" && all.days[1][1] === 2 && all.rows.map((r) => r.what).join() === "Send to session,Stop task,Run task,Run task,Look,Task waits for a human,Turn ended,Turn ended,Seat restarted,Create task", JSON.stringify(all.days));
    check(`AC-321 ${at} a row says on whom, why, the words typed, the result and "cannot be undone" where so`,
      sent.whom === "api" && sent.link === null && sent.why === "The build is red." && sent.typed === "Run the tests again.\nThen stop." && sent.result === "Sent." && sent.lasts === "cannot be undone" && all.rows.filter((r) => r.lasts).length === 1 && stopped.link === "/kanban/BILL-4", JSON.stringify(sent));
    check(`AC-321 ${at} what was refused, done in part or left without an end says so`, [sent.end, stopped.end, partly.end, cut.end].join() === "Done,Refused,Partly done,No end recorded" && all.rows[8].end === null && all.rows[8].why === "its agent exited", JSON.stringify(all.rows.map((r) => r.end)));
    check(`AC-324 ${at} a look says its answer and its tokens, an act the look it was made in`,
      all.rows[4].result === "on plan" && all.rows[4].notes.join() === "Tokens: 3 in, 6 out, 1,450 written to the cache, 61,200 read from it" && /^in the look of \d\d:\d\d$/.test(stopped.notes.join()) && all.rows.filter((r) => r.notes.length).length === 2, JSON.stringify([all.rows[4], stopped]));
    check(`AC-323 ${at} an event that was to wake the Boss waits, was given, or was not and says why`, all.rows.slice(5, 8).map((r) => r.end).join() === "Waits,Not given,Given" && all.rows[6].result === "Not given: the session went on.", JSON.stringify(all.rows.slice(5, 8)));
    check(`AC-321 ${at} a row's words are text, never markup, its task link in the text's ink, and nothing overflows`, cut.why.startsWith("<b>bold</b> aaa") && all.wide && all.ink && all.section === "Kanban", JSON.stringify(cut));
    check(`AC-321 ${at} the keys are a finger's on a phone`, !phone || all.keys >= 44, String(all.keys));
    await shot(page, `boss-panel-${name}-${size}`);
    await theTexts(page, at, phone, state, asked, name, size);
    await theMarks(page, at, phone, state, asked, name, size);
    for (const [label, show, count] of [["Acts", "acts", 5], ["Looks on plan", "plan", 1], ["Wakes", "wakes", 3], ["The seat", "seat", 1], ["All", "", 10]]) {
      await page.getByRole("button", { name: label, exact: true }).click();
      const drawn = await until(async () => { const s = await seen(page); return s.on === label && s.rows.length === count; }, 3000);
      check(`AC-321 ${at} the filter ${label}`, drawn && (asked.at(-1)[1] === `journal${show && `?show=${show}`}`) && new URL(page.url()).searchParams.get("show") === (show || null), JSON.stringify(asked.at(-1)));
    }
    // a remark: refused with terminumd's words, kept with its row; one begun outlives a refresh, Esc drops it
    const first = page.locator(".bossrow").first(), field = first.locator("textarea"), error = () => first.locator("[role=alert]").textContent();
    const mark = () => page.evaluate(() => { document.querySelector(".bossrow").dataset.old = "1"; });
    const anew = () => until(() => page.evaluate(() => !document.querySelector(".bossrow").dataset.old), 3000);
    await first.getByRole("button", { name: "Add remark" }).click();
    check(`AC-321 ${at} the form opens with the cursor in it`, await field.evaluate((f) => f === document.activeElement));
    await field.fill("Ask me first.");
    await mark();
    await page.click("#bossagain");
    check(`AC-321 ${at} a remark begun is there after a refresh`, await anew() && await field.inputValue() === "Ask me first." && await field.isVisible());
    state.fail = "That row is gone: it was purged, or its 180 days are over.";
    await first.getByRole("button", { name: "Save remark" }).click();
    check(`AC-321 ${at} a refused remark says why and keeps its words`, await until(async () => (await error()) === state.fail, 3000) && await field.inputValue() === "Ask me first." && !await field.evaluate((f) => f.readOnly));
    await shot(page, `boss-panel-remark-${name}-${size}`);
    for (const px of [10, 20]) {
      await page.evaluate((px) => document.documentElement.style.setProperty("--size", `${px}px`), px);
      const open = await seen(page), typed = await field.evaluate((f) => getComputedStyle(f).fontSize);
      check(`AC-321 ${at} the form fits, its words at the size the owner chose: ${px}`, open.wide && typed === `${px}px` && (!phone || open.keys >= 44), `${typed} ${open.keys}`);
    }
    await page.evaluate(() => document.documentElement.style.removeProperty("--size"));
    // a refresh while it is saved: neither the remark nor its form is lost or doubled, whichever answers last
    state.fail = null;
    const saving = gate(), reading = gate();
    state.hold = (method) => (method === "POST" ? saving : reading).shut;
    await first.getByRole("button", { name: "Save remark" }).click();
    await until(() => asked.at(-1)[0] === "POST", 3000);
    check(`AC-321 ${at} a remark under way takes no second press`, await field.evaluate((f) => f.readOnly) && await first.getByRole("button", { name: "Save remark" }).isDisabled());
    await page.click("#bossagain");
    await until(() => asked.at(-1)[0] === "GET", 3000);
    saving.open();
    const one = async () => (await seen(page)).rows[0].remarks.join() === "Ask me first.";
    check(`AC-321 ${at} a remark is kept with its row`, await until(one, 3000) && JSON.stringify(asked.at(-2)) === JSON.stringify(["POST", "journal/9/remarks", { text: "Ask me first." }]) && await first.getByRole("button", { name: "Add remark" }).isVisible(), JSON.stringify(asked.at(-2)));
    await mark();
    reading.open();
    check(`AC-321 ${at} a list asked for before the save still shows it`, await anew() && await one());
    state.hold = null;
    await mark();
    await page.click("#bossagain");
    check(`AC-321 ${at} and one asked for after it shows it once`, await anew() && await one());
    const posts = () => asked.filter(([method]) => method === "POST").length;
    await first.getByRole("button", { name: "Add remark" }).click();
    await field.fill("no");
    await page.keyboard.press("Escape");
    check(`AC-321 ${at} Esc closes the form with nothing sent`, !await field.isVisible() && posts() === 2 && await first.getByRole("button", { name: "Add remark" }).evaluate((b) => b === document.activeElement));
    await first.getByRole("button", { name: "Add remark" }).click();
    await field.fill("\u{1F600}".repeat(600));
    await page.keyboard.press("Control+Enter");
    check(`AC-321 ${at} Ctrl+Enter saves; a character counts as terminumd counts it`, await until(async () => (await seen(page)).rows[0].remarks.length === 2, 3000) && [...asked.at(-1)[2].text].length === 600, String([...asked.at(-1)[2].text].length));
    // a look back at the page reads it anew, not over a remark being written there; one another filter hides stops nothing
    const back = async () => { const n = asked.length; await page.evaluate(() => document.dispatchEvent(new Event("visibilitychange"))); return until(() => asked.length > n, 1000); };
    await first.getByRole("button", { name: "Add remark" }).click();
    await field.fill("Later.");
    const over = await back();
    await page.getByRole("button", { name: "The seat", exact: true }).click();
    await until(async () => (await seen(page)).rows.length === 1, 3000);
    const hidden = await back();
    await page.getByRole("button", { name: "All", exact: true }).click();
    await until(async () => (await seen(page)).rows.length === 10, 3000);
    check(`AC-321 ${at} a look back reads the rows anew, but not over a remark being written`, !over && hidden && await field.inputValue() === "Later.", JSON.stringify([over, hidden]));
    await first.getByRole("button", { name: "Cancel" }).click();
    // the next page, after the last row shown
    state.more = true;
    await page.click("#bossagain");
    await page.waitForSelector("#bossmore:not([hidden])");
    await page.click("#bossmore");
    await until(async () => (await seen(page)).rows.length === 11, 3000);
    const more = await seen(page);
    check(`AC-321 ${at} Show more reads on after the last row`, asked.at(-1)[1] === "journal?before=2" && more.rows.length === 11 && !more.more && more.days[1][1] === 3, JSON.stringify(asked.at(-1)));
    // while another filter's rows are on their way, Show more adds none of this one's to them
    await page.click("#bossagain");
    await page.waitForSelector("#bossmore:not([hidden])");
    const wakes = gate();
    state.hold = (_, url) => url.searchParams.get("show") === "wakes" && wakes.shut;
    await page.getByRole("button", { name: "Wakes", exact: true }).click();
    await until(() => asked.at(-1)[1] === "journal?show=wakes", 3000);
    const before = asked.length;
    await page.click("#bossmore");
    wakes.open();
    check(`AC-321 ${at} Show more during a filter's change mixes no rows`, await until(async () => (await seen(page)).rows.map((r) => r.what).join() === "Task waits for a human,Turn ended,Turn ended", 3000) && asked.length === before, JSON.stringify(asked.at(-1)));
    state.hold = null;
    await page.getByRole("button", { name: "All", exact: true }).click();
    await until(async () => (await seen(page)).rows.length === 10, 3000);
    state.more = false;
    // the seat restarts, stopped, is off, its project is gone: the rows stand, the state is said
    for (const [seat, project, said] of [[{ state: "stopped", says: "The Boss does not start: its agent ended with exit 1" }, "Billing", "The Boss does not start: its agent ended with exit 1"], [{ state: "off", says: "Boss is off" }, "Billing", "Boss is off"],
      [null, "Billing", "This project has no Boss."], [null, null, "This project is gone; its rows are kept 180 days."]]) {
      Object.assign(state, { row: seat, name: project });
      await page.click("#bossagain");
      check(`AC-321 ${at} the rows are read whatever the seat's state: ${said}`, await until(async () => { const s = await seen(page); return s.state === said && s.rows.length === 10; }, 3000), JSON.stringify((await seen(page)).state));
    }
    // a failed read says so and keeps the rows of the filter shown, no other's
    state.fail = "The tasks' store is busy.";
    await page.click("#bossagain");
    await until(async () => (await seen(page)).error, 3000);
    const failed = await seen(page);
    await page.getByRole("button", { name: "Wakes", exact: true }).click();
    check(`AC-321 ${at} a failed read says so; another filter's rows are not shown for this one's`, failed.error.includes(state.fail) && failed.rows.length === 10 && await until(async () => (await seen(page)).rows.length === 0, 3000), JSON.stringify(failed.error));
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
      await first.getByRole("button", { name: "Add remark" }).click();
      const light = await faint(page);
      check(`AC-321 ${at} every text is readable in a light theme`, light.length === 0, JSON.stringify(light));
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
