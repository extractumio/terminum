// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// terminum-boss.md AC-333 on the page against a fake terminumd (fake.mjs), wide and on a phone: a card that holds a call says
// it in words and shows it exactly, with Confirm and Decline alone, one press sent; closed, what became of the call; and in
// Decisions a row of the owner's turn and one he confirmed, with the exact call.
import { check, runningIn, until } from "./check.mjs";
import { faint } from "./e2e_bosspanel.mjs";
import { LIGHT, openPage, ORIGIN, shot, SIZES, THEME } from "./fake.mjs";

const NOW = new Date().setHours(12, 0, 0, 0) / 1000;
const CALL = { tool: "create_agent", arguments: { name: "Haiku", kind: "claude", command: `claude --append-system-prompt "<b>be brief</b> → end" ${"x".repeat(300)}` } };
const card = (id, act = {}, extra = {}) => ({ id, about: `Card ${id}'s matter.`, why_you: "Its command runs in your shell.", recommended: "Add it: the digest needs a cheap one.", options: ["Leave it: Sonnet does it."],
  default_at: null, at: NOW - 60 * id, answer: null, answered_at: null, act: { call: CALL, says: "Add an agent to the pool: name → “Haiku”.", how: null, outcome: null, result: null, ...act }, ...extra });
const over = (id, answer, act) => card(id, act, { answer, answered_at: NOW - id });
const OVER = [over(21, "Confirmed.", { how: "confirmed", outcome: "refused", result: "Changed since it was proposed." }), over(22, "Confirmed.", { how: "confirmed", outcome: "unknown" }),
  over(23, "No press in 7 days: not run.", { how: "late" })];
const row = (id, extra) => ({ id, kind: "act", what: "create_agent", at: NOW - 10, task: null, session: null, why: "A cheap one.", typed: null, outcome: "done", result: "Haiku is in the pool.", lasting: false, remarks: [], answer: null, owner: null, call: null, ...extra });
const json = (r, data, status = 200) => r.fulfill({ status, contentType: "application/json", body: JSON.stringify(data) });

const seen = (page) => page.evaluate(() => ({
  open: [...document.querySelectorAll("#bosscards .bosscard")].map((c) => ({ id: +c.dataset.card, text: c.innerText.replaceAll("\ufe0e", ""), call: c.querySelector("pre")?.textContent, keys: [...c.querySelectorAll("button")].map((b) => b.textContent), fields: c.querySelectorAll("textarea, input").length, off: [...c.querySelectorAll("button")].every((b) => b.disabled) })),
  over: [...document.querySelectorAll("#bosspast .bossrow")].map((c) => c.innerText),
  error: document.querySelector("#bosscards [role=alert]:not([hidden])")?.textContent ?? "",
  least: Math.min(...[...document.querySelectorAll("#foryou button")].filter((b) => b.offsetWidth).map((b) => Math.round(b.getBoundingClientRect().height))),
  wide: document.documentElement.scrollWidth <= innerWidth && [...document.querySelectorAll(".bossrow, .bosscall")].every((r) => r.scrollWidth <= r.clientWidth + 1),
  joined: [...document.querySelectorAll(".bosscall")].some((r) => getComputedStyle(r).fontVariantLigatures !== "none"),
}));

async function theCalls(browser, name, size, device) {
  const at = `(${name} ${size})`, phone = !!device.isMobile;
  const f = await openPage(browser, { device }), { page } = f, asked = [];
  const state = { cards: [card(1), card(2), card(3), ...structuredClone(OVER)], fail: null, hold: null };
  let theme = THEME;
  const is = (id) => state.cards.find((c) => c.id === id);
  try {
    await page.route("**/api/messages/meta", (r) => json(r, { projects: [{ id: "b", name: "Billing", color: 0 }], theme }));
    await page.route("**/api/task-projects/b/boss/**", async (r) => {
      const req = r.request(), [, id, how] = new URL(req.url()).pathname.match(/\/boss\/cards\/(\d+)\/(\w+)$/) ?? [];
      if (req.url().includes("/journal")) return json(r, { name: "Billing", rows: [row(9, { owner: "confirm", call: CALL }), row(8, { what: "create_schedule", owner: "turn" }), row(7, {})], more: false, row: { state: "on", says: "" }, kept: [] });
      if (id) {
        asked.push(`${id}/${how}`);
        await state.hold;
        if (state.fail) return json(r, { error: state.fail }, 400);
        Object.assign(is(+id), { answer: how === "confirm" ? "Confirmed." : "Declined: not run.", answered_at: NOW });
        Object.assign(is(+id).act, how === "confirm" ? { how: "confirmed", outcome: "done", result: "Haiku is in the pool." } : { how: "declined" });
      }
      return json(r, { cards: [...state.cards].sort((a, b) => (a.answer !== null) - (b.answer !== null)), tasks: [] });
    });
    await page.goto(`${ORIGIN}/boss/?project=b#foryou`);
    await page.waitForSelector(".bosscard pre");
    await page.waitForSelector('.bossrow[data-row="9"]');
    const all = await seen(page), one = all.open[0];
    check(`AC-333 ${at} a card says its call in words and shows it exactly, as text`, ["Card 1's matter.", "Why you", "The Boss recommends", "Leave it: Sonnet does it.", "What Confirm runs", "Add an agent to the pool: name → “Haiku”.", "Confirm runs it once"].every((w) => one.text.includes(w))
      && one.call === `create_agent ${JSON.stringify(CALL.arguments, null, 2)}`, one.text.slice(0, 400));
    check(`AC-333 ${at} it takes Confirm and Decline, and no words`, JSON.stringify(one.keys) === JSON.stringify(["Confirm", "Decline"]) && one.fields === 0, JSON.stringify(one.keys));
    check(`AC-333 ${at} no two characters of a call are drawn as one`, !all.joined);
    check(`AC-333 ${at} a long call wraps, and the keys are a finger's on a phone`, all.wide && (!phone || all.least >= 44), String(all.least));
    await shot(page, `boss-act-${name}-${size}`);
    for (const px of [10, 20]) {
      await page.evaluate((px) => document.documentElement.style.setProperty("--size", `${px}px`), px);
      const sized = await seen(page);
      check(`AC-333 ${at} it fits at the size ${px}`, sized.wide && (!phone || sized.least >= 44), String(sized.least));
    }
    await page.evaluate(() => document.documentElement.style.removeProperty("--size"));

    const key = (id, how) => page.getByRole("button", { name: `${how} card ${id}` });
    state.fail = "The Boss is starting: press again in a moment.";
    await key(1, "Confirm").click();
    check(`AC-333 ${at} a refused press says why, and may come again`, await until(async () => { const s = await seen(page); return s.error === state.fail && !s.open[0].off; }, 3000), JSON.stringify((await seen(page)).error));
    state.fail = null;
    let go;
    state.hold = new Promise((ok) => { go = ok; });
    const before = asked.length;
    await key(1, "Confirm").evaluate((b) => { b.click(); b.click(); });
    check(`AC-333 ${at} while it runs neither key takes another press`, await until(async () => (await seen(page)).open[0].off, 3000) && asked.length === before + 1, asked.join());
    go();
    check(`AC-333 ${at} the confirmed call closes its card, which says what became of it`, await until(async () => (await seen(page)).open.length === 2, 3000)
      && asked.length === before + 1 && asked.at(-1) === "1/confirm");
    await key(2, "Decline").click();
    check(`AC-333 ${at} Decline runs nothing and closes the card`, await until(async () => (await seen(page)).open.length === 1, 3000) && asked.at(-1) === "2/decline", asked.join());
    // another page pressed first
    Object.assign(is(3), { answer: "Declined: not run.", answered_at: NOW });
    is(3).act.how = "declined";
    state.fail = "It was answered already: look at it again.";
    await key(3, "Confirm").click();
    check(`AC-333 ${at} one that another page pressed shows that press`, await until(async () => (await seen(page)).open.length === 0, 3000));
    await page.click("#bossanswered summary");
    const past = (await seen(page)).over, has = (id, ...words) => { const text = past.find((t) => t.includes(`Card ${id}\n`) || t.includes(`Card ${id} `) || t.startsWith(`Card ${id}`)) ?? ""; return words.every((w) => text.includes(w)); };
    check(`AC-333 ${at} closed ones say the press and how the call ended`, past.length === 6 && has(1, "Confirmed.", "Done", "Haiku is in the pool.") && has(2, "Declined: not run.") && has(21, "Not run", "Changed since it was proposed.")
      && has(22, "Outcome not known", "does not run it again") && has(23, "No press in 7 days: not run.") && !past.find((t) => t.startsWith("Card 23")).includes("You"), past.join("\n---\n").slice(0, 600));
    check(`AC-333 ${at} closed, nothing overflows`, (await seen(page)).wide);
    await shot(page, `boss-act-closed-${name}-${size}`);
    const rows = await page.evaluate(() => Object.fromEntries([...document.querySelectorAll("#bossrows .bossrow")].map((r) => [r.dataset.row, [r.innerText, r.querySelector("pre")?.textContent ?? ""]])));
    check(`AC-333 ${at} Decisions says whose word an act ran on, and the exact call he confirmed`, rows[9][0].includes("confirmed by the owner") && rows[9][1].startsWith("create_agent {") && rows[8][0].includes("in the owner's turn") && !rows[8][1] && !/owner/.test(rows[7][0]), JSON.stringify(rows).slice(0, 400));
    check(`AC-333 ${at} no error on the page`, f.errors.length === 0, f.errors.join());
    if (!phone) {
      theme = LIGHT;
      state.cards = [card(1), ...structuredClone(OVER)];
      await page.goto(`${ORIGIN}/boss/?project=b`);
      await page.waitForSelector(".bosscard pre");
      await page.click("#bossanswered summary");
      const light = await faint(page, [".bosscall", ".bosscard h4", ".bosstext", ".bosscard .msay", "#bosspast h4", "#bosspast .bossend", ".bossline1 .bosswhen"]);
      check(`AC-333 ${at} every text is readable in a light theme`, light.length === 0, JSON.stringify(light));
      await shot(page, `boss-act-light-${name}-${size}`);
    }
  } finally { await f.close(); }
}

export async function webBossActs(browser, name) {
  for (const [size, device] of SIZES) {
    runningIn(`${name} ${size}`);
    await theCalls(browser, name, size, device);
  }
}
