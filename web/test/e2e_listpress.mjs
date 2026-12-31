// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// A press on the session list while the list changes under it (AC-07), against a fake terminumd: a layout that
// comes between a press and its lift, or a row that glides away from under the pointer, loses no press, on the
// session page and on the board; the layout is drawn right after. Each case sends its layout inside the press.
// Alone: node web/test/e2e_all.mjs webListPress.

import { check, runningIn, until } from "./check.mjs";
import { drawn, fakeBoard, group, item, openPage, ORIGIN, pause, PHONE, THEME, WIDE } from "./fake.mjs";

const ID = (n) => `tmux:local:terminum:%${n}`;
/** The sessions `ns`, in order, titled with `mark`: another layout for each mark, so the list is drawn anew. */
const layout = (mark, ns = [1, 2, 3, 4, 5, 6]) => [group("main", ns.map((n) => item(ID(n), `row ${n}${mark}`, { index: String(n), window: `@${n}`,
  ...(n === 5 ? { plan: { pct: 40, done: 2, total: 5, stale: false, partial: false } } : {}) })), { wid: "local/main", new: "New window" })];
const row = (n) => `#sessions .item[data-id$="%${n}"]`;
const shown = (page) => page.evaluate(() => document.querySelector("#sessions .item.on")?.dataset.id.split("%")[1]);
const titled = (page, n) => page.evaluate((s) => document.querySelector(s)?.textContent ?? "", row(n));
const redrawn = (page, n, mark) => until(async () => (await titled(page, n)).includes(`row ${n}${mark}`), 2000);
/** The layout sent, and the page's word that it came: its header names the shown session anew, whatever the list does. */
const lay = async (f, mark, ns) => {
  f.say({ t: "layout", groups: layout(mark, ns) });
  await f.page.waitForFunction((m) => document.getElementById("current").textContent.includes(m), mark, { timeout: 10000 });
};

/** A mouse press on `sel`, `during()` between its down and its lift; `down`: px under its top, else its middle. */
async function press(page, sel, during, down = null) {
  const r = await page.evaluate((s) => { const r = document.querySelector(s).getBoundingClientRect(); return { x: r.left + r.width / 2, top: r.top, h: r.height }; }, sel);
  await page.mouse.move(r.x, r.top + (down ?? r.h / 2));
  await page.mouse.down();
  await during();
  await page.mouse.up();
}

async function mouse(browser) {
  const f = await openPage(browser, { device: { ...WIDE, reducedMotion: "no-preference" }, layout: layout("") });
  const { page, sent } = f;
  await drawn(page);

  let held = "";
  await press(page, row(3), async () => { await lay(f, " a"); held = await titled(page, 3); });
  await page.keyboard.type("x");
  check("AC-07 a layout that comes between a press on a row and its lift does not lose the press: the session opens", await until(async () => (await shown(page)) === "3", 2000), `shown %${await shown(page)}`);
  await until(() => sent.some((m) => m.t === "in"), 2000);
  const typed = sent.findIndex((m) => m.t === "in"), to = sent.slice(0, typed + 1).filter((m) => m.t === "sub").at(-1)?.id;
  check("AC-07 … and a key typed at once goes to it, not to the session shown before", typed >= 0 && to === ID(3), `to ${to}`);
  check("AC-07 … the row stays as it was until the lift, then the list is drawn with that layout", !held.includes("row 3 a") && await redrawn(page, 3, " a"), `${held} → ${await titled(page, 3)}`);

  // a session put on top: the rows it passes glide a row down (AC-92), away from under a pointer at rest. Each glide
  // stands still from its start until the next mousedown, however late that comes, and goes on from there
  await page.evaluate(() => {
    document.documentElement.style.setProperty("--dur-pop", "3000ms");
    document.documentElement.style.setProperty("--ease-out", "linear");
    const animate = Element.prototype.animate, waiting = new Set();
    Element.prototype.animate = function (...a) { const g = animate.apply(this, a); if (a[1]?.id === "glide") { g.playbackRate = 0; waiting.add(g); } return g; };
    addEventListener("mousedown", () => { window.were = waiting.size; for (const g of waiting) g.playbackRate = 1; waiting.clear(); }, true);
    window.settleGlides = () => { for (const g of waiting) { g.playbackRate = 1; g.finish(); } waiting.clear(); };
  });
  await lay(f, " b", [6, 1, 2, 3, 4, 5]);
  await press(page, row(2), () => pause(page, 1000), 6);       // its 53 px in 3 s: 17 px by the lift
  const were = await page.evaluate(() => window.were), opened = await until(async () => (await shown(page)) === "2", 2000);
  check("AC-07 a press on a row that glides to a new place opens that row's session", were > 0 && opened, `${were} glides, shown %${await shown(page)}`);
  // drawn anew by the click, the rows carry on from where they were: glides of their own, for the time left
  const on = await page.evaluate(() => { const g = document.getElementById("sessions").getAnimations({ subtree: true }).filter((a) => a.id === "glide").map((a) => a.effect.getTiming().duration); window.settleGlides(); return g; });
  check("AC-92 … and the glide goes on after the press, for the time it had left", on.length > 0 && on.every((ms) => ms > 1000), on.join());

  // a drag that starts while the rows glide lands where the list shows them then, at their new places
  await lay(f, " b", [5, 6, 1, 2, 3, 4]);
  const at = (n) => page.evaluate((s) => { const r = document.querySelector(s).getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; }, row(n));
  const from = await at(3), top = await page.evaluate(() => document.querySelector("#sessions li").parentElement.getBoundingClientRect().top + 4);
  await page.mouse.move(from.x, from.y);
  await page.mouse.down();
  await page.mouse.move(from.x, top, { steps: 5 });
  await page.mouse.up();
  const order = () => sent.filter((m) => m.t === "reorder").at(-1)?.ids.map((id) => id.split("%")[1]).join("");
  check("AC-07 a row dragged to the top while the rows glide goes there", await until(() => order() === "356124", 2000), order());
  await page.evaluate(() => window.settleGlides());

  const clones = () => sent.filter((m) => m.t === "clone").map((m) => m.id).join();
  await press(page, `#sessions li:has(> [data-id$="%4"]) > .clone`, () => lay(f, " c", [6, 1, 2, 3, 4, 5]));
  check("AC-07 a row's Clone pressed over a layout still clones", await until(async () => clones() === ID(4), 2000), clones());

  const subs = () => sent.filter((m) => m.t === "sub").length, before = subs();
  await press(page, row(4), () => lay(f, " d", [6, 1, 2, 3, 5]));
  const gone = await until(async () => !(await page.$(row(4))), 2000);
  await press(page, `${row(5)} .plpct`, () => lay(f, " e", [6, 1, 2, 3]));
  const gone5 = await until(async () => !(await page.$(row(5))), 2000);
  check("AC-07 a row whose session closed during the press opens nothing, its plan's percent neither: the shown session stays, the row goes",
    gone && gone5 && (await shown(page)) === "2" && subs() === before && !sent.some((m) => m.t === "plan"), `shown %${await shown(page)}, ${subs() - before} opened, ${JSON.stringify(sent.filter((m) => m.t === "plan"))}`);

  // a press whose lift never comes (a menu of the browser's took it): the mouse, moving again with nothing pressed,
  // frees the list and drags nothing
  await page.evaluate((s) => document.querySelector(s).dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, pointerType: "mouse", pointerId: 1, button: 0, buttons: 1 })), row(2));
  await lay(f, " f", [6, 1, 2, 3]);
  const kept = await titled(page, 2);
  const r = await page.evaluate((s) => { const r = document.querySelector(s).getBoundingClientRect(); return { x: r.left + 40, y: r.top + 10 }; }, row(6));
  await page.mouse.move(r.x, r.y);
  await page.mouse.move(r.x, r.y + 20);
  const freed = await redrawn(page, 2, " f"), dragged = await page.evaluate(() => document.querySelectorAll("#sessions .dragging, #sessions .dragghost").length);
  check("AC-07 a press whose lift never came holds the list only until the mouse moves again, and drags no row", kept.includes("row 2 e") && freed && !dragged, `${kept} → ${await titled(page, 2)}, dragged ${dragged}`);
  check("no page errors", !f.errors.length, f.errors.join(" | "));
  await f.close();
}

/** A finger: its click comes after its lift, so the row it pressed must still be there then. The page's clock stands still but where a step moves it. */
async function finger(browser) {
  const f = await openPage(browser, { device: PHONE, layout: layout("") }), { page } = f;
  await drawn(page);
  await page.clock.install();
  await page.clock.pauseAt(await page.evaluate(() => Date.now() + 60000));
  const fire = (type, id = 7) => page.evaluate(([s, type, id]) => {
    if (type === "pointerdown") window.tapped = document.querySelector(s);
    (id === 7 ? window.tapped : document.body).dispatchEvent(new PointerEvent(type, { bubbles: true, cancelable: true, pointerType: "touch", pointerId: id, button: 0 }));
  }, [row(3), type, id]);
  const stays = () => page.evaluate(() => window.tapped.isConnected);
  await fire("pointerdown");
  await lay(f, " a");
  await fire("pointercancel", 8);                               // another finger's, elsewhere on the page
  await page.clock.runFor(50);
  const other = await stays();
  await fire("pointerup");
  await page.clock.runFor(300);
  const late = await stays();
  await page.evaluate(() => window.tapped.click());
  await page.clock.runFor(50);
  check("AC-07 a tap over a layout: the row is still there for the click after the lift, and opens; another finger's end does not take it", other && late && (await shown(page)) === "3" && (await titled(page, 3)).includes("row 3 a"),
    JSON.stringify({ other, late, shown: await shown(page), title: await titled(page, 3) }));
  await fire("pointerdown");
  await lay(f, " b");
  await fire("pointercancel");
  await page.clock.runFor(50);
  check("AC-07 a finger that scrolls the list lets it be drawn at once", (await titled(page, 3)).includes("row 3 b"), await titled(page, 3));
  check("no page errors", !f.errors.length, f.errors.join(" | "));
  await f.close();
}

async function board(browser) {
  const f = await openPage(browser, { device: WIDE, layout: layout(""), url: "/kanban/" }), { page } = f;
  await fakeBoard(page, { meta: () => ({ projects: [], users: [], sessions: [], hosts: [], theme: THEME, agents: [] }), tasks: () => [], counts: {} });
  await page.goto(`${ORIGIN}/kanban/`);
  await page.waitForSelector(row(3), { timeout: 10000 });
  await press(page, row(3), async () => {
    f.say({ t: "layout", groups: layout(" a") });
    f.say({ t: "note", msg: "after the layout" });             // the board's header names no session: this says the layout came
    await page.waitForFunction(() => document.getElementById("toast")?.textContent.includes("after the layout"), null, { timeout: 10000 });
  });
  const led = await until(() => page.evaluate(() => location.pathname + decodeURIComponent(location.hash)).then((u) => u === `/sessions/#/${ID(3)}/`, () => false), 5000);
  check("AC-07 on the board a press on a row over a layout leads to its session", led, page.url());
  check("no page errors", !f.errors.length, f.errors.join(" | "));
  await f.close();
}

export async function webListPress(browser, name) {
  runningIn(`${name} 1400×900`);
  await mouse(browser);
  runningIn(`${name} 390×844`);
  await finger(browser);
  runningIn(`${name} Kanban`);
  await board(browser);
}
