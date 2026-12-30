// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// terminum-boss.md AC-318 on the page against a fake terminumd (fake.mjs), wide and on a phone: the seat's row is the
// first of its project's group with a gold crown, wherever it stands among the project's sessions; its menu has Restart,
// Past chapters and Turn off and no Close; its words and their press; off it stays, greyed, with no pane too; the Boss
// tab of the project's window keeps the answer about production and the agent, and turns the Boss on and off.
import { check, runningIn, until } from "./check.mjs";
import { drawn, fakeBoard, group, item, LIGHT, openPage, ORIGIN, pause, shot, SIZES } from "./fake.mjs";

const ID = (n) => `tmux:local:terminum:%${n}`;
const LAYOUT = [group("main", [item(ID(1), "api", { manager: true, agent: "claude", sub: ["claude", "~/billing"] }), item(ID(2), "docs", { index: "2" }),
  item(ID(9), "Billing · Boss", { index: "3", agent: "claude", sub: ["claude", "~/billing"] })])];
const ON = { state: "on", key: ID(9), says: "" };
const STOPPED = { ...ON, state: "stopped", says: "The Boss does not start: its agent ended with exit 1: You have hit your weekly limit" };
const ENDING = { state: "ending", key: ID(9), says: "Boss is off · its agent is ending" };
const OFF = { state: "off", key: null, says: "Boss is off" };
const billing = (boss) => [{ id: "b", name: "Billing", color: 0, host: null, dir: "/Users/alex/billing", members: [ID(1), ID(2), ID(9)], ...(boss && { boss }) }];
// AC-325: too long, and not rotated while the owner talks on; a new one on its way; one a restart of terminumd cut short
const LONG = { ...ON, says: "The Boss's conversation is long", press: "restart" };
const STARTING = { ...ON, says: "Starting a new chapter…", press: null };
const CUT = { ...ON, says: "A new chapter was cut short: what you typed around 10:15 may not have reached the Boss.", press: null };
const NOTE = `We were at the refunds; the owner knows.\nNext the importer${", then its tests".repeat(20)}.`;
const CHAPTERS = [{ number: 2, session: "s2", cause: "its agent exited", began_at: 1_790_000_000, ended_at: null, note: null }, { number: 1, session: "s1", cause: "turned on", began_at: 1_789_990_000, ended_at: 1_790_000_000, note: NOTE }];
const REFUSED = "That is the project's Boss: only the owner types into it, and nobody closes it.";
const json = (r, data, status = 200) => r.fulfill({ status, contentType: "application/json", body: JSON.stringify(data) });

/** AC-328: terminumd counts where it has nothing to say of the seat; it does not know what lands without integration. */
const COUNTED = { ...ON, press: null, counts: { run: 3, landed: 2, waits: 1 } };
const LINES = [[COUNTED, "3 run · 2 landed today · 1 waits for you", true], [{ ...COUNTED, counts: { run: 0, landed: 0, waits: 0 } }, "0 run · 0 landed today · 0 wait for you", false],
  [{ ...COUNTED, counts: { run: 12, landed: null, waits: 11 } }, "12 run · 11 wait for you", true],
  ...["Looks paused: your draft", "No look since 10:15", "Starting a new chapter…"].map((says) => [{ ...COUNTED, says, counts: null }, says, false]), [OFF, "Boss is off · Turn on", false]];

/** AC-328: the status line in each of its states, one at a time; what waits opens the panel, For you. */
async function theLine(page, at, phone, say, tag) {
  const line = () => page.evaluate(() => {
    const p = document.querySelectorAll("#sessions li.boss .bossline"), a = p[0]?.querySelector("a"), r = a?.getBoundingClientRect();
    return { n: p.length, words: p[0]?.textContent ?? "", href: a?.getAttribute("href") ?? null, h: r?.height ?? 0, w: r?.width ?? 0, wide: document.documentElement.scrollWidth <= innerWidth };
  });
  for (const [boss, words, opens] of LINES) {
    await say(boss);
    const now = await line();
    check(`AC-328 ${at} the row's one line says "${words}"`, now.n === 1 && now.words === words && now.wide && (now.href === "/boss/?project=b#foryou") === opens && (!phone || !opens || (now.h >= 44 && now.w >= 44)), JSON.stringify(now));
  }
  await say(COUNTED);
  await shot(page, `boss-line-${tag}`);
}

/** The rows of Billing as drawn, and what the first says of itself. */
const listed = (page) => page.evaluate(() => {
  const lis = [...document.querySelectorAll('#sessions section[data-pid="b"] > ul > li')], first = lis[0], crown = first?.querySelector(".mgr");
  const press = first?.querySelector("[data-bosspress]"), row = first?.querySelector(".item"), r = press?.getBoundingClientRect();
  return { titles: lis.map((li) => li.querySelector(".t")?.textContent), boss: !!first?.classList.contains("boss"), crown: crown?.getAttribute("aria-label"),
    gold: crown ? getComputedStyle(crown).color : "", manager: [...document.querySelectorAll("#sessions .mgr:not(.boss)")].map((c) => getComputedStyle(c).color)[0],
    clone: !!first?.querySelector(":scope > .clone"), drag: first?.dataset.drag ?? null, line: first?.querySelector(".bossline")?.textContent ?? "", dim: row ? getComputedStyle(row.querySelector(".txt")).opacity : "",
    press: r && { w: r.width, h: r.height }, wide: document.documentElement.scrollWidth <= innerWidth,
    crowns: [...document.querySelectorAll("#sessions .mgr")].map((c) => Math.round(c.getBoundingClientRect().left)), inside: lis.every((li) => li.scrollWidth <= li.clientWidth + 1) };
});
const menuOf = (page) => page.evaluate(() => [...document.querySelectorAll("#rowmenu[open] button:not([data-action=x])")].map((b) => b.textContent));
/** The seat's menu: a right click, on a phone a press held. */
async function openMenu(page, phone) {
  const row = page.locator("#sessions li.boss > .item");
  if (!phone) return row.click({ button: "right" });
  const r = await row.boundingBox(), at = { pointerType: "touch", bubbles: true, clientX: r.x + 40, clientY: r.y + 10 };
  await row.dispatchEvent("pointerdown", at);
  await page.waitForSelector("#rowmenu[open]", { timeout: 3000 });
  await row.dispatchEvent("pointerup", at);
  await pause(page, 400);                          // the lift of the finger that opened it is no press (menubox.js)
}

const PARTS = [["persona", "Persona and tone", "Be short and plain."], ["goals", "Goals and nevers", "Mission: bills that are right."], ["owners", "What stays the owner's", "- A release."],
  ["rules", "Standing rules", "1. Restate it in one line."], ["works", "How the owner works", "Nothing is written here yet."]];
/** A constitution as terminumd answers it: `written`: the parts the owner wrote, by key. */
export const constitutionOf = (written, rev = 0) => {
  const parts = PARTS.map(([key, title, text]) => ({ key, title, text: written[key] ?? text, written: key in written }));
  return { rev, words: parts.reduce((n, p) => n + p.text.split(/\s+/).length, 0), most: 6000, parts };
};

/** terminumd's Boss routes, `state` its answer; what was asked of them. */
async function bossRoutes(page, state) {
  const asked = [];
  await page.route("**/api/task-projects/b/boss**", async (r) => {
    const req = r.request(), url = new URL(req.url()).pathname, body = req.method() === "PUT" ? JSON.parse(req.postData()) : null;
    if (req.method() !== "GET") asked.push([req.method(), url.split("/").pop(), body]);
    if (url.endsWith("/constitution")) return json(r, ...(state.constitution?.(body) ?? [constitutionOf({})]));
    if (body && state.late) { await pause(page, state.late); return json(r, { error: "That project is gone." }, 400); }
    if (body?.on === true && state.refuse) return json(r, { error: state.refuse }, 400);
    if (body) Object.assign(state, body, "on" in body && { row: body.on ? ON : ENDING });
    return json(r, { on: false, production: null, agent: null, agents: [{ id: "a", name: "Opus", fits: true }, { id: "c", name: "Codex", fits: false }], refused: null, chapters: CHAPTERS, row: null, ...state });
  });
  return asked;
}

async function theRow(browser, name, size, device) {
  const phone = !!device.isMobile, at = `(${name} ${size})`;
  const f = await openPage(browser, { device, layout: LAYOUT }), { page } = f;
  const say = async (boss) => { f.say({ t: "projects", items: billing(boss), order: [] }); await pause(page, 80); };
  try {
    await drawn(page);
    const asked = await bossRoutes(page, {});
    if (phone) { await page.click("#navbtn"); await pause(page, 300); }
    await say(null);
    const none = await listed(page);
    check(`AC-318 ${at} a project with no Boss has no such row`, none.titles.join() === "api,docs,Billing · Boss" && !none.boss, JSON.stringify(none));
    await say(ON);
    const on = await listed(page);
    check(`AC-318 ${at} its row is the first of its group, above the manager's, with a gold crown in the crowns' column; no Clone, no drag`,
      on.titles.join() === "Billing · Boss,api,docs" && on.boss && on.crown === "Boss" && on.gold !== on.manager && new Set(on.crowns).size === 1 && !on.clone && on.drag === null && on.line === "" && on.wide && on.inside, JSON.stringify(on));
    await shot(page, `boss-row-${name}-${size}`);
    await theLine(page, at, phone, say, `${name}-${size}`);
    await say(ON);
    // AC-322: a session a kept text waits for says so under its row, whatever its project's seat says
    const waiting = () => page.evaluate(() => [...document.querySelectorAll('#sessions section[data-pid="b"] > ul > li')].map((li) => li.querySelector(".bossline")?.textContent ?? ""));
    const layout = (waits) => [group("main", LAYOUT[0].items.map((it) => (it.id === ID(2) && waits ? { ...it, bossWaits: true } : it)))];
    f.say({ t: "layout", groups: layout(true) });
    const said = await until(async () => (await waiting()).join("|") === "||A Boss's message waits", 3000), drawnSo = await listed(page);
    check(`AC-322 ${at} the row of a session a kept text waits for says "A Boss's message waits"`, said && drawnSo.wide && drawnSo.inside, JSON.stringify(await waiting()));
    await shot(page, `boss-waits-${name}-${size}`);
    f.say({ t: "layout", groups: layout(false) });
    check(`AC-322 ${at} and no more once it was typed or dropped`, await until(async () => (await waiting()).join("|") === "||", 3000), JSON.stringify(await waiting()));
    await openMenu(page, phone);
    const menu = await menuOf(page);
    check(`AC-318 ${at} its menu holds Restart, Past chapters and Turn off, and no Close`, menu.join() === "Restart,Past chapters…,Turn off", menu.join());
    await shot(page, `boss-menu-${name}-${size}`);
    await page.click('#rowmenu [data-action="chapters"]');
    await until(() => page.evaluate(() => document.getElementById("lastlines").open), 3000);
    const chapters = await page.textContent("#lastlinestext");
    check(`AC-318 ${at} Past chapters lists them, the one that runs first`, /^2 · .* – now · its agent exited\n/.test(chapters) && /\n1 · .* · turned on\n/.test(chapters), chapters);
    const fits = await page.evaluate(() => { const t = document.getElementById("lastlinestext"); return t.scrollWidth <= t.clientWidth; });
    check(`AC-325 ${at} each by its number, with the note it left, its lines broken in the window`, chapters.endsWith(`turned on\n${NOTE}`) && fits, chapters);
    await shot(page, `boss-chapters-${name}-${size}`);
    await page.click("#lastlinesclose");
    for (const sure of ["#confirmbox button[value=cancel]", "#confirmok"]) {
      await openMenu(page, phone);
      await page.click('#rowmenu [data-action="restart"]');
      await page.waitForSelector("#confirmbox[open]");
      await page.click(sure);
      await page.waitForSelector("#confirmbox:not([open])", { state: "attached" });
    }
    await openMenu(page, phone);
    await page.click('#rowmenu [data-action="bossoff"]');
    await until(() => asked.length === 2, 3000);
    check(`AC-318 ${at} Restart asks first, since the conversation ends; it and Turn off ask terminumd`, JSON.stringify(asked) === JSON.stringify([["POST", "restart", null], ["PUT", "boss", { on: false }]]), JSON.stringify(asked));
    // Close Project ends the project's sessions, never the seat, which terminumd would refuse
    if (!phone) await page.hover('#sessions section[data-pid="b"] h2 .label');   // a computer shows a header's keys under the pointer
    await page.click('#sessions section[data-pid="b"] h2 .hostbtn');
    await page.click('#rowmenu [data-action="close"]');
    await page.waitForSelector("#confirmbox[open]");
    const closing = await page.textContent("#confirmtitle");
    await page.click("#confirmok");
    await until(() => f.sent.filter((m) => m.t === "kill").length >= 2, 3000);
    check(`AC-318 ${at} Close Project leaves the Boss out`, closing.includes("its 2 sessions") && f.sent.filter((m) => m.t === "kill").map((m) => m.id).join() === [ID(1), ID(2)].join(), closing);
    await say(STOPPED);
    const stopped = await listed(page);
    check(`AC-318 ${at} three failed starts: the row says the cause and offers Restart`, stopped.line === `${STOPPED.says} · Restart` && stopped.wide && stopped.inside && (!phone || (stopped.press.w >= 44 && stopped.press.h >= 44)), JSON.stringify(stopped));
    await shot(page, `boss-stopped-${name}-${size}`);
    await page.click("#sessions [data-bosspress]");
    await until(() => asked.length === 3, 3000);
    check(`AC-318 ${at} its Restart presses the same`, asked[2]?.[1] === "restart", JSON.stringify(asked));
    for (const [boss, line] of [[LONG, `${LONG.says} · Restart`], [STARTING, STARTING.says], [CUT, CUT.says]]) {
      await say(boss);
      const now = await listed(page);
      check(`AC-325 ${at} the row says "${boss.says}"${boss.press ? ", and offers Restart" : ""}`, now.line === line && !!now.press === !!boss.press && now.wide && now.inside && Number(now.dim) === 1 && (!phone || !now.press || (now.press.w >= 44 && now.press.h >= 44)), JSON.stringify(now));
      await shot(page, `boss-chapter-${boss === LONG ? "long" : boss === CUT ? "cut" : "starting"}-${name}-${size}`);
    }
    await say(LONG);
    await page.click("#sessions [data-bosspress]");
    await page.waitForSelector("#confirmbox[open]");
    await page.click("#confirmbox button[value=cancel]");
    await page.waitForSelector("#confirmbox:not([open])", { state: "attached" });
    check(`AC-325 ${at} that Restart asks first, as the menu's: the conversation goes on`, asked.length === 3, JSON.stringify(asked));
    await say(ENDING);
    const ending = await listed(page);
    check(`AC-318 ${at} turned off, its agent at work: the row says so, greyed`, ending.line === ENDING.says && Number(ending.dim) < 1 && !ending.press, JSON.stringify(ending));
    // off with no pane: the row stays, nothing to show or close; its press turns the Boss on
    f.say({ t: "layout", groups: [group("main", LAYOUT[0].items.slice(0, 2))] });
    await say(OFF);
    const off = await listed(page);
    check(`AC-318 ${at} off and its pane gone: the row stays first, greyed, "Boss is off · Turn on"`,
      off.titles.join() === "Billing · Boss,api,docs" && off.line === "Boss is off · Turn on" && Number(off.dim) < 1 && off.crown === "Boss", JSON.stringify(off));
    await shot(page, `boss-off-${name}-${size}`);
    const subs = f.sent.filter((m) => m.t === "sub").length;
    await page.click("#sessions li.boss > .item");
    const offMenu = await menuOf(page);
    check(`AC-318 ${at} a press on it opens its menu, no session: Turn on and Past chapters`, offMenu.join() === "Turn on,Past chapters…" && f.sent.filter((m) => m.t === "sub").length === subs, offMenu.join());
    await page.keyboard.press("Escape");
    await page.click("#sessions [data-bosspress]");
    await until(() => asked.length === 4, 3000);
    check(`AC-318 ${at} Turn on asks terminumd`, JSON.stringify(asked[3]) === JSON.stringify(["PUT", "boss", { on: true }]), JSON.stringify(asked[3]));
    // the crown is gold on a light theme too, and reads on it
    await page.evaluate((t) => document.documentElement.classList.toggle("light", !t.dark), LIGHT);
    const light = await listed(page);
    check(`AC-318 ${at} the crown has a light theme's gold`, light.gold !== off.gold && light.gold !== light.manager, `${off.gold} ${light.gold}`);
    // terminumd refuses what would close it: its words are said
    f.say({ t: "error", msg: REFUSED });
    check(`AC-318 ${at} a refused close says terminumd's words`, await until(async () => (await page.textContent("#status")).includes(REFUSED), 3000));
    check(`AC-318 ${at} no error on the page`, f.errors.length === 0, f.errors.join());
  } finally { await f.close(); }
}

const META = { projects: [{ id: "b", name: "Billing", color: 0, host: null, dir: "/Users/alex/billing", prefix: "BILL" }], users: [], sessions: [], hosts: [], last_agents: {}, limits: [], global_limits: { warn: 8, end: 12 },
  agents: [{ id: "a", project: "b", name: "Opus", kind: "claude", color: 0, line: "claude", at_once: 2 }, { id: "c", project: "b", name: "Codex", kind: "codex", color: 1, line: "codex", at_once: 1 }] };
/** The Boss tab of Billing's window, open in a page of its own: `openPage`'s answer and what was asked of the routes. */
export async function openTab(browser, device, state) {
  const f = await openPage(browser, { device, layout: LAYOUT }), { page } = f;
  await drawn(page);
  await fakeBoard(page, { meta: () => META, tasks: () => [], counts: {} });
  const asked = await bossRoutes(page, state);
  await page.goto(`${ORIGIN}/kanban/?project=b`);
  await page.waitForFunction(() => document.body.dataset.socket === "open");
  await page.click("#projectcog");
  await page.waitForSelector("#projectbox[open]");
  await page.click("#projectboss");
  await page.waitForSelector("#bosspanel .integrationgroup:not([hidden])");
  return { ...f, asked };
}

async function theTab(browser, name, size, device) {
  const at = `(${name} ${size})`, phone = !!device.isMobile, state = {};
  const f = await openTab(browser, device, state), { page, asked } = f;
  try {
    const tab = () => page.evaluate(() => {
      const box = document.getElementById("projectbox"), key = document.getElementById("bossok"), r = key.getBoundingClientRect();
      const choices = [...document.querySelectorAll("#bosspanel .choice")].map((c) => c.getBoundingClientRect());
      return { says: document.querySelector("#bosspanel .bosssays").textContent, key: key.offsetWidth ? key.textContent : null, h: r.height, picked: document.querySelector("#bosspanel input:checked")?.value ?? null,
        open: [...document.querySelectorAll("#bosspanel .colempty")].some((p) => p.offsetWidth && p.textContent.startsWith("Not answered")), agents: [...document.getElementById("bossagent").options].map((o) => o.textContent), agent: document.getElementById("bossagent").value,
        others: ["projectok", "integrationok", "autook", "limitsok"].filter((id) => document.getElementById(id).offsetWidth), fits: box.scrollWidth <= box.clientWidth + 1, least: Math.min(...choices.map((c) => c.height)),
        chapters: document.querySelectorAll("#bosspanel details li").length, note: document.querySelector("#bosspanel details li:last-child")?.textContent.split("\n").length, error: document.querySelector("#bosspanel [role=alert]:not([hidden])")?.textContent ?? "" };
    });
    const first = await tab();
    check(`AC-318 ${at} the Boss tab: off, the question open and said to count as Yes, only the agents that can hold the seat (AC-319), Turn on in the foot`,
      first.says === "The Boss is off." && first.key === "Turn on" && first.picked === null && first.open && first.agents.join() === "Choose an agent,Opus" && first.others.length === 0 && first.fits && first.chapters === 2 && first.note === 3 && (!phone || (first.h >= 44 && first.least >= 44)), JSON.stringify(first));
    await shot(page, `boss-tab-${name}-${size}`);
    // what the answer means for a landing, said before Turn on (AC-327): it holds nothing where integration is off
    const lands = () => page.evaluate(() => { const p = [...document.querySelectorAll("#bosspanel .choicebox .colempty")].at(-1); return `${p.offsetWidth ? p.textContent : ""}${p.classList.contains("bad") ? " !" : ""}`; });
    const again = async (over) => { Object.assign(state, over); await page.click("#projecttabgeneral"); await page.click("#projectboss"); };
    const OPEN = "Landings here are not held: turn integration on, or the Boss's sessions land by their own permission. !";
    check(`AC-327 ${at} not answered and integration off: the tab says that landings are not held`, await until(async () => (await lands()) === OPEN, 3000), await lands());
    for (const [over, words] of [[{ production: true }, OPEN], [{ production: true, integration: true }, "A commit of the Boss's work is held in the integration queue until you release it on the board."],
      [{ production: false, integration: true }, "The Boss may tell a session to land: nothing holds its work back."]]) {
      await again(over);
      check(`AC-327 ${at} ${JSON.stringify(over)}: the tab says what follows`, await until(async () => (await lands()) === words, 3000), await lands());
    }
    delete state.integration;
    await again({ production: null });
    await until(async () => (await tab()).open, 3000);
    state.refuse = "No agent of this project can hold the seat: choose a Claude Code agent.";
    await page.click("#bossok");
    await until(async () => !!(await tab()).error, 3000);
    const refused = await tab();
    check(`AC-318 ${at} a refused Turn on says why in the tab, the Boss off`, refused.error === state.refuse && refused.key === "Turn on", JSON.stringify(refused));
    delete state.refuse;
    await page.click('#bosspanel .choice:has(input[value="no"])');
    await until(() => asked.length === 2, 3000);
    await page.selectOption("#bossagent", "a");
    await until(() => asked.length === 3, 3000);
    await page.click("#bossok");
    await until(async () => (await tab()).key === "Turn off", 3000);
    const on = await tab();
    check(`AC-318 ${at} the answer No and the agent are kept as given, then Turn on; the tab shows them`,
      JSON.stringify(asked.slice(1).map((a) => a[2])) === JSON.stringify([{ production: false }, { agent: "a" }, { on: true }]) && on.says === "The Boss is on." && on.picked === "no" && !on.open && on.agent === "a" && !on.error, JSON.stringify({ asked, on }));
    // the seat's row changes while the tab is open: it says the same
    state.row = STOPPED;
    f.say({ t: "projects", items: billing(STOPPED), order: [] });
    check(`AC-318 ${at} the open tab follows the seat`, await until(async () => (await tab()).says === STOPPED.says, 3000), (await tab()).says);
    state.row = ON;
    await page.click("#bossok");
    await until(async () => (await tab()).key === "Turn on", 3000);
    check(`AC-318 ${at} Turn off`, JSON.stringify(asked.at(-1)[2]) === JSON.stringify({ on: false }) && (await tab()).says === ENDING.says, JSON.stringify(await tab()));
    check(`AC-321 ${at} the tab links the Boss panel`, await page.getByRole("link", { name: "Decisions" }).getAttribute("href") === "/boss/?project=b");
    // a project on another server has no Boss: its tab says so, with nothing to press
    state.refused = "The Boss runs for projects on the machine terminum runs on.";
    await page.click("#projecttabgeneral");
    const general = await page.isVisible("#bossok");
    await page.click("#projectboss");
    await until(async () => (await tab()).says === state.refused, 3000);
    const far = await tab();
    check(`AC-318 ${at} a project that can have none says why; its key is the Boss tab's alone`, far.says === state.refused && far.key === null && !general && !await page.isVisible("#bossagent"), JSON.stringify(far));
    // one that is on can be turned off whatever became of its project
    Object.assign(state, { on: true, row: ON });
    await page.click("#projecttabgeneral");
    await page.click("#projectboss");
    check(`AC-318 ${at} a Boss that is on keeps Turn off`, await until(async () => (await tab()).key === "Turn off", 3000), JSON.stringify(await tab()));
    // a save refused after its tab was left says so, and touches nothing of what is shown then
    delete state.refused;
    await page.click("#projecttabgeneral");
    await page.click("#projectboss");
    await until(() => page.isVisible('#bosspanel .choice:has(input[value="yes"])'), 3000);
    state.late = 400;
    await page.click('#bosspanel .choice:has(input[value="yes"])');
    await page.click("#projecttabgeneral");
    check(`AC-318 ${at} a save refused after its tab was left is said, the Boss's key not drawn into another tab`,
      await until(() => page.evaluate(() => document.body.innerText.includes("That project is gone.")), 3000) && !await page.isVisible("#bossok") && await page.isVisible("#projectok"));
    check(`AC-318 ${at} no error on the page (tab)`, f.errors.length === 0, f.errors.join());
  } finally { await f.close(); }
}

export async function webBoss(browser, name) {
  for (const [size, device] of SIZES) {
    runningIn(`${name} ${size}`);
    await theRow(browser, name, size, device);
    await theTab(browser, name, size, device);
  }
}
