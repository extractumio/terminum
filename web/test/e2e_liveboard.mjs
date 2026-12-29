// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// The board against a real private terminumd and tmux (e2e_live.mjs; terminum-kanban.md AC-105 to
// AC-111, AC-113): `node web/test/e2e_live.mjs board chromium` runs this alone.
import fs from "node:fs";
import path from "node:path";
import { check, until, within } from "./check.mjs";
import { pressCard, showColumnOf } from "./boardkit.mjs";

const PNG = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==", "base64");

export async function liveBoard(page, { base, tmux, work, app, shots }) {
  await sameKinds(page, base, false);
  const card = (id) => `.card[data-id="${id}"]`;
  const inColumn = (status) => page.evaluate((s) => [...document.querySelectorAll(`.col[data-status="${s}"] .card`)].map((c) => c.dataset.id), status);
  // other suites' projects on the board: none is chosen for a new task (AC-106), so these checks choose Default
  const defaultIfNone = async () => { if (await page.inputValue("#newproj") === "") await page.selectOption("#newproj", "default"); };
  const make = async (title, { severity, text } = {}) => {
    await page.click("#newtask");
    await page.waitForSelector("#newbox[open]");
    await defaultIfNone();
    await page.fill("#newtitle", title);
    if (text !== undefined) await page.fill("#newtext", text);
    if (severity) await page.selectOption("#newsev", severity);
    await page.click("#newcreate");
    await page.waitForSelector("#newbox", { state: "hidden", timeout: 5000 });
  };
  // a card comes when terminumd told the page: it takes a moment after its window closed
  const idOf = async (title) => {
    let id;
    await until(async () => (id = await page.evaluate((t) => [...document.querySelectorAll(".card")].find((c) => c.querySelector(".ctitle").textContent === t)?.dataset.id, title)));
    return id;
  };

  await page.goto(`${base}/`);
  check("AC-105 / leads to /sessions/", new URL(page.url()).pathname === "/sessions/", page.url());
  await page.click('.nav-head .sections a[href^="/kanban/"]');
  await page.waitForSelector("#board .col", { timeout: 5000 });
  check("AC-105 Kanban in the sections' switcher loads /kanban/ (AC-167)", new URL(page.url()).pathname === "/kanban/", page.url());
  const heads = await page.evaluate(() => [...document.querySelectorAll('.col:not([hidden]) .colhead span:first-child')].map((h) => h.textContent));
  check("AC-105 five columns where no project shown integrates (terminum-integration.md AC-193)", heads.join() === "TODO,IN PROGRESS,WAIT FOR HUMAN,FAILED,DONE", heads.join());

  // the window: a title, Markdown, a file dropped in, in TODO
  await page.click("#newtask");
  await defaultIfNone();
  await page.fill("#newtitle", "Fix the retry loop");
  await page.fill("#newtext", "**why**\n<img src=x onerror=\"window.ranit=1\">\n");
  const shot = path.join(work, "shot.png");
  fs.writeFileSync(shot, PNG);
  await page.setInputFiles("#newpick", shot);
  await within("AC-106 a file kept links at the cursor", () => page.waitForFunction(() => document.getElementById("newtext").value.includes("/api/task-files/"), null, { timeout: 5000 }));
  await page.click("#newtabs button:has-text(\"Preview\")");
  await within("AC-106 Preview renders the Markdown", () => page.waitForSelector("#newshown strong", { timeout: 5000 }));
  check("AC-106 raw HTML stays off in Preview", await page.evaluate(() => !document.querySelector("#newshown img:not([data-raw])") && !window.ranit));
  await within("AC-109 a task's own picture shows, fetched with the sign-in", () => page.waitForFunction(() => document.querySelector("#newshown img")?.naturalWidth > 0, null, { timeout: 5000 }));
  await page.click("#newtabs button:has-text(\"Write\")");
  // A draft survives a reload even when terminumd cannot read its attachment.
  const taskLink = (await page.inputValue("#newtext")).match(/\/api\/task-files\/([0-9a-f]{32})/);
  const storedShot = path.join(app, "attachments", taskLink[1]);
  await page.click("#newclose");
  fs.chmodSync(storedShot, 0o000);
  try {
    await page.reload();
    await page.waitForSelector("#board .col");
    const checked = page.waitForResponse((r) => r.url() === `${base}${taskLink[0]}` && r.request().method() === "HEAD", { timeout: 5000 });
    await page.click("#newtask");
    const response = await checked;
    check("AC-109 HEAD answers 500 when the attachment cannot be read", response.status() === 500, String(response.status()));
    check("AC-106 a draft survives closing and a reload", await page.inputValue("#newtitle") === "Fix the retry loop", await page.inputValue("#newtitle"));
    check("AC-106 the restored draft keeps the unreadable file and its link", (await page.textContent("#newfiles")).includes("shot.png")
      && (await page.inputValue("#newtext")).includes(taskLink[0]) && await page.textContent("#newerror") === "");
  } finally {
    fs.chmodSync(storedShot, 0o600);
  }
  await page.fill("#newtitle", "");
  await page.click("#newcreate");
  check("AC-106 no title is refused by terminumd, said in place, the window stays", await until(async () => await page.textContent("#newerror") === "Title: 1–200 characters") && await page.isVisible("#newbox"));
  await page.fill("#newtitle", "Fix the retry loop");
  await page.click("#newcreate");
  await page.waitForSelector("#newbox", { state: "hidden", timeout: 5000 });
  await page.waitForFunction(() => document.querySelector('.col[data-status="TODO"] .card'), null, { timeout: 5000 });
  const first = await idOf("Fix the retry loop");
  check("AC-106 it stands in TODO with its project's ID (AC-148)", /^[A-Z][A-Z0-9]*-\d+$/.test(first ?? "") && (await inColumn("TODO")).includes(first), first);
  await page.click("#newtask");
  check("AC-106 the draft went with Create", await page.inputValue("#newtitle") === "");
  await page.click("#newdiscard");
  // TODO's head: a [+] just before its count opens the same window, the draft with it
  const plus = await page.evaluate(() => {
    const h = document.querySelector('.col[data-status="TODO"] .colhead'), b = h.querySelector(".new");
    const fits = () => { const r = b.getBoundingClientRect(), o = h.getBoundingClientRect(); return r.top >= o.top && r.bottom <= o.bottom; };
    const atRest = fits(), root = document.documentElement.style;
    root.setProperty("--icon-key-list", "40px"); root.setProperty("--row-inset", "8px");   // a touch screen's sizes, as tokens.css sets them
    const touch = fits();
    root.removeProperty("--icon-key-list"); root.removeProperty("--row-inset");
    return { beforeCount: b.nextElementSibling?.classList.contains("colsort"), label: b.getAttribute("aria-label"), others: document.querySelectorAll(".colhead .new").length, atRest, touch };
  });
  check("AC-106 TODO's head holds a [+] before its sort keys and count", plus.beforeCount && plus.label === "New task", JSON.stringify(plus));
  check("AC-106 the [+] stands inside its head, a touch screen's size too", plus.atRest && plus.touch, JSON.stringify(plus));
  check("AC-106 only TODO's head has one", plus.others === 1, String(plus.others));
  await page.click('.col[data-status="TODO"] .colhead .new');
  await page.waitForSelector("#newbox[open]");
  await page.fill("#newtitle", "From the head");
  await page.click("#newclose");
  await page.click("#newtask");
  check("AC-106 the head's [+] keeps the same draft as New task", await page.inputValue("#newtitle") === "From the head", await page.inputValue("#newtitle"));
  await page.click("#newdiscard");
  await page.click("#confirmok");   // what was typed goes only when asked
  await page.waitForSelector("#newbox", { state: "hidden" });

  // severity order, new on top of its own
  await make("second p2");
  await make("urgent", { severity: "P0" });
  const [second, urgent] = [await idOf("second p2"), await idOf("urgent")];
  // this test's own cards: an earlier check may have left tasks on the same board
  const ours = async () => (await inColumn("TODO")).filter((id) => [first, second, urgent].includes(id)).join();
  await until(async () => (await ours()).split(",").length === 3);
  check("AC-105 a column reads by severity, new on top of its own", await ours() === [urgent, second, first].join(), await ours());
  await page.dragAndDrop(card(first), card(second), { targetPosition: { x: 20, y: 3 } });
  check("AC-105 fixed sorting ignores an in-column drop", await ours() === [urgent, second, first].join(), await ours());

  // a human moves a task by running it: a drag across columns moves nothing (AC-138); the test places it by the route
  await page.waitForTimeout(300);   // the order's own read is in: a drag begun on a column being rebuilt is lost
  await page.dragAndDrop(card(urgent), await page.isVisible(".colpanel") ? ".colpanel" : '.col[data-status="DONE"]');   // the panel beside TODO, a phone's column (AC-105)
  await page.waitForTimeout(300);
  check("AC-138 a drag across columns moves nothing", (await inColumn("TODO")).includes(urgent) && !(await inColumn("DONE")).includes(urgent));
  check("AC-138 a card has no key to move it, its play key opens the run window", !(await page.$(".cmove")) && !(await page.$("#movebox")) && !!(await page.$(`${card(second)} .crun`)));
  const place = (id, status) => page.evaluate(([id, status]) => fetch(`/api/tasks/${id}`, { method: "PATCH", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ status }) }).then((r) => r.status), [id, status]);
  await place(second, "WAIT FOR HUMAN");
  check("AC-107 a card placed shows in its column", await until(async () => (await inColumn("WAIT FOR HUMAN")).includes(second)));
  await place(urgent, "DONE");
  check("AC-107 and goes on its own to another", await until(async () => (await inColumn("DONE")).includes(urgent)));
  await pressCard(page, second);
  await page.waitForSelector("#taskbox[open] .history");
  check("AC-105 a card's window has its own address", new URL(page.url()).pathname === `/kanban/${second}`, page.url());
  check("AC-107 its status is no field to change", !(await page.$('#taskbody .fieldgrid label:has-text("Status") select')) && /WAIT FOR HUMAN/.test(await page.textContent("#taskbody .fieldvalue")));
  check("AC-107 its history says who moved it", /moved it from TODO to WAIT FOR HUMAN/.test(await page.textContent("#taskbody .history")));

  // a comment: Save keeps it, nothing moves
  await page.fill(".newcomment textarea", "Use **v2**");
  await page.click('#taskacts button:has-text("Save")');
  check("AC-108 Save keeps the comment, the window open and its field empty", await until(async () => await page.inputValue(".newcomment textarea") === "") && await page.isVisible("#taskbox[open]"));
  // its card pressed again as the window closes, before the close's Back lands (a popstate, later):
  // the window it opens stays, at its address
  await page.evaluate((sel) => new Promise((done) => {
    // a folded card's first press shows it whole (terminum-kanban.md AC-159): pressed until it opens
    const press = () => { const c = document.querySelector(sel); if (c.matches(".compact:not(.open)")) c.click(); c.click(); };
    document.getElementById("taskbox").addEventListener("close", () => queueMicrotask(() => { press(); done(); }), { once: true });
    document.getElementById("taskclose").click();
  }), card(second));
  await page.waitForTimeout(800);
  check("AC-105 a card pressed as its window closes opens and stays, at its address",
    (await page.isVisible("#taskbox[open]")) && new URL(page.url()).pathname === `/kanban/${second}`, page.url());
  await within("AC-108 a comment shows as Markdown", () => page.waitForSelector("#taskbody .ev-comment .markdown strong", { timeout: 5000 }));
  check("AC-108 Save moves nothing", (await inColumn("WAIT FOR HUMAN")).includes(second));
  // an edit of the text
  await page.click('.tasktext button[aria-label="Edit"]');
  await page.fill(".tasktext textarea", "typed and not saved");
  await page.selectOption("#taskbody .fieldgrid label:has-text(\"Severity\") select", "P3");
  await page.waitForTimeout(500);
  check("AC-107 a field changed keeps a text being typed", await page.inputValue(".tasktext textarea") === "typed and not saved");
  await page.fill(".tasktext textarea", "new **text**");
  await page.click('.tasktext button:has-text("Preview")');   // Write and Preview as a new task's (AC-106)
  await within("AC-106 an open task's text being edited shows its Markdown in Preview", () => page.waitForSelector(".tasktext .xbox > .markdown:not([hidden]) strong", { timeout: 5000 }));
  await page.click('.tasktext button:has-text("Write")');
  await page.click('.tasktext button:has-text("Save")');
  check("AC-107 a text changed says so", await until(async () => /changed its text/.test(await page.textContent("#taskbody .history"))));
  // a comment deleted and a purge go through terminumd's write checks
  await page.click('.ev-comment button[aria-label="Delete"]');
  await page.click("#confirmok");
  check("AC-108 a comment is deleted", await until(() => page.evaluate(() => !document.querySelector("#taskbody .ev-comment"))));
  check("AC-108 and the history says who did it", /deleted a comment/.test(await page.textContent("#taskbody .history")));
  await page.click('.tasktext button[aria-label="Edit"]');   // Purge text stands by the text being edited
  await page.click('.tasktext button:has-text("Purge text")');
  await page.click("#confirmok");
  check("AC-109 a text is purged", await until(async () => /purged its text/.test(await page.textContent("#taskbody .history"))));
  await page.click("#taskclose");
  await page.waitForFunction(() => location.pathname === "/kanban/");   // closing goes Back, which would cut the load below short

  // a deep link, files by header only
  await page.goto(`${base}/kanban/${first}`);
  await within("AC-105 /kanban/T-n opens its window", () => page.waitForSelector("#taskbox[open]", { timeout: 5000 }));
  check("AC-109 its picture is listed", (await page.textContent("#taskbody .filelist")).includes("shot.png"));
  const seen = await page.evaluate(async () => {
    const m = /\/api\/task-files\/([0-9a-f]{32})/.exec(document.querySelector("#taskbody").innerHTML);
    return m?.[1] ?? [...document.querySelectorAll("img[data-raw]")].map((i) => i.dataset.raw)[0]?.split("/").pop();
  });
  const bare = await fetch(`${base}/api/task-files/${seen}`).then((r) => r.status);
  check("AC-109 a file needs the header sign-in", bare === 401, String(bare));
  const secret = await page.evaluate(() => localStorage.getItem("tm.session"));
  const byAddress = await fetch(`${base}/api/task-files/${seen}?t=${secret}`).then((r) => r.status);
  check("AC-09 never an address", byAddress === 401, String(byAddress));
  const head = (id) => page.evaluate(async (f) => (await fetch(`/api/task-files/${f}`, { method: "HEAD" })).status, id);
  check("AC-108 a draft asks whether its file is kept: HEAD answers 200", await head(seen) === 200);
  await page.click("#taskbody .filelist button[aria-label^=\"Delete\"]");
  await page.click("#confirmok");
  check("AC-109 a file can be deleted for good", await until(async () => /deleted the file shot.png/.test(await page.textContent("#taskbody .history"))));
  check("AC-109 its bytes are gone", await page.evaluate(async (id) => (await fetch(`/api/task-files/${id}`)).status, seen) === 404);
  check("AC-108 and a gone file answers HEAD 404", await head(seen) === 404);
  await page.click("#taskclose");

  // a session: one IN PROGRESS at a time, closed is said
  const pane = tmux("new-window", "-d", "-P", "-F", "#{pane_id}", "-n", "boardwork", "-c", work);
  let key = null;
  await until(async () => (key = await page.evaluate(async (p) => (await (await fetch("/api/tasks/meta")).json()).sessions.find((s) => s.key.endsWith(`:${p}`))?.key, pane)), 8000);
  check("AC-113 a session can be chosen", typeof key === "string", String(key));
  await page.reload();
  await page.waitForSelector("#board .col");
  const linked = await page.evaluate(async ({ a, b, k }) => {
    const p = (id, body) => fetch(`/api/tasks/${id}`, { method: "PATCH", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) });
    await p(a, { session: k });
    await p(b, { session: k });
    const one = await p(a, { status: "IN PROGRESS" });
    const two = await p(b, { status: "IN PROGRESS" });
    return { one: one.status, two: two.status, why: (await two.json()).error };
  }, { a: first, b: second, k: key });
  check("AC-113 a session holds one IN PROGRESS", linked.one === 200 && linked.two === 400 && /already works on/.test(linked.why), JSON.stringify(linked));
  await page.goto(`${base}/sessions/`);
  await page.waitForSelector(`#sessions .item[data-id="${key}"] .taskmark`, { timeout: 8000 });
  check("AC-113 its row shows its open tasks", (await page.textContent(`#sessions .item[data-id="${key}"]`)).includes(first));
  await page.click(`#sessions .item[data-id="${key}"]`, { button: "right" });
  await page.click('#rowmenu button[data-action="close"]');
  check("AC-113 closing it names them", (await page.textContent("#confirmtext")).includes(`${first}, ${second} are open in it.`), await page.textContent("#confirmtext"));
  await page.click('#confirmbox button[value="cancel"]');
  await page.click(`#sessions .item[data-id="${key}"]`, { button: "right" });
  await page.click('#rowmenu button[data-action="newtask"]');
  await page.waitForSelector("#newbox[open]", { timeout: 8000 });
  check("AC-106 New Task in a row's menu fills in its session", await page.inputValue("#newsession") === key, await page.inputValue("#newsession"));
  check("AC-106 and leaves the address clean", new URL(page.url()).search === "", page.url());
  await page.click("#newdiscard");
  await showColumnOf(page, first);
  await page.click(`.col[data-status="IN PROGRESS"] .card[data-id="${first}"] .ctitle`);
  await page.waitForSelector("#taskbox[open]");
  await page.click("#taskclose");
  tmux("kill-pane", "-t", pane);
  check("AC-113 a closed session is said on the card", await until(async () => /session closed/.test(await page.textContent(card(first))), 10000), await page.textContent(card(first)));
  check("AC-113 and it leaves IN PROGRESS for FAILED: nobody works on it", await until(async () => (await inColumn("FAILED")).includes(first), 10000), JSON.stringify(await inColumn("FAILED")));
  // why it failed, first in its window, as terminumd says it (AC-296); the column shown stays the later checks'
  const shown = await page.$eval('#colswitch button[aria-selected="true"]', (b) => b.offsetWidth ? b.dataset.status : "").catch(() => "");
  await pressCard(page, first);
  await page.waitForSelector("#taskbox[open] .leads .ev-failure .evrecover");
  const why = await page.$eval("#taskbox .leads", (lead) => ({ heading: lead.querySelector("h3").textContent, who: lead.querySelector(".evhead strong").textContent,
    why: lead.querySelector(".markdown").textContent.trim(), label: lead.querySelector(".evrecover .stbox").textContent, steps: lead.querySelector(".evrecover p").textContent }));
  check("AC-296 its window leads with why it failed, that it can be run again and how", why.heading === "Why it failed" && why.who === "Dispatcher"
    && why.why === "Its session closed with this task open, without a result; terminum has no record of who closed it: its shell may have ended (exit, Ctrl+D), or tmux closed it." && why.label === "Recoverable" && why.steps === "Press Run: a new conversation starts with the task's text and its comments.", JSON.stringify(why));
  await page.click("#taskclose");
  if (shown) await page.click(`#colswitch button[data-status="${shown}"]`);

  // a project made on the board, in the session list too; filters in the URL
  await page.click("#fproject summary"); await page.click("#newproject");
  await page.fill("#projectname", "Billing");
  await page.press("#projectname", "Enter");
  await page.waitForFunction(() => document.querySelector("#projecthead").textContent === "Billing", null, { timeout: 5000 });
  await page.click("#projectok");
  await page.waitForSelector("#projectbox", { state: "hidden", timeout: 5000 });
  await page.click("#fproject summary");
  check("AC-110 a project made on the board is offered", await until(() => page.isVisible('#fproject .projrow:has-text("Billing")')));
  check("AC-111 a picker floats on its own background, never its text over a column's", await page.evaluate(() => { const c = getComputedStyle(document.querySelector("#fproject > div")).backgroundColor; return c !== "rgba(0, 0, 0, 0)" && c !== "transparent"; }));
  check("AC-92 a project's color on the board is the session list's: its tokens are here too", await page.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue("--proj-l").trim() !== ""));
  await page.keyboard.press("Escape");
  // two projects shown: the new task's goes nowhere unasked, Default least of all
  const NO_PROJECT = "Choose the project to make it in.";
  await page.click("#fproject summary"); await page.click('#fproject button:has-text("All projects")');
  await page.click("#newtask");
  check("AC-106 with several projects shown none is chosen, and the window says so", await until(async () => await page.inputValue("#newproj") === "" && await page.textContent("#newerror") === NO_PROJECT), await page.textContent("#newerror"));
  await page.fill("#newtitle", "where does it go");
  await page.click("#newcreate");
  check("AC-106 Create with no project is refused in terminumd's words, the window kept", await until(async () => await page.textContent("#newerror") === NO_PROJECT) && await page.isVisible("#newtitle"));
  await page.selectOption("#newproj", { label: "Billing" });
  check("AC-106 a project chosen clears the warning", await until(async () => !(await page.isVisible("#newerror"))));
  await page.fill("#newtitle", "");
  await page.click("#newdiscard");
  await page.click("#fproject summary"); await page.click("#newproject");
  await page.fill("#projectname", "Billing");
  await page.press("#projectname", "Enter");
  check("AC-110 a taken name is said, and stays open", await until(async () => /already named Billing/.test(await page.textContent("#projecterror"))) && await page.isVisible("#projectbox"));
  await page.click('#projectbox button[value="cancel"]');
  await page.click("#fproject summary");
  // a task's change the menu does not show leaves it as drawn: a press meanwhile takes (CI run 42819145517)
  const row = await page.waitForSelector('#fproject .projrow button:has-text("Default")');
  await page.evaluate((id) => fetch(`/api/tasks/${id}`, { method: "PATCH", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ text: "read again" }) }), second);
  await new Promise((r) => setTimeout(r, 1500));   // past the board's read again
  check("AC-111 a change the menu does not show leaves it as drawn, and open", await row.evaluate((b) => b.isConnected) && await page.isVisible('#fproject .projrow button:has-text("Default")'));
  await page.click('#fproject .projrow button:has-text("Default")');
  await page.click("#fseverity summary");
  await page.click('#fseverity label:has-text("P0")');
  check("AC-111 a filter is kept in the URL", await until(() => /severity=P0/.test(page.url()) && /project=default/.test(page.url())), page.url());
  check("AC-111 and holds on the columns", await until(async () => (await inColumn("DONE")).join() === urgent && (await inColumn("IN PROGRESS")).length === 0));
  await page.reload();
  await page.waitForSelector("#board .col");
  check("AC-111 a reload keeps it", await until(async () => (await inColumn("DONE")).join() === urgent));
  // every key of the head shown, a filter on: none stands over another as the board narrows
  const over = [];
  for (const width of [1100, 1200, 1300, 1400]) {   // the last the run's own size
    await page.setViewportSize({ width, height: 900 });
    if (shots) await page.screenshot({ path: path.join(shots, `board-head-${width}.png`), clip: { x: 0, y: 0, width, height: 140 } });
    over.push(...(await page.evaluate(() => {
      const keys = [...document.querySelectorAll("#bar :is(button, summary, .search)")].filter((e) => e.getClientRects().length && !e.closest(".pick > .box"));
      const meet = (a, b) => a.left < b.right - 1 && b.left < a.right - 1 && a.top < b.bottom - 1 && b.top < a.bottom - 1;
      return keys.flatMap((a, i) => keys.slice(i + 1).filter((b) => !a.contains(b) && !b.contains(a) && meet(a.getBoundingClientRect(), b.getBoundingClientRect())).map((b) => `${a.id || a.textContent} over ${b.id || b.textContent}`));
    })).map((m) => `${width}: ${m}`));
  }
  check("AC-111 the head's keys never stand over one another, the window 1100 to 1400 wide", over.length === 0, over.join("; "));
  await page.click("#clearfilters");
  check("AC-111 Clear filters takes off severity, the project stays", await until(() => !/severity/.test(page.url()) && /project=default/.test(page.url())), page.url());
  check("AC-111 and shows the project's", await until(async () => (await inColumn("FAILED")).includes(first)));
  await page.click("#fproject summary");
  await page.click('#fproject button:has-text("All projects")');
  await page.goto(`${base}/kanban/?q=${encodeURIComponent("retry")}`);
  check("AC-111 Find reads the URL", await until(async () => (await inColumn("FAILED")).join() === first && (await inColumn("DONE")).length === 0));

  // the session list shows the empty project
  await page.click('.nav-head .sections a[href="/sessions/"]');
  await page.waitForFunction(() => document.querySelectorAll("#sessions .item").length > 0, null, { timeout: 10000 });
  check("AC-110 and the session list shows it, with no session", await until(() => page.isVisible('#sessions section.project .label:has-text("Billing")')));
  await page.click('#sessions section.project:has(.label:has-text("Billing")) > h2', { button: "right" });
  await page.click('#rowmenu button[data-action="deleteproject"]');
  check("AC-110 Delete Project says what moves", /Its 0 sessions and 0 tasks move to Default; nothing is closed\./.test(await page.textContent("#confirmtext")), await page.textContent("#confirmtext"));
  await page.click("#confirmok");
  check("AC-110 and it goes", await until(() => page.evaluate(() => ![...document.querySelectorAll("#sessions section.project .label")].some((l) => l.textContent === "Billing"))));

  // what an agent or a page wrote stays text
  await page.goto(`${base}/kanban/`);
  await page.waitForSelector("#board .col");
  await make('<img src=x onerror="window.ranit=1">');
  await until(async () => (await inColumn("TODO")).length >= 1);
  check("AC-105 a title is text", await page.evaluate(() => !window.ranit && !document.querySelector(".ctitle img")));
  if (shots) {
    await page.screenshot({ path: path.join(shots, "board-wide.png") });
    await pressCard(page, first);
    await page.waitForSelector("#taskbox[open]");
    await page.screenshot({ path: path.join(shots, "task-wide.png") });
    await page.click("#taskclose");
    await page.click("#newtask");
    await page.screenshot({ path: path.join(shots, "new-wide.png") });
    await page.click("#newdiscard");
  }
  // the checks after this one go on where they expect: a session shown on the session page
  await page.goto(`${base}/sessions/`);
  await page.waitForFunction(() => document.querySelectorAll("#sessions .item").length > 0, null, { timeout: 10000 });
  await page.click('#sessions .item');
  await page.waitForSelector("#term", { state: "visible", timeout: 5000 });
}

/** The board's controls are the session page's kinds: measured, not read from a sheet (docs/UI-GUIDELINES.md §6). */
async function sameKinds(page, base, phone) {
  const look = (sel) => page.evaluate((s) => {
    const e = [...document.querySelectorAll(s)].find((x) => x.getClientRects().length);
    if (!e) return null;
    const c = getComputedStyle(e);
    return { fill: c.backgroundColor, image: c.backgroundImage === "none" ? "" : "matte", edge: c.boxShadow === "none" ? "" : "edge", radius: c.borderRadius, h: Math.round(e.getBoundingClientRect().height), font: c.fontFamily.split(",")[0] };
  }, sel);
  await page.goto(`${base}/sessions/`);
  await page.waitForSelector("#filter", { state: "attached" });
  // a computer's is a key until it is opened (terminum.md AC-167): on the Linux runner's WebKit one focus did not
  // always hold :focus-within, so its page is brought to the front and focused again until it does (500: colors settle)
  if (!phone) check("look: the session list's Find opens and holds its focus", await until(async () => {
    await page.bringToFront(); await page.focus("#filter"); await page.waitForTimeout(500);
    return page.evaluate(() => !!document.querySelector(".search:focus-within"));
  }));
  else await page.waitForTimeout(500);   // colors settle (motion.css), the theme is in
  const theirs = { search: await look(".search"), key: await look(".icon"), track: await look(".seg"), plus: await look(".grp h2 .new") };
  await page.goto(`${base}/kanban/`);
  await page.waitForSelector(".card");
  if (phone) await page.click("#findkey");   // a phone's Find and filters stand under the head when its key is pressed (AC-105)
  await page.waitForTimeout(500);
  // Find stands in TODO's head wider than a phone, under the head on a phone (kanbanpanel.js arrange)
  const ours = { search: await look(".search:has(#find)"), key: await look("#filters .pick summary, #filtersbtn"), track: await look("#colswitch"), plus: await look(".colhead .new") };
  // matched on a computer, whose session list shows a group's [+] (AC-106)
  if (!phone) check("look: TODO's [+] is the session list's group-header [+]", !!theirs.plus && ["fill", "image", "edge", "radius", "h"].every((k) => ours.plus?.[k] === theirs.plus[k]), JSON.stringify([ours.plus, theirs.plus]));
  check(`look: Find is the session list's field (${phone ? "phone" : "wide"})`, ["fill", "edge", "radius"].every((k) => ours.search?.[k] === theirs.search?.[k]), JSON.stringify([ours.search, theirs.search]));
  check("look: a board key is the page's key", ["image", "edge", "radius"].every((k) => ours.key?.[k] === theirs.key?.[k]), JSON.stringify([ours.key, theirs.key]));
  // the columns' switch stands on a phone alone
  if (phone) check("look: the columns' switch is the page's segmented control", theirs.track === null || ["edge", "radius"].every((k) => ours.track?.[k] === theirs.track?.[k]), JSON.stringify([ours.track, theirs.track]));
  const rules = await page.evaluate(() => ({
    grain: [...document.styleSheets].some((s) => (s.href ?? "").endsWith("grain.css")), sheets: [...document.styleSheets].some((s) => (s.href ?? "").endsWith("sheets.css")), motion: [...document.styleSheets].some((s) => (s.href ?? "").endsWith("motion.css")),
    words: [...document.querySelectorAll("#board button, #bar button")].filter((b) => /null|undefined/.test(b.textContent)).length,
  }));
  check("look: the board has the page's material, sheets and motion", rules.grain && rules.sheets && rules.motion);
  check("look: no key says null", rules.words === 0, String(rules.words));
  await page.click("#newtask");
  await page.waitForSelector("#newbox[open]");
  const fields = await page.evaluate(() => [...document.querySelectorAll("#newbox select.field, #newbox input.field")].map((e) => e.offsetHeight));
  check("look: the window's fields stand as tall on every engine", Math.max(...fields) - Math.min(...fields) <= 2 && Math.min(...fields) >= 30, fields.join());
  await page.click("#newclose");
}

/** A phone: one column at a time and no sideways scroll (AC-105). */
export async function liveBoardPhone(page, { base, shots }) {
  await sameKinds(page, base, true);
  await page.goto(`${base}/kanban/`);
  await page.waitForSelector("#colswitch button");
  const shown = () => page.evaluate(() => [...document.querySelectorAll(".col[data-status]")].filter((c) => { const r = c.getBoundingClientRect(); return r.left > -5 && r.right < innerWidth + 5; }).map((c) => c.dataset.status));
  check("AC-105 a phone shows one column", await until(async () => (await shown()).join() === "TODO"), (await shown()).join());   // once the board settles on TODO
  // TODO's + New task takes a finger: "AC-105 touch targets" below
  check("AC-106 a phone keeps TODO's [+] in its head, on screen", await page.evaluate(() => { const r = document.querySelector('.col[data-status="TODO"] .colhead .new').getBoundingClientRect(); return r.width > 0 && r.left >= 0 && r.right <= innerWidth; }));
  await page.click('#colswitch button:has-text("DONE")');
  check("AC-105 its switch names them and shows another", await until(async () => (await shown()).join() === "DONE"), (await shown()).join());
  const wide = await page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
  check("AC-105 no sideways scroll on a phone", wide <= 0, String(wide));
  const tap = await page.evaluate(() => Math.round(document.querySelector("#newtask").getBoundingClientRect().height));
  check("AC-105 touch targets", tap >= 40, String(tap));
  const small = await page.evaluate(() => [...document.querySelectorAll("#bar button, #bar summary, #bar a, .card button")].filter((e) => e.getClientRects().length && !e.closest("details:not([open]) > .box") && (e.getBoundingClientRect().height < 34 || e.getBoundingClientRect().width < 34)).map((e) => e.textContent.trim() || e.getAttribute("aria-label")));
  check("AC-105 every key of the head and a card takes a finger", !small.length, small.join());
  const head = await page.evaluate(() => Math.round(document.querySelector("#bar").getBoundingClientRect().height));
  check("AC-105 the head leaves the cards the room", head <= 112, String(head));
  check("AC-105 many cards never squeeze the head over the switch", await page.evaluate(() => document.querySelector("#colswitch").getBoundingClientRect().top >= document.querySelector("#bar").getBoundingClientRect().bottom));
  await page.evaluate(() => { const b = document.querySelector("#board"); b.scrollLeft = b.clientWidth * 2; });
  check("AC-105 a swipe shows the next column and its tab follows", await until(() => page.evaluate(() => document.querySelector('#colswitch [aria-selected="true"]').dataset.status === "WAIT FOR HUMAN")));
  if (shots) await page.screenshot({ path: path.join(shots, "board-phone.png") });
}
