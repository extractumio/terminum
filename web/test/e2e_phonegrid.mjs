// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// AC-13 on a phone, against a fake terminumd (fake.mjs): the on-screen keyboard and the hot keys
// panel make the view shorter and never a coding agent's pane on the normal screen (it prints its
// screen anew on every size, and an input taller than a short pane leaves its rows in tmux's
// history), also after Files took the terminal's place; a full-screen program and a shell are
// their grid and get the view's rows. AC-40: a cursor that moves
// above the view brings its row to the view's top, the input's lines under it kept in sight.
// Alone: node web/test/e2e_all.mjs webPhoneGrid.

import { check, until } from "./check.mjs";
import { drawn, group, item, line, openPage, pause, PHONE, TABLET, settledSize, sizesOf } from "./fake.mjs";

const SID = "tmux:local:terminum:%1";
const cursorLine = (text) => ({ r: [[text, null, null, 0], [" ", null, null, 256]], e: true });
const RULE = "─".repeat(44);
const KEYBOARD = { width: 390, height: 500 };     // what a phone's keyboard leaves of the page

// AC-18. A full scrollback puts the input and both status lines at the bottom of the view.
async function inputClear(browser, device, inset) {
  const screen = [...Array.from({ length: 60 }, (_, i) => line("output " + i)), line(RULE),
    cursorLine("❯ Check the change to the terminal input"),
    line(RULE), line("  ~/api  ·  52% context"), line("  ⏵⏵ permissions on")];
  const f = await openPage(browser, { device, screen, cols: 46, settings: { page: {}, css: 1 }, css: `:root { --safe-bottom: ${inset}px; }`,
    layout: [group("main", [item(SID, "api", { agent: "claude", shell: false })])] });
  const { page } = f;
  const ready = () => page.waitForFunction(() => {
    const t = document.querySelector("#term");
    return document.querySelector("#screen .inbox .cur") && getComputedStyle(t).getPropertyValue("--safe-bottom")
      && t.scrollHeight - t.clientHeight - t.scrollTop < 1;
  }, null, { timeout: 5000 });
  const geometry = () => page.evaluate(() => {
    const rect = (s) => document.querySelector(s).getBoundingClientRect();
    const visible = (s) => [...document.querySelectorAll(s)].map(e => e.getBoundingClientRect()).filter(r => r.height);
    const term = rect("#term"), hot = rect("#hotkeys"), bottom = hot.height ? hot.top : innerHeight;
    const safe = innerHeight - parseFloat(getComputedStyle(document.documentElement).getPropertyValue("--safe-bottom"));
    const inside = (r) => r.top >= term.top && r.bottom <= term.bottom + 1;
    const buttons = visible("#fabs button, #bottom"), status = visible("#screen .foot .status");
    return { pressed: document.querySelector("#footfab").ariaPressed, count: buttons.length, status: status.length,
      whole: status.every(inside), cursor: inside(rect("#screen .cur")), box: inside(rect("#screen .inbox")),
      clear: buttons.every(r => r.top >= term.bottom && r.height >= 44 && r.width >= 44 && r.bottom <= Math.min(bottom, safe)
        && (!hot.height || bottom - r.bottom <= 6)) && (!hot.height || rect("#hotkeys .keys").bottom <= safe),
      hot: hot.height > 0, gap: bottom - term.bottom };
  });
  const measure = async (label, pressed, count, scrolled = false) => {
    let g;
    const ok = await until(async () => {
      g = await geometry();
      const strip = g.gap - (g.hot ? 0 : inset);
      return g.pressed === String(pressed) && g.status === (pressed ? 2 : 0) && g.count === count && g.clear
        && strip >= 44 && strip <= 54 && (scrolled || (g.whole && g.cursor && g.box));
    }, 3000);
    check(`AC-18 ${device.viewport.width} px ${label} — controls clear of the terminal`, ok, JSON.stringify(g));
  };
  await ready();
  await measure("status hidden", false, 3);
  await page.click("#footfab");
  await measure("status shown", true, 3);
  await page.reload();
  await ready();
  await measure("remembered status", true, 3);
  if (device === TABLET) {
    await page.focus("#kbd");
    await page.keyboard.press("ArrowUp");
    await measure("hardware keyboard", true, 1);
  } else {
    await page.click("#keysfab");
    await page.waitForSelector("#hotkeys");
    await measure("hot keys", true, 3);
    await page.evaluate(() => document.documentElement.style.setProperty("--safe-bottom", "8px"));
    await measure("inset changed with hot keys open", true, 3);
    await page.evaluate(() => { document.querySelector("#term").scrollTop -= 48; });
    await page.waitForSelector("#bottom");
    await measure("scrolled", true, 4, true);
  }
  await f.close();
}

export async function webPhoneGrid(browser) {
  await inputClear(browser, PHONE, 34);
  await inputClear(browser, TABLET, 20);
  const f = await openPage(browser, { device: PHONE, layout: [group("main", [item(SID, "api", { agent: "claude", shell: false, sub: ["2.1", "~/api"] })])] });
  const { page, sent } = f;
  await drawn(page);
  const sizes = () => sizesOf(sent);
  const settled = () => settledSize(page, sent);
  const cursor = cursorLine("❯ fix the ");
  const box = (alt) => {
    const rows = [line("⏺ Done."), line(""), line(RULE), cursor, line(RULE), line("  ? for shortcuts")];
    f.say({ t: "screen", sid: SID, full: true, n: rows.length, cols: 46, rows: rows.length, alt, ch: rows.map((r, i) => [i, r]) });
  };
  box(false);
  const tall = await settled();

  // the keyboard comes up, then the hot keys panel over it: the view is shorter, the pane is not
  await page.setViewportSize(KEYBOARD);
  await page.evaluate(() => document.getElementById("kbd").focus());
  await page.keyboard.type("a");                                  // a key sends this page's size (AC-13)
  const typing = await settled();
  await page.setViewportSize({ ...KEYBOARD, height: 420 });
  const shorter = await settled();
  const fits = await page.evaluate(() => { const t = document.getElementById("term"), cs = getComputedStyle(t); return Math.floor((t.clientHeight - parseFloat(cs.paddingTop) - parseFloat(cs.paddingBottom)) / parseFloat(cs.lineHeight)); });
  check("AC-13 a phone: the keyboard and the hot keys panel leave a normal-screen pane its rows (the view scrolls those it does not hold)",
    tall.rows > fits + 5 && sizes().length >= 2 && sizes().every((m) => m.rows === tall.rows),
    JSON.stringify({ tall, typing, shorter, fits, all: sizes().map((m) => m.rows) }));
  check("AC-13 a touch screen names the widest grid as the most such a pane's window keeps: it never makes it narrower",
    sizes().every((m) => m.most === 240 && m.cols < 60), JSON.stringify(sizes().map((m) => [m.cols, m.most])));

  // Files takes the terminal's place and gives it back, the keyboard still up: the rows are kept
  await page.locator("#views button", { hasText: "Files" }).click();
  await pause(page, 500);
  await page.locator("#views button", { hasText: "Terminal" }).click();
  await pause(page, 500);
  await page.evaluate(() => document.getElementById("kbd").focus());
  await page.keyboard.type("c");
  const after = await settled();
  check("AC-13 a phone: Files shown and the terminal again, the keyboard up: the pane still has its rows", after.typing && sizes().every((m) => m.rows === tall.rows),
    JSON.stringify({ after, all: sizes().map((m) => m.rows) }));

  // a full-screen program is its grid: it gets the rows the view holds, and the pane its own again after it
  box(true);
  const full = await settled();
  box(false);
  const back = await settled();
  check("AC-13 a phone: a full-screen program gets the rows the view holds above the keyboard, the normal screen after it its rows again",
    full.rows === fits && full.cols === tall.cols && back.rows === tall.rows, JSON.stringify({ full, back, fits, tall }));
  check("AC-13 a phone: a full-screen program's window is the view's (the most it keeps: its own columns), the normal screen's after it any again",
    full.most === full.cols && back.most === 240, JSON.stringify({ full, back }));

  // the view at its tallest again, then a taller one (the browser's toolbar folds): the pane grows with it
  await page.setViewportSize({ width: 390, height: 900 });
  const grown = await settled();
  check("AC-13 a phone: a view taller than before gives the pane its rows", grown.rows > tall.rows, JSON.stringify({ grown, tall }));

  // an input taller than the view above the keyboard, the cursor at its end; it moves to the first
  // line, out of sight above: that line comes to the view's top, never down to its end
  await page.setViewportSize(KEYBOARD);
  await pause(page, 300);
  const words = (i) => `line ${i} of a long prompt typed on the phone`;
  const input = (at) => {
    const rows = [line(RULE), ...Array.from({ length: 30 }, (_, i) => (i === at
      ? cursorLine(`${i ? "  " : "❯ "}${words(i)}`) : line(`${i ? "  " : "❯ "}${words(i)}`))), line(RULE), line("  ? for shortcuts")];
    f.say({ t: "screen", sid: SID, full: true, n: rows.length, cols: 46, rows: rows.length, ch: rows.map((r, i) => [i, r]) });
  };
  input(29);
  await pause(page, 300);
  await page.keyboard.type("b");                                  // typing follows the cursor for a moment
  input(0);
  await pause(page, 300);
  const seen = await page.evaluate(() => {
    const t = document.getElementById("term").getBoundingClientRect(), c = document.querySelector("#screen .cur").getBoundingClientRect();
    const rows = [...document.querySelectorAll("#screen .inbox .ln")].filter((l) => { const b = l.getBoundingClientRect(); return b.height && b.top >= t.top - 1 && b.bottom <= t.bottom + 1; });
    return { top: Math.round(c.top - t.top), rows: rows.length, h: Math.round(c.height) };
  });
  check("AC-40 a phone: a cursor that moved above the view comes to the view's top, the input's lines under it in sight",
    seen.top >= 0 && seen.top <= seen.h && seen.rows >= 8, JSON.stringify(seen));
  await page.close();

  // a shell is its grid: its pane follows the view under the keyboard
  const sh = await openPage(browser, { device: PHONE });
  await drawn(sh.page);
  const shSizes = () => sizesOf(sh.sent);
  await pause(sh.page, 800);
  const open = shSizes().at(-1);
  await sh.page.setViewportSize(KEYBOARD);
  await pause(sh.page, 1000);
  const under = shSizes().at(-1);
  check("AC-13 a phone: a shell's pane follows the view under the keyboard, its window never wider than the view",
    under.rows < open.rows - 5 && open.most === open.cols && under.most === under.cols, JSON.stringify({ open, under }));
  await sh.page.close();
}
