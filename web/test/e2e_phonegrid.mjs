// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// AC-13 on a phone, against a fake terminumd (fake.mjs): the on-screen keyboard and the hot keys
// panel make the view shorter and never a coding agent's pane on the normal screen (it prints its
// screen anew on every size, and an input taller than a short pane leaves its rows in tmux's
// history), also after Files took the terminal's place; a full-screen program and a shell are
// their grid and get the view's rows. AC-40: a cursor that moves
// above the view brings its row to the view's top, the input's lines under it kept in sight.
// Alone: node web/test/e2e_all.mjs webPhoneGrid.

import { check } from "./check.mjs";
import { drawn, group, item, line, openPage, pause, PHONE, settledSize, sizesOf } from "./fake.mjs";

const SID = "tmux:local:terminum:%1";
const RULE = "─".repeat(44);
const KEYBOARD = { width: 390, height: 500 };     // what a phone's keyboard leaves of the page

export async function webPhoneGrid(browser) {
  const f = await openPage(browser, { device: PHONE, layout: [group("main", [item(SID, "api", { agent: "claude", shell: false, sub: ["2.1", "~/api"] })])] });
  const { page, sent } = f;
  await drawn(page);
  const sizes = () => sizesOf(sent);
  const settled = () => settledSize(page, sent);
  const cursor = { r: [["❯ fix the ", null, null, 0], [" ", null, null, 256]], e: true };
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
      ? { r: [[`${i ? "  " : "❯ "}${words(i)}`, null, null, 0], [" ", null, null, 256]], e: true } : line(`${i ? "  " : "❯ "}${words(i)}`))), line(RULE), line("  ? for shortcuts")];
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
