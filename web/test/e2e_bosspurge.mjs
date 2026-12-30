// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// terminum-boss.md AC-321 on the page against a fake terminumd (fake.mjs), wide and on a phone: Purge in the Boss panel's
// Decisions: what it asks, what it sends, the rows that changed meanwhile, a remark being written; and the journals of
// deleted projects, each a link. What goes and what stays: `boss::purge::tests` in terminumd.
import { check, runningIn, until } from "./check.mjs";
import { faint, gate, row } from "./e2e_bosspanel.mjs";
import { LIGHT, openPage, ORIGIN, shot, SIZES, THEME } from "./fake.mjs";

const NOW = new Date().setHours(12, 0, 0, 0) / 1000, DAY = 86_400, UNTIL = new Date(2026, 11, 30, 12).getTime() / 1000;
const ROWS = [row(3, "act", "add_comment", { why: "Asked." }), row(2, "act", "run_task", { why: "It is due.", outcome: "running" }), row(1, "seat", "Turned on", { why: "by the owner" })];
const GONE = [{ id: "old", name: "<b>Old</b> shop " + "x".repeat(120), at: UNTIL - 9 * DAY }, { id: "7f3", name: null, at: UNTIL }, { id: "b", name: "Billing", at: UNTIL }];
const WEIGHED = { last: 3, rows: 1, until: UNTIL, stay: 2, which: "a1" };
const json = (r, data, status = 200) => r.fulfill({ status, contentType: "application/json", body: JSON.stringify(data) });

const seen = (page) => page.evaluate(() => {
  const box = document.getElementById("bosspurging"), shown = (n) => n.offsetHeight > 0;
  const keys = [...box.querySelectorAll("button"), document.getElementById("bosspurge"), ...[...document.querySelectorAll("#bossgone a")].filter(shown)];
  return { open: shown(box), says: [...box.querySelectorAll("p:not([role])")].map((p) => p.textContent).join(" "), error: box.querySelector("[role=alert]:not([hidden])")?.textContent ?? "", keys: [...box.querySelectorAll("button")].map((b) => b.textContent),
    told: document.getElementById(document.activeElement?.getAttribute("aria-describedby") ?? "")?.textContent ?? "",
    expanded: document.getElementById("bosspurge").getAttribute("aria-expanded"), focus: document.activeElement?.id || document.activeElement?.textContent, rows: document.querySelectorAll("#bossrows .bossrow").length,
    gone: shown(document.getElementById("bossdeleted")), links: [...document.querySelectorAll("#bossgone li")].map((li) => [li.querySelector("a").textContent, li.querySelector("a").getAttribute("href"), li.querySelector("span").textContent]),
    tall: Math.min(...keys.map((k) => k.getBoundingClientRect().height)), wide: document.documentElement.scrollWidth <= innerWidth && box.scrollWidth <= box.clientWidth + 1 };
});

async function thePurge(browser, name, size, device) {
  const at = `(${name} ${size})`, phone = !!device.isMobile, f = await openPage(browser, { device }), { page } = f, asked = [];
  const state = { name: "Billing", gone: false, rows: structuredClone(ROWS), weighed: WEIGHED, deleted: GONE, refuse: null, fail: null, theme: THEME, more: false, reading: null, purging: null };
  const now = async (is) => until(async () => is(await seen(page)), 3000);
  try {
    await page.route("**/api/messages/meta", (r) => json(r, { projects: !state.gone ? [{ id: "b", name: "Billing", color: 0 }] : [], theme: state.theme }));
    await page.route("**/api/task-projects/b/boss/journal**", async (r) => {
      const req = r.request(), path = new URL(req.url()).pathname.split("/boss/")[1];
      if (path !== "journal/purge" && req.url().includes("before=")) return json(r, { name: "Billing", gone: false, rows: [row(0, "act", "older")], more: false, row: { state: "on", says: "" } });
      if (path !== "journal/purge") await state.reading;
      if (path !== "journal/purge") return json(r, { name: state.name, gone: state.gone, rows: state.rows, more: state.more, row: !state.gone ? { state: "on", says: "" } : null, kept: [], expected: [], deleted: state.deleted });
      asked.push([req.method(), req.postDataJSON()]);
      if (state.fail) return json(r, { error: state.fail }, 400);
      if (req.method() === "GET") return json(r, state.weighed);
      await state.purging;
      if (state.refuse) return json(r, { error: state.refuse }, 400);
      state.rows = [row(4, "purge", "Journal purged", { why: "by the owner", result: "Rows purged: 1, the newest of 2026-12-30 12:00. Rows that stayed: 2.", lasting: true }), ...state.rows.slice(1)];
      return json(r, state.weighed);
    });
    await page.route("**/api/task-projects/b/boss/cards", (r) => json(r, { cards: [], tasks: [] }));
    await page.goto(`${ORIGIN}/boss/?project=b`);
    await page.waitForSelector(".bossrow");
    const key = page.locator("#bosspurge"), cancel = page.locator("#bosspurging").getByRole("button", { name: "Cancel" });
    await key.click();
    await now((s) => s.open);
    const asks = await seen(page);
    check(`AC-321 ${at} Purge asks first: how many rows go, until which day, how many stay and which`, asks.says.startsWith("1 row goes for good, up to 30 Dec 2026, with your remarks on it. 2 rows stay: what has no end yet, ")
      && asks.keys.join() === "Purge 1 row,Cancel" && asks.focus === "Cancel" && asks.told.startsWith("1 row goes for good, ") && asks.expanded === "true" && asked.length === 1, JSON.stringify(asks));
    check(`AC-321 ${at} the question fits the page${phone ? ", its keys a finger" : ""}`, asks.wide && (!phone || asks.tall >= 44), JSON.stringify([asks.wide, asks.tall]));
    await shot(page, `boss-purge-${name}-${size}`);
    await page.keyboard.press("Escape");
    const shut = await seen(page);
    await key.click();
    await now((s) => s.open);
    await cancel.click();
    check(`AC-321 ${at} Esc and Cancel close it, nothing sent, the focus on its key`, !shut.open && shut.focus === "bosspurge" && !(await seen(page)).open && (await seen(page)).expanded === "false" && asked.every(([method]) => method === "GET"), JSON.stringify([shut, asked]));
    // rows changed since he was asked: nothing goes, the reason and the numbers as they are now
    await key.click();
    await now((s) => s.open);
    Object.assign(state, { refuse: "The journal changed since you were asked. Nothing was purged.", weighed: { ...WEIGHED, last: 5, rows: 1249, which: "b2" } });
    await page.getByRole("button", { name: "Purge 1 row" }).click();
    check(`AC-321 ${at} rows that changed since are asked about anew, with why`, await now((s) => s.error === state.refuse && s.says.startsWith("1,249 rows go for good, ") && s.keys[0] === "Purge 1,249 rows") && (await seen(page)).rows === 3, JSON.stringify(await seen(page)));
    state.refuse = null;
    await page.getByRole("button", { name: "Purge 1,249 rows" }).click();
    check(`AC-321 ${at} the press names the rows he was asked about; the journal is read anew, the purge a row of it`, await now((s) => !s.open && s.rows === 3) && JSON.stringify(asked.filter(([method]) => method === "POST").map(([, body]) => body)) === JSON.stringify([{ last: 3, which: "a1" }, { last: 5, which: "b2" }])
      && await until(async () => (await page.locator(".bossrow", { hasText: "Journal purged" }).innerText()).includes("Rows purged: 1, "), 3000), JSON.stringify(asked));
    // nothing to purge; terminumd does not answer
    state.weighed = { last: 4, rows: 0, until: null, stay: 3, which: "0" };
    await key.click();
    check(`AC-321 ${at} with no row to go it says so and has no such key`, await now((s) => s.says.startsWith("No row can go now. 3 rows stay: ") && s.keys.join() === "Cancel"), JSON.stringify(await seen(page)));
    await cancel.click();
    state.fail = "The tasks' store is busy.";
    await key.click();
    check(`AC-321 ${at} numbers that cannot be read say why`, await now((s) => s.error === state.fail && !s.says && s.keys.join() === "Cancel"), JSON.stringify(await seen(page)));
    await cancel.click();
    state.fail = null;
    // a remark being written is not taken from under the owner's hands
    const sent = asked.length;
    await page.getByRole("button", { name: "Add remark" }).first().click();
    await key.click();
    check(`AC-321 ${at} while a remark is being written it says to end that first`, await now((s) => s.error === "Save or cancel the remark you are writing first; All shows its row." && s.keys.join() === "Cancel") && asked.length === sent, JSON.stringify(await seen(page)));
    await cancel.click();
    await page.locator(".bossform").getByRole("button", { name: "Cancel" }).click();
    // the other way round: a remark begun closes the question; none begins while a purge is under way, whose refusal is seen
    state.weighed = WEIGHED;
    await key.click();
    await now((s) => s.open);
    await page.getByRole("button", { name: "Add remark" }).first().click();
    const begun = await seen(page);
    check(`AC-321 ${at} a remark begun closes the question, so no purge takes it`, !begun.open && await page.locator(".bossform").count() === 1, JSON.stringify(begun));
    await page.locator(".bossform").getByRole("button", { name: "Cancel" }).click();
    const purging = gate(), reading = gate();
    Object.assign(state, { purging: purging.shut, refuse: "The tasks' store is busy." });
    await key.click();
    await now((s) => s.open);
    await page.getByRole("button", { name: "Purge 1 row" }).click();
    await page.getByRole("button", { name: "Add remark" }).first().click();
    await key.click();
    await page.click("#bossagain");
    await page.keyboard.press("Escape");
    const under = await seen(page), forms = await page.locator(".bossform").count();
    purging.open();
    check(`AC-321 ${at} a purge under way takes no remark and is not left by Refresh, Esc or its key: its refusal is seen`, under.open && !forms && await now((s) => s.open && s.error === state.refuse), JSON.stringify([under, forms]));
    // it went: the rows shown before it are no page to read on from
    Object.assign(state, { purging: null, refuse: null, more: true });
    await cancel.click();
    await page.click("#bossagain");
    await page.waitForSelector("#bossmore:not([hidden])");
    await key.click();
    await now((s) => s.open);
    state.reading = reading.shut;
    await page.getByRole("button", { name: "Purge 1 row" }).click();
    await now((s) => !s.open);
    const reads = !(await page.locator("#bossmore").isVisible());
    Object.assign(state, { more: false });
    reading.open();
    check(`AC-321 ${at} no Show more reads on from rows that went`, reads && await now((s) => s.rows === state.rows.length), JSON.stringify(await seen(page)));
    state.reading = null;
    // the deleted projects, but for the one shown
    const gone = await seen(page);
    check(`AC-321 ${at} deleted projects are links to their journals, by name, or by ID where none was kept`, gone.gone && gone.links.length === 2 && gone.links[0][0] === GONE[0].name && /\/boss\/\?project=old$/.test(gone.links[0][1]) && gone.links[0][2] === "last row 21 Dec 2026"
      && gone.links[1][0] === "Project 7f3" && gone.wide && (!phone || gone.tall >= 44), JSON.stringify(gone));
    await page.locator("#bossdeleted").scrollIntoViewIfNeeded();
    await shot(page, `boss-deleted-${name}-${size}`);
    Object.assign(state, { gone: true, weighed: WEIGHED });
    await page.click("#bossagain");
    check(`AC-321 ${at} a deleted project's panel names it, and Purge is there`, await until(async () => (await page.textContent("#bossstate")).startsWith("This project is gone"), 3000) && await page.textContent("#bosstitle") === "Billing · Boss" && await key.isVisible(), await page.textContent("#bosstitle"));
    state.deleted = [];
    await page.click("#bossagain");
    check(`AC-321 ${at} with none deleted the panel has no such part`, await now((s) => !s.gone));
    if (!phone) {
      Object.assign(state, { theme: LIGHT, deleted: GONE, gone: false });
      await page.goto(`${ORIGIN}/boss/?project=b`);
      await page.waitForSelector(".bossrow");
      await key.click();
      await now((s) => s.open);
      const light = await faint(page, ["#bosspurging p:not([role])", "#bosspurging .msay", "#bosspurging .danger", "#bosspurge", "#bossgone a", "#bossgone .bosswhen", "#bossdeleted .msay"]);
      check(`AC-321 ${at} the question and the links are readable in a light theme`, light.length === 0, JSON.stringify(light));
      await shot(page, `boss-purge-light-${name}-${size}`);
    }
    check(`AC-321 ${at} no error on the page (purge)`, f.errors.length === 0, f.errors.join());
  } finally { await f.close(); }
}

export async function webBossPurge(browser, name) {
  for (const [size, device] of SIZES) {
    runningIn(`${name} ${size}`);
    await thePurge(browser, name, size, device);
  }
}
