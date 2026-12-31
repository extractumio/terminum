// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// AC-31 a Markdown document drawn on the screen stays drawn while it grows (on the fake bridge of
// e2e_widgets.mjs, the terminal played by e2e_widgetsteady.mjs): a coding agent's reply or a
// shell's output, printed a few lines at a time past the screen's height, never shows its rows as
// text once drawn, nor an empty widget, also as the pane gets taller and its history comes anew before
// its screen; another document still waits its 150 ms.

import { check, until } from "./check.mjs";
import { open } from "./e2e_widgets.mjs";
import { terminal } from "./e2e_widgetsteady.mjs";
import { advance } from "./widgettime.mjs";

const filler = (n) => Array.from({ length: n }, (_, i) => `line ${i}`);
/** A reply of 70 lines in its parts as printed, longer than the 24-row terminal: its head scrolls into
 *  the history as it grows. A fence comes whole: until its closing line it is no part of the document. */
export function reply(agent, steps = 12) {
  const parts = [["⏺ # Plan", "", "  Some **bold** text.", ""], ["  ```mermaid", "  graph TD", "    A-->B", "  ```", ""]];
  for (let i = 0; i < steps; i++) parts.push([`  ## Step ${i}`, ""], [`  - item ${i} a`, `  - item ${i} b`, ""]);
  return agent ? parts : parts.map((p) => p.map((t) => t.replace(/^⏺ |^ {2}/, "")));
}

// in the page, each frame right before it is painted: once the document is drawn, whether a row of
// it shows as text, its widget is empty, or its diagram went back to its source
export function watchDoc(texts) {
  const want = new Set(texts.filter((t) => t.trim())), s = (window.doc = { frames: 0, drawn: false, raw: 0, first: null, empty: 0, undrawn: 0 });
  const probe = document.createElement("div");
  probe.style.cssText = "position: fixed; left: -10px; top: 0; height: 1px; width: 1px;";
  document.body.append(probe);
  const term = document.getElementById("term");
  let odd = false;
  new ResizeObserver(() => {
    s.frames++;
    const body = [...term.querySelectorAll(".ln.wg-host:not(.wg-raw)")].map((h) => h.shadowRoot?.querySelector('.wg[data-kind="markdown"] .body')).find(Boolean);
    if (body?.childElementCount) s.drawn = true;
    if (!s.drawn) return;
    const t = term.getBoundingClientRect();
    const raw = [...term.querySelectorAll(".ln:not(.wg-host):not(.wg-hid)")].find((el) => {
      const r = el.getBoundingClientRect();
      return want.has(el.textContent) && r.height && r.bottom > t.top && r.top < t.bottom;
    });
    if (raw) { s.raw++; s.first ??= raw.textContent; }
    if (!body?.childElementCount) s.empty++;
    const img = body?.querySelector("img.diagram");
    if (img?.complete && img.naturalWidth) s.diagram = true;
    else if (s.diagram) s.undrawn++;
  }).observe(probe);
  const tick = () => { odd = !odd; probe.style.width = odd ? "2px" : "1px"; requestAnimationFrame(tick); };
  requestAnimationFrame(tick);
}
export const docState = (page) => page.evaluate(() => ({ ...window.doc,
  widgets: [...document.querySelectorAll("#term .ln.wg-host")].filter((h) => h.shadowRoot?.querySelector('.wg[data-kind="markdown"]')).length,
  last: [...document.querySelectorAll("#term .ln.wg-host")].map((h) => h.shadowRoot?.querySelector('.wg[data-kind="markdown"] h2:last-of-type')?.textContent).find(Boolean) ?? null }));

/** The document's frames as AC-31 wants them once it is drawn: `at` names the run, `what` the document. */
export function checkDoc(at, what, s) {
  check(`${at} ${what} growing past the screen: once drawn, no frame shows its rows as text`, s.drawn && s.raw === 0, JSON.stringify(s));
  check(`${at} … nor an empty widget, nor its diagram as source`, s.empty === 0 && s.diagram && s.undrawn === 0, JSON.stringify(s));
}

export async function webWidgetGrow(browser, name = "") {
  const at = `AC-31 web app${name}:`;
  // late: each part's screen 150 ms after its history, past the 100 ms a history waits without terminumd's word;
  // single: a line at a time, as tmux may pass a part on: its heading joins the document drawn under it
  for (const [agent, late, single] of [[true, 0], [false, 0], [true, 150], [false, 150], [false, 0, true], [false, 150, true]]) {
    const what = (agent ? "an agent's reply" : "a shell's Markdown") + (late ? ", its screens late" : "") + (single ? ", a line at a time" : "");
    const parts = reply(agent), lines = parts.flat();
    const o = await open(browser, { history: [], screen: filler(2), clock: true, agent });
    await o.page.evaluate(watchDoc, lines.slice(lines.indexOf("") + 1));   // the heading may stand outside a shell's document
    const t = terminal(o.say, filler(2));
    // a pause past 150 ms after each part: it is drawn after the first, then grows
    for (const part of parts) {
      for (const chunk of single ? part.map((l) => [l]) : [part]) await t.print(o.page, chunk, late);
      await advance(o.page, 300);
    }
    await advance(o.page, 300);
    const s = await docState(o.page);
    checkDoc(at, what, s);
    check(`${at} … and it is one widget with its last line`, s.widgets === 1 && s.last === "Step 11", JSON.stringify(s));
    if (agent && !late) {
      // another reply under it is another document: text until 150 ms unchanged, as any new region
      await t.print(o.page, ["⏺ # Next", "", "  - one", "  - two"]);
      await advance(o.page, 48);
      const early = await o.page.evaluate(() => [...document.querySelectorAll("#term .ln.wg-host")].some((h) => h.textContent === "⏺ # Next"));
      await advance(o.page, 300);
      const after = await o.page.evaluate(() => [...document.querySelectorAll("#term .ln.wg-host:not(.wg-raw)")].some((h) => h.textContent === "⏺ # Next"));
      check(`${at} another reply after it waits 150 ms unchanged before it is drawn`, !early && after, JSON.stringify({ early, after }));
    }
    check(`${at} no page errors (${what})`, !o.errors.length, o.errors.join(" | "));
    await o.page.close();
  }
}

/** The pane made taller while its document is drawn, part of it in the history (a line over the terminal
 *  gone, a window made larger): tmux takes rows back, so terminumd sends the history anew, then the whole
 *  screen: here 50 ms later. Between them the history has lost rows the last screen has not got. */
export async function webWidgetSized(browser, name = "") {
  const at = `AC-31 web app${name}:`;
  for (const agent of [true, false]) {
    const what = agent ? "an agent's reply" : "a shell's Markdown";
    const parts = reply(agent), lines = parts.flat();
    const o = await open(browser, { history: [], screen: filler(2), clock: true, agent });
    await o.page.evaluate(watchDoc, lines.slice(lines.indexOf("") + 1));
    const t = terminal(o.say, filler(2));
    let anew = 0;
    for (const [i, part] of parts.entries()) {
      const had = t.sent;
      // every other part as the pane is made shorter; the others as it gets taller, or right before it does
      if (i % 2) await t.size(o.page, 12, part, 50);
      else if (i % 4) await t.size(o.page, 24, part, 50);
      else { await t.print(o.page, part); await t.size(o.page, 24, [], 50); }
      if (t.sent < had) anew++;
      await advance(o.page, 300);
    }
    const s = await docState(o.page);
    check(`${at} … (the history came anew in it)`, anew >= 5, String(anew));
    checkDoc(at, `${what} in a pane getting taller`, s);
    check(`${at} … and it is one widget with its last line`, s.widgets === 1 && s.last === "Step 11", JSON.stringify(s));
    // text selected meanwhile: the view is paused, its history as its screen, and catches up with both (AC-37)
    await t.size(o.page, 24, ["$ true", "words after it"], 50);
    await t.size(o.page, 20, [], 50);
    await advance(o.page, 300);
    const view = () => o.page.evaluate(() => ({ rows: [...document.querySelectorAll("#hist .ln, #screen .ln")].map((l) => l.textContent), selected: String(getSelection()), paused: !document.getElementById("paused").hidden }));
    const before = await view();
    await o.page.evaluate(() => getSelection().selectAllChildren([...document.querySelectorAll("#screen .ln")].at(-2)));
    const sized = t.size(o.page, 24, [], 0);         // done once the page shows it
    const paused = await until(async () => (await view()).paused);
    await o.page.waitForTimeout(300);
    const held = await view();
    await o.page.evaluate(() => getSelection().removeAllRanges());
    await sized;
    check(`${at} … text selected while the pane gets taller: no row moves until it is let go`,
      paused && held.selected === "words after it" && held.rows.join("\n") === before.rows.join("\n"), JSON.stringify({ paused, selected: held.selected, rows: [before.rows.length, held.rows.length] }));
    checkDoc(at, `${what} in a pane getting taller under a selection`, await docState(o.page));
    // cleared: the document goes in the frame the screen without it comes
    t.lines.length = 0;
    await t.size(o.page, 24, filler(3), 50);
    const left = await docState(o.page);
    check(`${at} ${what} cleared away is gone with its screen`, left.widgets === 0, JSON.stringify(left));
    check(`${at} no page errors (${what} in a pane getting taller)`, !o.errors.length, o.errors.join(" | "));
    await o.page.close();
  }
}
