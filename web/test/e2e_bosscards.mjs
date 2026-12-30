// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// terminum-boss.md AC-326 on the page against a fake terminumd (fake.mjs), wide and on a phone: the Boss panel's For you, a
// card in the shape of an agent's question, answered by the recommended answer, an option or the owner's own words, once;
// what is typed lost by no refresh and no refusal; the answered ones; and in Decisions a row that answered in the owner's
// place, with Wrong, which asks first.
import { check, runningIn, until } from "./check.mjs";
import { faint } from "./e2e_bosspanel.mjs";
import { LIGHT, openPage, ORIGIN, shot, SIZES, THEME } from "./fake.mjs";

const NOW = new Date().setHours(12, 0, 0, 0) / 1000;
const card = (id, extra = {}) => ({ id, about: "BILL-40 rounds refunds down.\nTwo clients asked why.", why_you: "It changes what clients are paid.", recommended: "Round half up: the law says so.",
  options: ["Leave it: no work, and the clients ask again.", "Ask the accountant: two days."], default_at: null, at: NOW - 60, answer: null, answered_at: null, ...extra });
const LONG = card(4, { about: `<b>bold</b> ${"a".repeat(1200)}`, options: [], default_at: NOW + 7200, at: NOW - 120 });
const OVER = card(2, { answer: "Leave it.\nFor now.", answered_at: NOW - 30 });
const ANSWER = { question: "Land it now, or wait?", rule: "Green, finished work is landed without asking.", reversed: null };
const row = (id, extra) => ({ id, kind: "act", what: "run_task", at: NOW - 10, task: "BILL-3", session: null, why: "The rule covers it.", typed: null, outcome: "done", result: "BILL-3 runs.", lasting: true, remarks: [], answer: ANSWER, ...extra });
const json = (r, data, status = 200) => r.fulfill({ status, contentType: "application/json", body: JSON.stringify(data) });

const seen = (page) => page.evaluate(() => {
  const cards = [...document.querySelectorAll("#bosscards .bosscard")], tall = [...document.querySelectorAll("#foryou button, #foryou summary, .bossanswer button")].filter((b) => b.offsetWidth).map((b) => Math.round(b.getBoundingClientRect().height));
  return { cards: cards.map((c) => c.innerText), none: document.querySelector("#bosscards > .msay")?.textContent ?? "", over: document.getElementById("bossanswered").hidden ? null : document.querySelectorAll("#bosspast .bossrow").length,
    error: document.querySelector("#bosscards [role=alert]:not([hidden])")?.textContent ?? "", read: document.querySelector("#bosscarderr:not([hidden])")?.textContent ?? "", keys: Math.min(...tall),
    wide: document.documentElement.scrollWidth <= innerWidth && [...document.querySelectorAll(".bossrow")].every((r) => r.scrollWidth <= r.clientWidth + 1),
    first: document.querySelector(".bosspanel h2").textContent, answers: [...document.querySelectorAll(".bossanswer")].map((a) => a.innerText) };
});

async function theCards(browser, name, size, device) {
  const at = `(${name} ${size})`, phone = !!device.isMobile;
  const f = await openPage(browser, { device }), { page } = f;
  const state = { cards: structuredClone([card(5), LONG, OVER]), rows: [row(9), row(8, { answer: { ...ANSWER, reversed: "answered by the owner" } }), row(7, { answer: null })], tasks: [], fail: null, unread: null, late: null }, asked = [];
  let theme = THEME;
  const listed = () => [...state.cards].sort((a, b) => (a.answer !== null) - (b.answer !== null));
  try {
    await page.route("**/api/messages/meta", (r) => json(r, { projects: [{ id: "b", name: "Billing", color: 0 }], theme }));
    await page.route("**/api/task-projects/b/boss/**", (r) => {
      const req = r.request(), path = new URL(req.url()).pathname.split("/boss/")[1], posts = req.method() === "POST";
      if (posts) asked.push([path, req.postDataJSON()]);
      if (posts && state.fail) return json(r, { error: state.fail }, 400);
      if (path === "journal") return json(r, { name: "Billing", rows: state.rows, more: false, row: { state: "on", says: "" }, kept: [] });
      if (path.startsWith("journal/")) { state.rows.find((x) => `journal/${x.id}/wrong` === path).answer = { ...ANSWER, reversed: "marked wrong" }; return json(r, { reversed: 9 }); }
      if (state.unread) return json(r, { error: state.unread }, 400);
      if (posts) Object.assign(state.cards.find((c) => `cards/${c.id}` === path), { answer: req.postDataJSON().answer, answered_at: NOW });
      const now = { cards: listed(), tasks: state.tasks };
      if (!state.late) return json(r, now);
      const late = state.late;
      state.late = null;
      late.asked();
      return late.goes.then(() => json(r, now));
    });
    await page.goto(`${ORIGIN}/boss/?project=b#foryou`);
    await page.waitForSelector(".bosscard");
    await page.waitForSelector(".bossanswer");
    const all = await seen(page);
    check(`AC-326 ${at} For you is the panel's first part; a card says what it is about, why the owner decides, the recommended answer, the options, what happens with no answer`,
      all.first === "For you" && all.cards.length === 2 && ["Card 5", "BILL-40 rounds refunds down.\nTwo clients asked why.", "Why you", "It changes what clients are paid.", "The Boss recommends", "Round half up: the law says so.", "Leave it: no work", "Ask the accountant", "It waits for your answer, however long."].every((w) => all.cards[0].includes(w)), all.cards[0]);
    check(`AC-326 ${at} one the Boss goes on with says when; its words are text, never markup, and nothing overflows`, /With no answer by .+ the Boss goes on with what it recommends\./.test(all.cards[1]) && all.cards[1].includes("<b>bold</b>") && !all.cards[1].includes("\nOr") && all.wide && all.over === 1, all.cards[1].slice(-160));
    check(`AC-326 ${at} the keys are a finger's on a phone`, !phone || all.keys >= 44, String(all.keys));
    await shot(page, `boss-cards-${name}-${size}`);
    for (const px of [10, 20]) {
      await page.evaluate((px) => document.documentElement.style.setProperty("--size", `${px}px`), px);
      const sized = await seen(page);
      check(`AC-326 ${at} it fits at the size ${px}`, sized.wide && (!phone || sized.keys >= 44), String(sized.keys));
    }
    await page.evaluate(() => document.documentElement.style.removeProperty("--size"));

    const box = page.locator('.bosscard[data-card="5"]'), field = box.locator("textarea"), send = box.getByRole("button", { name: "Send your own words on card 5" });
    check(`AC-326 ${at} with nothing typed there is nothing to send`, await send.isDisabled());
    await field.fill("But tell the clients.");
    state.cards.push(card(6, { about: "A newer one." }));
    await page.click("#bossagain");
    check(`AC-326 ${at} what is typed is there after a refresh that brings another card`, await until(async () => (await seen(page)).cards.length === 3, 3000) && await field.inputValue() === "But tell the clients.");
    state.fail = "The tasks' store is busy.";
    await box.getByRole("button", { name: "Take what the Boss recommends" }).click();
    check(`AC-326 ${at} a refused answer says why and keeps what is typed`, await until(async () => (await seen(page)).error === state.fail, 3000) && await field.inputValue() === "But tell the clients." && await send.isEnabled());
    state.fail = null;
    await box.getByRole("button", { name: "Take what the Boss recommends" }).click();
    check(`AC-326 ${at} the recommended answer goes in one press, with what is typed; the card closes and stands under Answered`,
      await until(async () => { const s = await seen(page); return s.cards.length === 2 && s.over === 2; }, 3000) && JSON.stringify(asked.at(-1)) === JSON.stringify(["cards/5", { answer: "As you recommend: Round half up: the law says so.\n\nBut tell the clients." }]), JSON.stringify(asked.at(-1)));
    await page.click("#bossanswered summary");
    await shot(page, `boss-cards-answered-${name}-${size}`);
    check(`AC-326 ${at} an answered card shows the owner's words`, (await page.innerText("#bosspast")).includes("But tell the clients."));
    state.tasks = [{ id: "BILL-14", title: "Asked as he answered" }];
    await page.getByRole("button", { name: "Choose: Leave it: no work, and the clients ask again." }).click();
    check(`AC-326 ${at} an option is an answer`, await until(async () => (await seen(page)).cards.length === 1, 3000) && JSON.stringify(asked.at(-1)) === JSON.stringify(["cards/6", { answer: "Leave it: no work, and the clients ask again." }]), JSON.stringify(asked.at(-1)));
    check(`AC-328 ${at} an answer brings the waiting tasks with it, with no Refresh`, await until(async () => (await page.locator("#bosstasks a").allInnerTexts()).join() === "BILL-14 Asked as he answered", 3000));
    state.tasks = [];
    // another browser answered it first: the words say so, and the list shows it
    const last = page.locator('.bosscard[data-card="4"] textarea');
    await last.fill("Mine.");
    state.fail = "It was answered already: look at it again.";
    Object.assign(state.cards.find((c) => c.id === LONG.id), { answer: "Theirs.", answered_at: NOW });
    await last.press("Control+Enter");
    check(`AC-326 ${at} Ctrl+Enter sends the owner's words; one answered elsewhere first shows that answer`, await until(async () => (await seen(page)).none === "Nothing waits for you.", 3000) && JSON.stringify(asked.at(-1)) === JSON.stringify(["cards/4", { answer: "Mine." }]) && (await page.innerText("#bosspast")).includes("Theirs."), JSON.stringify(await seen(page)));
    // AC-328: the row's "waits for you" leads here, so the tasks it counts stand here too
    const tasks = () => page.evaluate(() => ({ links: [...document.querySelectorAll("#bosstasks a")].filter((a) => a.offsetWidth).map((a) => [a.textContent, a.getAttribute("href")]), ink: [...document.querySelectorAll("#bosstasks a")].every((a) => getComputedStyle(a).color === getComputedStyle(document.querySelector("h1")).color), low: Math.min(...[...document.querySelectorAll("#bosstasks a")].map((a) => a.getBoundingClientRect().height)), none: document.querySelector("#bosscards > .msay")?.textContent ?? "", wide: document.documentElement.scrollWidth <= innerWidth }));
    state.tasks = [{ id: "BILL-12", title: "<b>Which</b> rate " + "a".repeat(200) }, { id: "BILL-13", title: "Round up?" }];
    await page.click("#bossagain");
    const listedTasks = await until(async () => (await tasks()).links.length === 2, 3000), waiting = await tasks();
    check(`AC-328 ${at} For you lists the tasks that wait for the owner too, each with its link, and does not say that nothing waits`, listedTasks && waiting.links[0][0].startsWith("BILL-12 <b>Which</b>") && waiting.links[1].join() === "BILL-13 Round up?,/kanban/BILL-13" && !waiting.none && waiting.wide && waiting.ink && (!phone || waiting.low >= 44), JSON.stringify(waiting));
    await shot(page, `boss-cards-tasks-${name}-${size}`);
    state.tasks = [];
    await page.click("#bossagain");
    check(`AC-328 ${at} with none it says that nothing waits`, await until(async () => { const t = await tasks(); return !t.links.length && t.none === "Nothing waits for you."; }, 3000), JSON.stringify(await tasks()));
    // a list asked for before a newer one comes after it
    state.tasks = [{ id: "BILL-12", title: "Answered since" }];
    let go;
    const asks = new Promise((done) => { state.late = { asked: done, goes: new Promise((then) => { go = then; }) }; });
    await page.click("#bossagain");
    await asks;
    Object.assign(state, { tasks: [{ id: "BILL-13", title: "Asked since" }] });
    await page.click("#bossagain");
    const newer = await until(async () => (await tasks()).links.length === 1, 3000), came = page.waitForResponse("**/boss/cards");
    go();
    await (await came).finished();
    await page.waitForTimeout(100);
    check(`AC-328 ${at} a late list replaces no newer one`, newer && (await tasks()).links[0]?.[0] === "BILL-13 Asked since", JSON.stringify(await tasks()));
    state.tasks = [];
    await page.click("#bossagain");
    await until(async () => !(await tasks()).links.length, 3000);
    const beside = page.locator("#bosspast .bossrow", { hasText: "Theirs." });
    const besides = await beside.innerText();
    await beside.scrollIntoViewIfNeeded();
    await shot(page, `boss-cards-unsent-${name}-${size}`);
    check(`AC-326 ${at} what was typed there stands beside that answer, in sight`, await beside.isVisible() && ["Not sent: it was answered before, from another page", "Mine."].every((w) => besides.includes(w)));
    Object.assign(state, { fail: null, unread: "The tasks' store is busy." });
    await page.click("#bossagain");
    check(`AC-326 ${at} a list that cannot be read says so and keeps what is shown`, await until(async () => (await seen(page)).read.includes("The tasks' store is busy."), 3000) && (await seen(page)).over === 4);
    state.unread = null;

    // Decisions: the row that answered in the owner's place
    const rows = (await seen(page)).answers;
    check(`AC-326 ${at} a row that answered in the owner's place says the question and the rule, and a reversed one how`, rows.length === 2 && ["It answered in your place:", ANSWER.question, `By your rule: “${ANSWER.rule}”`, "Wrong"].every((w) => rows[0].includes(w)) && rows[1].includes("Reversed: answered by the owner.") && !rows[1].includes("Wrong"), JSON.stringify(rows));
    const doubt = page.locator('.bossrow[data-row="9"]'), posts = asked.length;
    await doubt.getByRole("button", { name: "Wrong", exact: true }).click();
    const says = await doubt.innerText();
    await doubt.getByRole("button", { name: "Cancel" }).click();
    check(`AC-326 ${at} Wrong says what follows and asks; Cancel marks nothing`, says.includes("does nothing there for 24 hours") && asked.length === posts && await doubt.getByRole("button", { name: "Wrong", exact: true }).isVisible(), says);
    await doubt.getByRole("button", { name: "Wrong", exact: true }).click();
    state.fail = "That row holds no answer of the Boss's that still stands.";
    await doubt.getByRole("button", { name: "Mark it wrong" }).click();
    check(`AC-326 ${at} a refused Wrong says terminumd's words`, await until(async () => (await doubt.innerText()).includes(state.fail), 3000));
    state.fail = null;
    await doubt.getByRole("button", { name: "Mark it wrong" }).click();
    check(`AC-326 ${at} Mark it wrong reverses it, and the row says so`, await until(async () => (await doubt.innerText()).includes("Reversed: marked wrong."), 3000) && asked.at(-1)[0] === "journal/9/wrong", JSON.stringify(asked.at(-1)));
    check(`AC-326 ${at} no error on the page (cards)`, f.errors.length === 0, f.errors.join());
    if (!phone) {
      theme = LIGHT;
      Object.assign(state, { cards: [card(5), structuredClone(OVER)], rows: [row(9), row(8, { answer: { ...ANSWER, reversed: "marked wrong" } })] });
      await page.goto(`${ORIGIN}/boss/?project=b`);
      await page.waitForSelector(".bosscard");
      await page.waitForSelector(".bossanswer");
      const light = await faint(page, [".bossabout", ".bosscard h4", ".bosschoice .bosstext", ".bosscard .msay", ".bosscard .field", ".bossanswer .msay", ".bossanswer .bosswhy", ".bossreversed"]);
      check(`AC-326 ${at} every text is readable in a light theme`, light.length === 0, JSON.stringify(light));
      await shot(page, `boss-cards-light-${name}-${size}`);
    }
  } finally { await f.close(); }
}

export async function webBossCards(browser, name) {
  for (const [size, device] of SIZES) {
    runningIn(`${name} ${size}`);
    await theCards(browser, name, size, device);
  }
}
