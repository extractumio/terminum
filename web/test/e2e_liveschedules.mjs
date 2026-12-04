// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// The board's folded cards and its responsive card rows against a real private terminumd
// (terminum-kanban.md AC-159, terminum-dispatcher.md AC-138), and schedules (terminum-schedules.md AC-160 to
// AC-164): `node web/test/e2e_live.mjs schedules chromium`.
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { check, coversWindow, slack, until } from "./check.mjs";
import { boardKit, hold, intoStore, nap, ring, startOf, tabKey } from "./boardkit.mjs";

export async function liveFolded(page, live) {
  const { j, card, open } = boardKit(page, live);
  const shot = (name) => live.shots && page.screenshot({ path: `${live.shots}${live.shots.endsWith("-") ? "" : "/"}${name}.png` });
  const made = async (title, severity = "P2") => (await j("/api/tasks", "POST", { title, severity, body: "**text** of it" })).id;
  const a = await made("Folded first task with a title long enough to be cut at the line's end", "P1"), b = await made("Folded second");
  // five agents fill responsive rows, followed by their add tile
  const ids = [];
  for (const n of ["Grid one", "Grid two", "Grid three", "Grid four", "Grid five"]) ids.push((await j("/api/task-agents", "POST", { project: "default", name: n, kind: "claude", command: "claude" })).id);
  await open("?project=default");                  // its tasks' project: one an earlier suite chose is remembered
  const box = (sel) => page.evaluate((s) => { const r = document.querySelector(s)?.getBoundingClientRect(); return r && { x: Math.round(r.x), y: Math.round(r.y), w: Math.round(r.width), h: Math.round(r.height) }; }, sel);
  const shown = (sel) => page.evaluate((s) => { const e = document.querySelector(s); return !!e && getComputedStyle(e).display !== "none" && e.getClientRects().length > 0; }, sel);

  // AC-159: a line a card in TODO, its ID, severity and title only
  const lineH = (await box(card(a))).h;
  // one line: ID, severity and title on one row, the title cut where it does not fit, nothing under them
  const row = await page.evaluate((s) => {
    const mid = (q) => { const r = document.querySelector(`${s} ${q}`).getBoundingClientRect(); return r.top + r.height / 2; };
    const t = document.querySelector(`${s} .ctitle`);
    return { spread: Math.max(mid(".cid"), mid(".csev"), mid(".ctitle")) - Math.min(mid(".cid"), mid(".csev"), mid(".ctitle")), nowrap: getComputedStyle(t).whiteSpace === "nowrap", ellipsis: getComputedStyle(t).textOverflow === "ellipsis" };
  }, card(a));
  check("AC-159 a TODO card is one line: ID, severity, title", row.spread < 4 && row.nowrap && row.ellipsis && !(await shown(`${card(a)} .cfoot`)), JSON.stringify(row));
  check("AC-159 it says collapsed", await page.getAttribute(card(a), "aria-expanded") === "false");
  await shot("folded");
  await page.click(`${card(a)} .ctitle`);
  await nap(150);
  check("AC-159 a press shows it whole, no window", (await box(card(a))).h > lineH && await shown(`${card(a)} .cfoot`) && !(await page.isVisible("#taskbox[open]")) && await page.getAttribute(card(a), "aria-expanded") === "true");
  await shot("unfolded");
  await page.click(`${card(b)} .ctitle`);
  await nap(150);
  check("AC-159 another's press folds the first", (await box(card(a))).h === lineH && await shown(`${card(b)} .cfoot`));
  await page.click(`${card(b)} .ctitle`);
  check("AC-159 a press on the whole card opens its window", await until(() => page.isVisible("#taskbox[open]")));
  await page.keyboard.press("Escape");
  await until(async () => !(await page.isVisible("#taskbox[open]")));
  await page.keyboard.press("Escape");
  await nap(100);
  check("AC-159 Esc folds it", (await box(card(b))).h === lineH, String((await box(card(b))).h));
  await j(`/api/tasks/${a}`, "PATCH", { title: "Folded first, renamed" });
  await page.click(`${card(a)} .ctitle`);
  await nap(100);
  await j(`/api/tasks/${a}`, "PATCH", { title: "Folded first, renamed again" });
  check("AC-159 shown whole stays so as the columns are read again", await until(async () => (await page.textContent(`${card(a)} .ctitle`)) === "Folded first, renamed again") && await shown(`${card(a)} .cfoot`));

  // AC-138: agents fill wrapping rows; a phone keeps one card per row in its sheet.
  const phone = await page.isVisible("#poolline");
  if (phone) await page.click("#poolline");
  const geometry = await page.$eval("#agentbar .trackitems", (list) => {
    const box = (e) => { const r = e.getBoundingClientRect(); return { x: r.left, r: r.right, y: Math.round(r.top), w: r.width }; };
    return { list: box(list), agents: [...list.querySelectorAll(".agentcard")].map(box), add: box(list.querySelector(".addtile")), overflow: list.scrollWidth > list.clientWidth + 1 };
  });
  const { agents, list, add } = geometry;
  check("AC-138 cards stay within their section without horizontal scrolling", agents.length >= 5 && !geometry.overflow
    && agents.every((c) => c.x >= list.x - 1 && c.r <= list.r + 1), JSON.stringify(geometry));
  if (phone) {
    check("AC-138 on a phone the agents stand one a row in the pool's sheet", agents.every((c, i) => Math.abs(c.w - list.w) <= 1
      && (i === 0 || c.y > agents[i - 1].y)), JSON.stringify(geometry));
  } else {
    // columns of one width: every row but the last reaches the section's edge, a short last row keeps that width
    const rows = [...new Set(agents.map((c) => c.y))], last = agents.at(-1);
    check("AC-138 cards stand in columns of one width, each full row filling the available width, the add tile after the last card",
      agents.every((c) => Math.abs(c.w - agents[0].w) <= 1) && rows.slice(0, -1).every((y) => Math.abs(agents.filter((c) => c.y === y).at(-1).r - list.r) <= 1)
      && (add.y > last.y || (add.y === last.y && add.x > last.r)), JSON.stringify(geometry));
  }
  await shot("agents");
  if (phone) {
    await page.keyboard.press("Escape");
    check("AC-138 Esc closes the pool's sheet", await until(async () => await page.getAttribute("#poolline", "aria-expanded") === "false"));
  }

  // a task card's play key, pressed, takes no focus: its RUN window closed or a key typed after lights no ring; Tab
  // still reaches it, ringed (docs/UI-GUIDELINES.md "Focus"); a phone's window has no Cancel, × closes it
  // (terminum.md AC-173)
  const run = `${card(a)} .crun`, cancel = '#runbox button[value="cancel"]', cross = "#runbox .dhead .x";
  const heading = `Run ${await page.textContent(`${card(a)} .cid`)}`;
  for (const [how, close] of [...(phone ? [] : [["Cancel, pressed,", () => page.click(cancel)]]),
    ["×, pressed,", () => page.click(cross)], ["Esc", () => page.keyboard.press("Escape")]]) {
    await page.click(run);
    await page.waitForSelector("#runbox[open]", { timeout: slack(8000) });
    const [title, cancelShown, crossShown] = await Promise.all([page.textContent("#runhead"), page.isVisible(cancel), page.isVisible(cross)]);
    const controls = `${title}, Cancel ${cancelShown ? "visible" : "hidden"}, × ${crossShown ? "visible" : "hidden"}`;
    if (title !== heading || cancelShown === phone || !crossShown) {
      throw new Error(`AC-138 AC-173 expected ${heading} with × and ${phone ? "hidden" : "visible"} Cancel, got ${controls}`);
    }
    check("AC-138 AC-173 a press opens the task's RUN window with the viewport's close controls", true, controls);
    await close();
    const shut = await until(async () => !(await page.isVisible("#runbox[open]")));
    await page.keyboard.press("Shift+ArrowRight");   // a key after the press: Chrome lights a focused key's ring by it
    const r = await ring(page, run);
    check(`AC-138 ${how} on RUN's window, a key typed after, leaves no focus ring on the card's play key`, shut && !r.lit && !r.focused, JSON.stringify(r));
  }
  await page.focus(card(a));
  await tabKey(page);
  const r = await ring(page, run);
  check("AC-138 Tab still reaches the card's play key and rings it", r.focused && r.lit && await page.isVisible(run), JSON.stringify(r));

  // An unrelated task's six column reads arrive after Tab: the focused key's DOM survives the draw.
  const refresh = await hold(page, "**/api/tasks?**", "GET");
  try {
    await j(`/api/tasks/${b}`, "PATCH", { title: "Refreshed beside the focused play key" });
    const held = await until(() => refresh.sent() >= 6);
    refresh.release();
    const drawn = await until(async () => await page.textContent(`${card(b)} .ctitle`) === "Refreshed beside the focused play key");
    const kept = await ring(page, run);
    check("AC-138 a held board refresh keeps the play key's keyboard focus and ring", held && drawn && kept.focused && kept.lit && await page.isVisible(run), JSON.stringify(kept));
  } finally { refresh.release(); await refresh.end(); }
  await j(`/api/tasks/${a}`, "PATCH", { title: "Focused task refreshed" });
  const changed = await until(async () => await page.textContent(`${card(a)} .ctitle`) === "Focused task refreshed");
  const replaced = await ring(page, run);
  check("AC-138 replacing the focused card keeps its play key's keyboard focus and ring", changed && replaced.focused && replaced.lit && await page.isVisible(run), JSON.stringify(replaced));
  await shot("run-keyboard-focus");
  await page.keyboard.press("Enter");
  check("AC-138 the refreshed play key still opens RUN from the keyboard", await until(() => page.isVisible("#runbox[open]")));
  await page.keyboard.press("Escape");
  await until(async () => !(await page.isVisible("#runbox[open]")));
  // A custom stylesheet can hide Run on a replacement; restore its card rather than a hidden key.
  await page.focus(card(a));
  await tabKey(page);
  const hide = await page.addStyleTag({ content: `${card(a)}[data-budget="300"] .crun { display: none !important; }` });
  try {
    const changed = await j(`/api/tasks/${a}`, "PATCH", { title: "Task refreshed with Run hidden", budget_minutes: 5 });
    const hidden = changed.code === 200 && await until(async () => await page.textContent(`${card(a)} .ctitle`) === "Task refreshed with Run hidden");
    const state = await page.$eval(card(a), c => ({ card: document.activeElement === c, budget: c.dataset.budget, display: getComputedStyle(c.querySelector(".crun")).display, active: document.activeElement.className }));
    check("AC-138 a refresh hiding Run returns keyboard focus to its card", hidden && !(await page.isVisible(run)) && state.card, JSON.stringify(state));
  } finally { await hide.evaluate(e => e.remove()); }
  for (const id of ids) await j(`/api/task-agents/${id}`, "DELETE");
  for (const id of [a, b]) await j(`/api/tasks/${id}/archive`, "POST", { on: true });
}

const FAKE = new URL("../../scripts/fake_agent.py", import.meta.url).pathname;

/** AC-160 to AC-164: a schedule made in its window, kept on its agent, fired on a fake agent, its task's result on
 *  the board and its firing on the Scheduled page. Its due time is reached by moving its last due back an hour in
 *  this test's own store: of a cadence of every minute the last due time is then under a minute past, in its time. */
export async function liveSchedules(page, live) {
  const { j, card, open, cli } = boardKit(page, live);
  const shot = (name) => live.shots && page.screenshot({ path: `${live.shots}${live.shots.endsWith("-") ? "" : "/"}${name}.png` });
  const project = (await j("/api/task-projects", "POST", { name: "Nightly", dir: live.work })).id;
  const agent = (await j("/api/task-agents", "POST", { project, name: "Night owl", kind: "claude", command: `python3 -I ${FAKE} ${cli} --kind claude`, at_once: 2 })).id;
  const defaultAgent = (await j("/api/task-agents", "POST", { project: "default", name: "Preview owl", kind: "claude", command: "claude" })).id;
  await open(`?project=${project}`);
  const toggle = "#railsched", says = () => page.textContent("#schedbar .railsum");
  check("AC-163 AC-203 Routines is one strip, folded, by default", await page.textContent(`${toggle} .railword`) === "Routines" && await says() === "none" && await page.getAttribute(toggle, "aria-expanded") === "false" && !(await page.isVisible("#schedgrid")));

  // AC-160: the window, its picker and terminumd's words; the folded strip's + opens it
  await page.click("#schedbar .railadd");
  await page.waitForSelector("#schedbox[open]");
  await page.fill("#schedtitle", "Nightly deps check");
  await page.fill("#schedtext", "FINISHES the check of dependencies.");
  // a choice that says "change" alone is heard too
  const choose = (id) => page.$eval("#schedagent", (s, id) => { s.value = id; s.dispatchEvent(new Event("change", { bubbles: true })); }, id);
  await choose("");
  check("AC-160 no agent chosen is said", await until(async () => await page.textContent("#schederror") === "Choose the agent that runs it."), await page.textContent("#schederror"));
  await choose(agent);
  check("AC-160 an agent chosen, its words go", await until(async () => (await page.textContent("#schedline")).includes("fake_agent.py") && !(await page.isVisible("#schederror"))), await page.textContent("#schederror"));
  await page.selectOption("#schedkind", "minutes");
  await page.selectOption("#schedevery", "15");
  check("AC-160 the picker writes cron fields and terminumd says the next runs", await until(async () => await page.textContent("#schedfields") === "*/15 * * * *" && /^Every 15 minutes\. Next: .+, .+, .+/.test(await page.textContent("#schednext"))), await page.textContent("#schednext"));
  check("AC-160 what the agent gets stands open before Save", await page.evaluate(() => document.getElementById("schedwhat").open));
  check("AC-160 what the agent gets: the prompt and its command", (await page.textContent("#schedprompt")).includes("A scheduled run of terminum's schedule SCH-? \"Nightly deps check\" (every 15 minutes)") && (await page.textContent("#schedline")).includes("fake_agent.py"), await page.textContent("#schedprompt"));
  // where it runs, in terminumd's words: a schedule left in Default is said to reach no board before Save
  const place = () => page.textContent("#schedplace");
  check("AC-160 where it runs: the project's folder and board", await until(async () => await place() === `${live.work}, with the board of Nightly`), await place());
  // Each project's preview needs an agent of that project, including Default (AC-137).
  await page.selectOption("#schedproj", "default");
  await choose(defaultAgent);
  check("AC-160 in Default it says the agent reaches no board", await until(async () => (await place()).includes("in no project: the agent reaches only this run's own task, no board.")), await place());
  await page.selectOption("#schedproj", project);
  await choose(agent);
  await j(`/api/task-agents/${defaultAgent}`, "DELETE");
  await page.selectOption("#schedkind", "cron");
  await page.fill("#schedcron", "0 24 * * *");
  check("AC-160 a field out of its range is refused in the window", await until(async () => await page.textContent("#schederror") === "The hour \"24\" is not 0 to 23."), await page.textContent("#schederror"));
  await page.selectOption("#schedkind", "hours");
  await page.selectOption("#schedevery", "1");
  await page.selectOption("#schedkind", "minutes");
  check("AC-160 another kind's number is not carried over: 1 hour is not every minute", await page.inputValue("#schedevery") === "20", await page.inputValue("#schedevery"));
  await page.selectOption("#schedkind", "weekly");
  await page.click('#whendays button:has-text("Fri")');
  check("AC-160 weekly days are keys", await until(async () => (await page.textContent("#schedfields")).endsWith("* * 1,5")), await page.textContent("#schedfields"));
  // its window on one grid, the weekly kind's parts shown: every label and field on the form's edge, the prompt a field (its well, its text where a
  // field's is), When's fields as tall as the others, the tick on its field's middle
  const grid = await page.evaluate(() => {
    const f = document.querySelector("#schedbox form").getBoundingClientRect(), at = (q) => document.querySelector(q).getBoundingClientRect();
    const css = (q) => getComputedStyle(document.querySelector(q)), textX = (q) => Math.round(at(q).x - f.x + parseFloat(css(q).paddingLeft));
    const middle = (q) => at(q).y + at(q).height / 2;
    return { edges: ["#schedtitle", "#schedtext", "#schedproj", "#schedwhen", "#schedkind", "#whendays", "#schedbudget", "#schedwhat", "#schedwhat .runfacts", "#schedprompt"].map((q) => Math.round(at(q).x - f.x)),
      text: [textX("#schedtitle"), textX("#schedprompt")], sizes: [css("#schedtitle").fontSize, css("#schedprompt").fontSize], well: css("#schedprompt").boxShadow !== "none",
      heights: ["#schedtitle", "#schedkind", "#schedtime"].map((q) => Math.round(at(q).height)), tick: Math.round(middle("#schedpaused") - middle("#schedbudget")),
      gaps: [Math.round(at("#schedtext").y - at("#schedbox .edithead").bottom), Math.round(at("#schedproj").y - at("#schedtext").bottom)] };
  });
  check("AC-160 the schedule window's parts stand on one edge, the prompt a field with a field's text inset",
    grid.edges.every((x) => x === 0) && grid.text[0] === grid.text[1] && grid.well && grid.sizes[0] === grid.sizes[1], JSON.stringify(grid));
  check("AC-160 Text's head stands 4px over its text, as a label; the parts stand apart", grid.gaps[0] === 4 && grid.gaps[1] > grid.gaps[0], JSON.stringify(grid));
  check("AC-160 When's fields are as tall as the others; Paused stands on its field's middle",
    grid.heights.every((h) => Math.abs(h - grid.heights[0]) <= 1) && Math.abs(grid.tick) <= 1, JSON.stringify(grid));
  await page.selectOption("#schedkind", "minutes");
  await page.selectOption("#schedevery", "1");
  check("AC-160 runs a minute apart are taken", await until(async () => await page.textContent("#schedfields") === "*/1 * * * *" && /^Every minute\. Next: /.test(await page.textContent("#schednext"))), await page.textContent("#schednext"));
  // Cancel must be the only possible cause of a run here. The every-minute cadence is restored
  // after its dialogs; save a date at least a month away so a minute boundary cannot fire it.
  const quietCron = `0 0 1 ${(new Date().getMonth() + 2) % 12 + 1} *`;
  await page.selectOption("#schedkind", "cron");
  await page.fill("#schedcron", quietCron);
  await page.fill("#schedbudget", "");
  await page.click("#schedok");
  check("AC-160 no budget is refused, the window stays", await until(async () => await page.textContent("#schederror") === "A scheduled run needs a time budget: no human watches it.") && await page.isVisible("#schedbox[open]"));
  await page.fill("#schedbudget", "20");
  await shot("schedule-window");
  await page.click("#schedok");
  check("AC-160 Save keeps it and closes the window", await until(async () => !(await page.isVisible("#schedbox[open]"))));
  check("AC-163 AC-203 the strip counts it and says its next run", await until(async () => /^1 · next SCH-\d+ /.test(await says())), await says());
  await page.click(toggle);
  // a press with the pointer leaves no focus ring round the key it pressed: the ring is the keyboard's (docs/UI-GUIDELINES.md "Focus")
  await page.keyboard.press("Shift+ArrowRight");     // a key after the press: Chrome lights a focused key's ring by it
  let r = await ring(page, toggle);
  check("AC-163 the pressed Routines rail, then a key typed, draws no focus ring", !r.lit, JSON.stringify(r));
  const sched = "#schedgrid .schedcard";
  check("AC-163 open, its card: key, title, cadence, next run, agent", await until(async () => {
    const t = await page.textContent(sched).catch(() => "");
    return /SCH-\d+/.test(t) && t.includes("Nightly deps check") && t.includes(`Cron ${quietCron}`) && /next /.test(t) && t.includes("Night owl");
  }), await page.textContent(sched).catch(() => ""));
  check("AC-163 its card has no colored stripe along its side: the agent's dot and name say whose it is", await page.$eval(sched, (c) => !/inset/.test(getComputedStyle(c).boxShadow) && getComputedStyle(c.querySelector(".cagent"), "::before").width === "7px"),
    await page.$eval(sched, (c) => getComputedStyle(c).boxShadow));
  // AC-182: Run now, a play key at the right of the card's head, asks first, and a press on it is not the card's
  const run = `${sched} .schedrun`;
  const saved = (await j("/api/schedules")).schedules.find((s) => s.project === project);
  const fits = await page.$eval(run, (b) => {
    const [r, c, sev] = [b.getBoundingClientRect(), b.closest(".schedcard").getBoundingClientRect(), b.parentElement.querySelector(".csev").getBoundingClientRect()];
    return { icon: !!b.querySelector("svg") && b.textContent.trim() === "" && /^Run SCH-\d+ now$/.test(b.getAttribute("aria-label")), right: c.right - r.right, gap: r.left - sev.right, h: r.height };
  });
  check("AC-182 Run now is a play key at the right of the card's head", fits.icon && fits.right >= 0 && fits.right <= 16 && fits.gap > 40 && fits.h > 0, JSON.stringify(fits));
  await page.click(run);
  check("AC-182 it asks before it runs, and the schedule's own window stays shut", await until(() => page.isVisible("#confirmbox[open]")) && /Run SCH-\d+ now, on its agent\?/.test(await page.textContent("#confirmbox")) && !(await page.isVisible("#schedbox[open]")),
    await page.textContent("#confirmbox").catch(() => ""));
  await shot("schedule-run-now");
  for (const [how, close] of [["Cancel, pressed,", () => page.click("#confirmbox button[value=\"cancel\"]")], ["Esc on its question", () => page.keyboard.press("Escape")]]) {
    if (!(await page.isVisible("#confirmbox[open]"))) { await page.click(run); await until(() => page.isVisible("#confirmbox[open]")); }
    await close();
    const shut = await until(async () => !(await page.isVisible("#confirmbox[open]")));
    await page.evaluate(() => new Promise(requestAnimationFrame));   // read the first frame after the dialog closed
    r = await ring(page, run);
    check(`AC-182 ${how} leaves no focus ring on the play key`, shut && !r.lit, JSON.stringify(r));
  }
  const afterCancel = (await j("/api/schedules")).schedules.find((s) => s.id === saved.id);
  check("AC-182 Cancel runs nothing", !afterCancel.last, JSON.stringify({ schedule: saved.key, last: afterCancel.last }));
  // Keep the routine quiet through geometry; each intended firing below enables it explicitly.
  await page.focus(run);
  await tabKey(page);
  r = await ring(page, "#newschedule");
  check("AC-163 AC-203 Tab from the last routine reaches its add tile and rings it", r.focused && r.lit, JSON.stringify(r));
  await page.evaluate(() => document.activeElement?.blur());
  const w = await page.evaluate((s) => Math.round(document.querySelector(s).getBoundingClientRect().width), sched);
  const sectionW = await page.$eval("#schedbar .trackitems", (e) => e.clientWidth);
  check("AC-163 a routine fits its responsive section", w > 0 && w <= sectionW, `${w} ${sectionW}`);
  const owl = `#agentbar .agentcard[data-agent="${agent}"]`;
  check("AC-161 its agent shows the kept slot", await until(async () => (await page.$$(`${owl} .agkept`)).length === 1 && /1\/2/.test(await page.textContent(owl))), await page.textContent(owl));
  // more agents than a few rows: the bars scroll, the columns stay
  const crowd = [];
  for (let i = 0; i < 14; i++) crowd.push((await j("/api/task-agents", "POST", { project, name: `Crowd ${i}`, kind: "claude", command: "claude" })).id);
  await page.reload();
  await page.waitForSelector("#board .col", { state: "attached" });
  check("AC-163 this browser remembers it open", await until(() => page.isVisible(sched)));
  const room = await page.evaluate(() => Math.round(document.getElementById("board").getBoundingClientRect().height));
  check("AC-163 the columns keep their room under the pool and the section, however many agents", room > 200, String(room));
  await shot("schedules");
  for (const id of crowd) await j(`/api/task-agents/${id}`, "DELETE");
  // Compare empty and long columns with one agent in this project's pool and no waiting lines.
  // That setup leaves room for whole cards before the long column is added.
  const removed = [];
  for (const a of (await j("/api/tasks/meta")).agents.filter((a) => a.project === project && a.id !== agent)) {
    removed.push([a.id, (await j(`/api/task-agents/${a.id}`, "DELETE")).code]);
  }
  const dismissAsks = async () => {
    while (await page.locator("#asks .x").count()) {
      // Closing hides optimistically: only its successful write makes a reload safe.
      const seen = page.waitForResponse(r => /\/api\/(?:tasks|reports)\/[^/]+\/seen$/.test(r.url()) && r.request().method() === "POST");
      await page.locator("#asks .x").first().click();
      if (!(await seen).ok()) throw new Error("The fixture's waiting line was not marked seen");
    }
  };
  // AC-163: a slow close must finish before the layout's reload, even after its line hides.
  const ask = (await j("/api/tasks", "POST", { title: "Layout fixture waiting line", project })).id;
  await j(`/api/tasks/${ask}`, "PATCH", { status: "FAILED" });
  // A human's own move raises no line: model Dispatcher's move in this private store (AC-117).
  intoStore(live.app, `UPDATE events SET author = 'dispatcher' WHERE kind = 'move'
    AND task = (SELECT id FROM tasks WHERE slug = '${ask}');`);
  await j(`/api/tasks/${ask}/comments`, "POST", { text: "Layout fixture: Dispatcher failed this task." });
  await page.waitForSelector(`#asks [data-task="${ask}"]`);
  const closing = await hold(page, `**/api/tasks/${ask}/seen`, "POST");
  let cleared = false;
  const clearing = dismissAsks().then(() => { cleared = true; }).catch(error => error);
  try {
    const sent = await until(() => closing.sent() > 0);
    await nap(slack(1200));
    check("AC-163 the fixture waits for the held close after its line hides", sent && !cleared && !(await page.locator(`#asks [data-task="${ask}"]`).count()));
  } finally {
    closing.release();
    try { const error = await clearing; if (error) throw error; } finally { await closing.end(); }
  }
  await j(`/api/tasks/${ask}/archive`, "POST", { on: true });
  let readings = 0;
  const bars = async (tasks) => {
    await page.reload();
    await page.waitForSelector(sched);
    await page.waitForSelector(owl);
    await page.evaluate(() => document.fonts.ready);
    const read = () => page.evaluate(() => {
      const heights = ["#agentbar", "#schedbar"].map((bar) => Math.round(document.querySelector(bar).getBoundingClientRect().height));
      const whole = (bar, cards) => {
        const e = document.querySelector(bar), b = e.getBoundingClientRect();
        return e.scrollHeight <= e.clientHeight + 1 && [...document.querySelectorAll(cards)].every((c) => {
          const r = c.getBoundingClientRect();
          return r.height > 0 && r.top >= b.top - 1 && r.bottom <= b.bottom + 1;
        });
      };
      const column = document.querySelector('.col[data-status="TODO"] .cards');
      return { heights, whole: whole("#agentbar", "#agentbar .agentcard") && whole("#schedbar", ".schedcard"),
        agents: document.querySelectorAll("#agentbar .agentcard").length, schedules: document.querySelectorAll(".schedcard").length,
        asks: document.querySelector("#asks").childElementCount, tasks: column.querySelectorAll(".card").length,
        overflow: column.scrollHeight > column.clientHeight + 1 };
    });
    let last = await read();
    readings++;
    const stable = await until(async () => {
      await nap(150);   // the first poll must wait too: two immediate reads can precede an async redraw
      const now = await read(), same = JSON.stringify(now) === JSON.stringify(last);
      last = now;
      return same && now.agents === 1 && now.schedules === 1 && now.asks === 0 && now.tasks === tasks;
    });
    check("AC-163 the layout fixture settles with whole cards and only its own agent", stable && last.whole && last.agents === 1
      && last.schedules === 1 && last.asks === 0 && removed.every(([, code]) => code === 200), JSON.stringify(last));
    return last;
  };
  const over = await bars(0), many = [];
  check("AC-163 the comparison starts over empty columns", over.tasks === 0 && !over.overflow, JSON.stringify(over));
  for (let i = 0; i < 40; i++) many.push((await j("/api/tasks", "POST", { title: `Long column ${i}`, project })).id);
  // AC-163: repeated geometry while the long column is held is not a settled fixture.
  const columns = await hold(page, /\/api\/tasks\?[^#]*status=TODO(?:&|$)/, "GET");
  const before = readings;
  let overLong;
  const measuring = bars(many.length).then(value => { overLong = value; }).catch(error => error);
  try {
    const sent = await until(() => columns.sent() > 0 && readings > before);
    await nap(slack(1200));
    check("AC-163 the fixture waits for its held long column", sent && overLong === undefined);
  } finally {
    columns.release();
    try { const error = await measuring; if (error) throw error; } finally { await columns.end(); }
  }
  check("AC-163 the long column contains all 40 tasks and scrolls", overLong.tasks === many.length && overLong.overflow, JSON.stringify(overLong));
  check("AC-163 long columns take no room from the agents and the schedules over them", overLong.heights.every((h, i) => h >= over.heights[i] - 1)
    && overLong.heights[1] > 60, JSON.stringify({ over: over.heights, overLong: overLong.heights }));
  await shot("schedules-long");
  for (const id of many) await j(`/api/tasks/${id}/archive`, "POST", { on: true });

  // AC-162: due, fired on the fake agent, its result a report in the Inbox and its task DONE (terminum-reports.md AC-272)
  const reportOf = async (task) => (await j("/api/reports")).reports.find((r) => r.source.task === task);
  let s, task;
  for (let firing = 0; firing < 2; firing++) {
    // AC-163: exercise the next firing with a finished predecessor, without relying on a minute boundary.
    s = (await j("/api/schedules")).schedules.find((x) => x.title === "Nightly deps check");
    if (s.last) {
      intoStore(live.app, `UPDATE schedules SET cron = '0 0 1 1 *' WHERE id = '${s.id}'`);
      check("AC-163 AC-272 the previous firing is DONE with its report, its session closed before the next is due", await until(async () => {
        const t = await j(`/api/tasks/${s.last.task}`);
        return t.status === "DONE" && t.session?.closed && !!await reportOf(s.last.task);
      }, 45000), s.last.task);
    }
    intoStore(live.app, `UPDATE schedules SET cron = '*/1 * * * *', last_due = last_due - 3600 WHERE id = '${s.id}'`);
    // Only a new task proves this firing, rather than a preceding run already recorded.
    check("AC-162 due, it makes a task and runs it on its agent", await until(async () => {
      task = (await j("/api/schedules")).schedules.find((x) => x.id === s.id)?.last?.task;
      return task && task !== s.last?.task;
    }, 15000), JSON.stringify({ previous: s.last?.task ?? null, task }));
    check("AC-183 a firing's run keeps Dispatcher and the schedule", await until(() => startOf(live.app, task) === "dispatcher schedule", 15000), startOf(live.app, task));
    intoStore(live.app, `UPDATE schedules SET cron = '0 0 1 1 *' WHERE id = '${s.id}'`);   // no second firing a minute on, under the checks below
    check("AC-162 its task says a schedule made it, and was never in TODO", /^S_[A-Z][A-Z0-9]*-\d+$/.test(task) && !(await j(`/api/tasks/${task}`)).history.some((e) => /TODO/.test(e.text ?? "")), task);
    check("AC-162 AC-272 the agent gives its result: its task is DONE and its result a report in the Inbox, never WAIT FOR HUMAN", await until(async () => { const r = await j(`/api/tasks/${task}`); return r.status === "DONE" && !!await reportOf(task); }, 20000), JSON.stringify((await j(`/api/tasks/${task}`)).history?.map((e) => e.text)));
    // AC-272: no report supersedes another: the previous firing's stays unread beside it
    if (s.last) check("AC-272 the previous firing's report stays, unread", (await reportOf(s.last.task))?.read === false, s.last.task);
    const t = await j(`/api/tasks/${task}`);
    check("AC-162 its history says the schedule and its due time", t.history.some((e) => /^Dispatcher made it from schedule SCH-\d+, due \w{3} \d+ \w{3} \d\d:\d\d\.$/.test(e.text ?? "")), JSON.stringify(t.history.map((e) => e.text)));
    check("AC-163 its window names the schedule", t.schedule?.key === s.key);
    await page.goto(`${live.base}/kanban/${task}`);
    const headings = async (selector) => (await page.locator(selector).allTextContents()).join("|") === "Outcome|Summary|Details|For the human";
    check("AC-166 the legacy result renders as four headings on the board", await until(() => headings("#taskbox .ev-comment .markdown h2")));
    if (firing === 1) {
      await page.goto(`${live.base}/kanban/?report=${(await reportOf(task)).id}`);
      check("AC-272 the same headings render in the Inbox", await until(() => headings(".rpdoc h2")));
      await page.goto(`${live.base}/kanban/${task}`);
    }
    check("AC-163 the window's line opens the schedule", await until(() => page.isVisible(".taskfrom")));
    await page.click(".taskfrom .linklike");
    check("AC-163 …in its own window", await until(() => page.isVisible("#schedbox[open]")) && (await page.textContent("#schedhead")).startsWith(s.key));
    await page.keyboard.press("Escape");
    await open(`?project=${project}`);
    let links;
    check("AC-163 its card says the schedule; the schedule's card its last task", await until(async () => {
      links = await page.evaluate(([task, sched]) => ({
        cfrom: document.querySelector(`${task} .cfrom`)?.textContent ?? null,
        stbox: document.querySelector(`${sched} .stbox`)?.textContent ?? null,
      }), [card(task), sched]);
      return links.cfrom === s.key && links.stbox === task;
    }), JSON.stringify({ previous: s.last?.task ?? null, expected: { cfrom: s.key, stbox: task }, actual: links }));
    if (s.last) check("AC-163 the previous task's card keeps its schedule", await page.textContent(`${card(s.last.task)} .cfrom`) === s.key, s.last.task);
  }

  // AC-164: a later firing closes this finished session before its result is read: with no other room, its own
  // schedule's idle session is closed for it (AC-161), so the agent runs one at once for this step
  const prompts = join(live.app, `prompts-${agent}`);
  const nightOwl = { project, name: "Night owl", kind: "claude", command: `python3 -I ${FAKE} ${cli} --kind claude --prompts ${prompts}` };
  await j(`/api/task-agents/${agent}`, "PATCH", { ...nightOwl, at_once: 1 });
  await page.click(run);
  await page.waitForSelector("#confirmbox[open]");
  const asked = page.waitForResponse(response => response.url().endsWith(`/api/schedules/${s.id}/run`) && response.request().method() === "POST");
  await page.click("#confirmok");
  const next = await (await asked).json();
  check("AC-164 a later firing closes the finished session", next.task && next.task !== task && await until(async () =>
    (await j(`/api/tasks/${task}`)).history.some((e) => e.kind === "told" && e.text === `Session ended: closed for ${s.key}.`), 90000), JSON.stringify(next));
  await j(`/api/task-agents/${agent}`, "PATCH", { ...nightOwl, at_once: 2 });
  let sent;
  check("AC-182 the first line sent to the agent says a human started Run now", await until(() => {
    if (!existsSync(prompts)) return false;
    sent = readFileSync(prompts, "utf8").split("\n").find(line => line.startsWith(`Task ${next.task}:`));
    return Boolean(sent);
  }, 15000) && /, started now by a human\. +FINISHES the check of dependencies\./.test(sent), sent);

  // AC-164: the Scheduled page, this firing rather than the newer one
  const fire = `#fires .fire:has(.stbox[aria-label^="${task} · "])`;
  await page.goto(`${live.base}/scheduled/?schedule=${s.key}`);
  check("AC-164 the Scheduled page lists the firing with its task and status", await until(async () => /DONE/.test(await page.textContent("#fires").catch(() => "")) && (await page.textContent("#fires")).includes(task)), await page.textContent("#fires").catch(() => ""));
  const runNow = `#fires .fire:has(.stbox[aria-label^="${next.task} · "])`;
  await page.click(`${runNow} .fireline`);
  const shown = (await page.locator(`${runNow} .fio`).first().textContent()).split("\n", 1)[0];
  check("AC-182 the Scheduled page shows the human's Run now prompt", shown.endsWith(", started now by a human.") && sent?.startsWith(`${shown} `), shown);
  await page.click(`${fire} .fireline`);
  check("AC-164 a row opens to what went in and came out", await until(async () => { const b = await page.textContent(`${fire} .firebody`); return b.includes("A scheduled run of terminum's schedule") && b.includes("no human started this run or watches it now.") && b.includes("All done."); }), await page.textContent(`${fire} .firebody`));
  // a firing's In, its key pressed, covers the window; Esc gives it back (terminum.md AC-184)
  await page.click(`${fire} .firebody .xbox:has(> .fio) > .xkey`);
  const inFull = (await coversWindow(page, `${fire} .xbox.full`)).covers;
  await page.keyboard.press("Escape");
  check("AC-184 a firing's In covers the window by its key, Esc gives it back", inFull && !(await page.$(".xbox.full")));
  check("AC-164 the head has its key pressed", await page.getAttribute('.mpages a[href="/scheduled/"]', "aria-current") === "page");
  await shot("scheduled-page");

  // AC-270: a reply to the firing's report goes on in its task's conversation, as a human's RUN does, through the gate
  const replied = await reportOf(task);
  const sentReply = await j(`/api/reports/${replied.id}/reply`, "POST", { text: "Which of them break the build? FINISHES" });
  check("AC-270 a reply to a routine's report goes on in its task's conversation", sentReply.code === 200 && sentReply.task === task, JSON.stringify(sentReply));
  // a second reply while the first one's run starts is refused by RUN, and leaves nothing on the task (AC-270)
  const second = await j(`/api/reports/${replied.id}/reply`, "POST", { text: "And the minor ones?" });
  check("AC-270 a reply refused by RUN says why", second.code === 400 && !!second.error, JSON.stringify(second));
  check("AC-270 the reply stands below the report, and its task got the fixed words with it", await until(async () => {
    const [r, t] = [await j(`/api/reports/${replied.id}`), await j(`/api/tasks/${task}`)];
    return r.notes?.some((n) => n.kind === "reply" && n.text === "Which of them break the build? FINISHES")
      && t.history.some((e) => e.kind === "comment" && e.text?.startsWith(`${task}: the human replied to your report ${replied.id}. Answer below it`) && e.text.endsWith("Which of them break the build? FINISHES"));
  }, 20000), JSON.stringify((await j(`/api/tasks/${task}`)).history?.slice(-4).map((e) => e.text)));
  // …its run starts, then ends and its session closes as any finished run's, so what follows finds the routine as before (AC-125)
  check("AC-270 the reply starts its task's run again", await until(async () => (await j(`/api/tasks/${task}`)).history.some((e) => /moved it from DONE to IN PROGRESS/.test(e.text ?? "")
    && e.at >= (sentReply.at ?? 0)), 20000) || (await j(`/api/tasks/${task}`)).status === "IN PROGRESS", (await j(`/api/tasks/${task}`)).status);
  check("AC-270 the reply's run ends with no second report of its result", await until(async () => { const t = await j(`/api/tasks/${task}`); return t.status === "DONE" && t.session?.closed
    && t.history.filter((e) => /to DONE/.test(e.text ?? "")).length >= 2
    && t.history.filter((e) => e.kind === "comment" && e.text?.startsWith(`${task}: the human replied`)).length === 1
    && (await j("/api/reports")).reports.filter((r) => r.source.task === task).length === 1; }, 45000), JSON.stringify((await j(`/api/tasks/${task}`)).history.slice(-6).map((e) => e.text)));

  // AC-161: an agent running schedules is not deleted; a schedule deleted leaves its tasks
  const kept = await j(`/api/task-agents/${agent}`, "DELETE");
  check("AC-161 an agent with schedules is not deleted", kept.code === 400 && /runs schedules SCH-\d+: give them another agent first\./.test(kept.error ?? ""), JSON.stringify(kept));
  // AC-160: deleting a project must not silently change where its standing RUN executes.
  const deleteProject = async () => {
    await open(`?project=${project}`);
    await page.click("#fproject summary");
    await page.click('#fproject .projrow:has-text("Nightly") .projedit');
    await page.waitForSelector("#projectbox[open]");
    await page.click("#projectdelete");
    await page.waitForSelector("#confirmbox[open]");
    await page.click("#confirmok");
  };
  await deleteProject();
  check("AC-160 deleting a project names its schedule and keeps it", await until(async () => await page.textContent("#toast") === `Nightly has schedules ${s.key}: move or delete them first.`)
    && (await j("/api/tasks/meta")).projects.some((p) => p.id === project), await page.textContent("#toast"));
  const gone = await j(`/api/schedules/${s.id}`, "DELETE"), stays = await j(`/api/tasks/${task}`);
  check("AC-160 deleted, its tasks stay", gone.code === 200 && stays.status === "DONE", JSON.stringify({ gone, status: stays.status }));
  await deleteProject();
  check("AC-160 a deleted schedule no longer blocks deleting its project", await until(async () => !(await j("/api/tasks/meta")).projects.some((p) => p.id === project))
    && (await j(`/api/tasks/${task}`)).project === "default" && (await j("/api/tasks/meta")).agents.find((a) => a.id === agent)?.project === "default");
  const moved = (await j(`/api/tasks/${task}`)).id;
  await page.goto(`${live.base}/scheduled/?schedule=${s.key}`);
  check("AC-160 the deleted project's schedule keeps its firing history", await until(() => page.isVisible(`#fires .fire:has(.stbox[aria-label^="${moved} · "])`)));
}
