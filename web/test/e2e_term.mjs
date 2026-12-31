// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// AC-52 checks for e2e_panel.mjs, on the web app's terminal view: each paragraph of the history
// and the screen is a block of its own (iOS 26.4+ selects nothing in a long run of inline lines;
// older iOS froze), the paragraph that goes on into the screen loose, and on a touch screen about `keep` lines while following the output; the
// Copy button for touch screens. The real term.js and touchcopy.js run in a blank page; the
// messages are the ones the bridge sends.

import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { check } from "./check.mjs";

const STATIC = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../static");
const ORIGIN = "http://web.test";
const PAGE = `<!doctype html><link rel=stylesheet href="/style.css"><link rel=stylesheet href="/layout.css">
<body style="margin:0"><main id="term" class="wrap" style="height:600px;width:400px;overflow:auto">
<p id="note" hidden></p><div id="hist"></div><div id="screen"></div></main>
<button id="bottom"></button><p id="paused" hidden></p><button id="copyfab" hidden>Copy</button>
<script type="module">
import { TermView } from "/term.js";
import { answer } from "/requests.js";
import { copyButton, copyByCommand } from "/touchcopy.js";
import { cellAt } from "/cursor.js";
const $ = (id) => document.getElementById(id);
const sent = [];
const view = new TermView({ term: $("term"), hist: $("hist"), screen: $("screen"), note: $("note"),
  bottomBtn: $("bottom"), paused: $("paused"), send: (m) => sent.push(m), keep: 2000 });
const ansi = Array.from({ length: 16 }, () => "#808080");
view.setTheme({ bg: "#000000", fg: "#ffffff", cursor: "#ffffff", cursorText: "#000000", bold: "#ffffff", useBold: false, ansi });
// Line n: mostly paragraphs of 1-6 rows (prose wrapped by the program, re-joined in Wrap),
// tool marks and blank lines; lines 5000-5899 are one line iTerm soft-wrapped 900 times.
const words = "the loader patches require first so every module sees the same cache".split(" ");
const line = (n) => {
  if (n >= 5000 && n < 5900) return { r: [["x".repeat(80), null, null, 0]], e: n === 5899 };
  if (n % 7 === 0) return { r: [["\\u25cf Bash(npm test " + n + ")", null, null, 0]], e: true };
  if (n % 7 === 6) return { r: [], e: true };
  const t = Array.from({ length: 13 }, (_, i) => words[(n + i) % words.length]).join(" ");
  return { r: [[t.slice(0, 78), null, null, 0]], e: true };
};
const hist = (mode, first, count, ref) => {
  const m = { mode, first, oldest: 0, truncated: false, lines: Array.from({ length: count }, (_, i) => line(first + i)) };
  if (ref) answer({ ...m, t: "hist", ref });
  else { view.onHist(m); view.applyDue(); }
};   // as with the screen's message after it
const screen = (cols, n = 3) => new Promise((done) => { view.onScreen({ full: true, n, cols, rows: n,
  ch: Array.from({ length: n }, (_, i) => [i, line(9000 + i)]) }); requestAnimationFrame(() => requestAnimationFrame(done)); });
const part = (n, ch) => new Promise((done) => { view.onScreen({ full: false, n, cols: 80, rows: n, ch });
  requestAnimationFrame(() => requestAnimationFrame(done)); });
const touch = (type, fingers) => { const e = new Event(type); Object.defineProperty(e, "touches", { value: { length: fingers } }); $("term").dispatchEvent(e); };
const ends = (l) => l.classList.contains("eol") && !l.classList.contains("join");
// The rules, as a list of broken ones.
const broken = () => {
  const out = [], kids = [...$("hist").children];
  const firstLoose = kids.findIndex((c) => c.classList.contains("ln"));
  if (firstLoose >= 0 && kids.slice(firstLoose).some((c) => !c.classList.contains("ln"))) out.push("a block after loose lines");
  const dom = [...$("hist").querySelectorAll(".ln")];
  if (dom.length !== view.hist.length || dom.some((el, i) => el !== view.hist[i].el)) out.push("lines out of order");
  if (view.hist.some((r, i) => i && r.n !== view.hist[i - 1].n + 1)) out.push("missing lines");
  for (const b of kids.filter((c) => c.classList.contains("blk"))) {
    // only a huge soft-wrapped line is cut, every 400 lines (older lines of it loaded before such a block are one more)
    const cut = b.childElementCount === 400 || b.nextElementSibling?.childElementCount === 400;
    if (!ends(b.lastElementChild) && !cut) out.push("a block ends inside a paragraph");
    if ([...b.children].slice(0, -1).some(ends)) out.push("a block holds two paragraphs");
    if (b.childElementCount > 400) out.push("a block of " + b.childElementCount);
  }
  if (view.hist.length && view.hist.at(-1).el.parentNode !== $("hist")) out.push("the last line is in a block");
  // the screen: its first paragraph loose (it goes on from the history's), then one block each
  const rows = view.screen.map((r) => r.el), first = rows.findIndex(ends) + 1 || rows.length;
  if (rows.slice(0, first).some((el) => el.parentNode !== $("screen"))) out.push("the screen's first paragraph is in a block");
  for (const el of rows.slice(first)) {
    const b = el.parentNode;
    if (b === $("screen") || !b.classList.contains("blk")) out.push("a screen line outside a block");
    else if (!ends(b.lastElementChild) || [...b.children].slice(0, -1).some(ends)) out.push("a screen block that is not one paragraph");
  }
  if ([...$("screen").querySelectorAll(".ln")].some((el, i) => el !== rows[i])) out.push("screen lines out of order");
  if ([...$("screen").children].some((c) => c.classList.contains("blk") && !c.childElementCount)) out.push("an empty screen block");
  return out;
};
window.copied = [];
window.copyByCommand = copyByCommand;
copyButton($("copyfab"), $("term"), (text) => { window.copied.push(text); });
window.t = { view, hist, screen, part, line, touch, broken, cellAt, sent, blocks: () => $("hist").querySelectorAll(".blk").length };
window.ready = true;
</script>`;

export async function webTerm(browser) {
  const page = await browser.newPage({ reducedMotion: "reduce" });
  await page.route(`${ORIGIN}/**`, (route) => {
    const p = new URL(route.request().url()).pathname;
    if (p === "/") return route.fulfill({ contentType: "text/html", body: PAGE });
    const f = path.join(STATIC, path.normalize(p));
    if (!f.startsWith(STATIC) || !fs.existsSync(f)) return route.fulfill({ status: 404, body: "" });
    return route.fulfill({ contentType: p.endsWith(".css") ? "text/css" : "text/javascript", body: fs.readFileSync(f) });
  });
  const errors = [];
  page.on("pageerror", (e) => errors.push(String(e)));
  await page.goto(`${ORIGIN}/`);
  await page.waitForFunction(() => window.ready);
  const run = (fn, arg) => page.evaluate(fn, arg);
  const state = () => run(() => ({ broken: t.broken(), lines: t.view.hist.length, first: t.view.hist[0]?.n, blocks: t.blocks() }));

  await run(async () => { await t.screen(80); t.hist("reset", 3000, 3000); });
  let s = await state();
  check("AC-52 web: 3000 lines of history are kept in blocks that end where a paragraph ends", !s.broken.length && s.blocks >= 20, JSON.stringify(s));

  await run(() => { t.view.toBottom(); t.hist("append", 6000, 20); });
  s = await state();
  check("AC-52 web: following the output, a touch screen keeps about 2000 lines", !s.broken.length && s.lines >= 2000 && s.lines < 2000 + 800 + 20, JSON.stringify(s));
  const more = 2400 - s.lines, was = s;                       // up to a fifth over: nothing cut (each cut lays out all in WebKit)
  await run((m) => { t.view.toBottom(); for (let k = 0; k < m; k += 5) t.hist("append", 6020 + k, Math.min(5, m - k)); }, more);
  s = await state();
  check("AC-52 web: following the output, appends up to a fifth over the lines kept cut nothing", !s.broken.length && s.first === was.first && s.lines === was.lines + more,
    JSON.stringify({ was, more, s }));
  await run((m) => { t.view.toBottom(); t.hist("append", 6020 + m, 5); }, more);
  s = await state();
  check("AC-52 web: past a fifth over, whole blocks go down to the lines kept", !s.broken.length && s.lines >= 2000 && s.lines < 2400, JSON.stringify(s));

  const first = s.first;
  await run((f) => t.hist("prepend", f - 1000, 1000), first);
  s = await state();
  check("AC-52 web: older lines loaded on scrolling up join the blocks in order", !s.broken.length && s.first === first - 1000, JSON.stringify(s));

  // an older page still on its way: the cap waits, and a page that no longer fits is refused
  const before = s.lines;
  await run((next) => { t.pendingOlder = t.view.older(t.view.hist[0].n); t.view.toBottom(); t.hist("append", next, 5); }, s.first + s.lines);
  s = await state();
  check("AC-52 web: the cap waits while older lines are on their way", !s.broken.length && s.lines === before + 5 && await run(() => t.view.loading), JSON.stringify(s));
  await run(async (f) => {
    t.hist("prepend", f - 2000, 1000, t.sent.at(-1).ref);
    await t.pendingOlder;
    t.view.applyDue();
  }, s.first);
  const gap = await state();
  check("AC-52 web: older lines that would leave a gap are refused", !gap.broken.length && gap.first === s.first && gap.lines === s.lines
    && !(await run(() => t.view.loading)), JSON.stringify(gap));

  await run(() => t.screen(60));
  s = await state();
  check("AC-52 web: a new width re-joins the lines and rebuilds the blocks", !s.broken.length, JSON.stringify(s));

  // the screen: 12 rows, each paragraph a block; a tap finds its row through the blocks
  await run(() => t.screen(80, 12));
  s = await state();
  const blocks = await run(() => document.querySelectorAll("#screen > .blk").length);
  check("AC-52 web: each paragraph of the screen is a block of its own, but the first", !s.broken.length && blocks >= 5, JSON.stringify({ ...s, blocks }));
  const tapped = await run(() => {
    const el = t.view.screen[9].el, r = el.getClientRects()[0];
    el.scrollIntoView();
    const q = el.getClientRects()[0];
    return { inBlock: el.parentNode.classList.contains("blk"), at: t.cellAt(document.getElementById("screen"), q.left + 2, q.top + q.height / 2), had: !!r };
  });
  check("AC-52 web: a tap on a screen row inside a block finds that row", tapped.inBlock && tapped.at?.row === 9, JSON.stringify(tapped));

  // updates of some rows: the blocks stay while the paragraphs do, and follow them when they change
  const changes = await run(async () => {
    const blks = () => [...document.querySelectorAll("#screen > .blk")];
    const out = {}, before = blks();
    await t.part(12, [[9, { r: [["\u25cf Bash(npm run build)", null, null, 0]], e: true }]]);
    out.same = { broken: t.broken(), kept: blks().length === before.length && blks().every((b, i) => b === before[i]) };
    await t.part(12, [[2, { r: [["x".repeat(80), null, null, 0]], e: false }]]);   // row 2 now goes on in row 3
    out.joined = { broken: t.broken(), fewer: blks().length < before.length };
    await t.part(8, []);
    out.shrunk = { broken: t.broken(), rows: document.querySelectorAll("#screen .ln").length };
    await t.part(14, Array.from({ length: 6 }, (_, i) => [8 + i, t.line(9100 + i)]));
    out.grown = { broken: t.broken(), rows: document.querySelectorAll("#screen .ln").length };
    return out;
  });
  check("AC-52 web: a row's new text keeps the screen's blocks", !changes.same.broken.length && changes.same.kept, JSON.stringify(changes.same));
  check("AC-52 web: a row whose line end goes away joins its paragraph's block", !changes.joined.broken.length && changes.joined.fewer, JSON.stringify(changes.joined));
  check("AC-52 web: fewer and more screen rows keep one block per paragraph",
    !changes.shrunk.broken.length && changes.shrunk.rows === 8 && !changes.grown.broken.length && changes.grown.rows === 14, JSON.stringify(changes));

  // a finger lifted waits 400 ms before updates go on: not when another touch began meanwhile,
  // nor while a second finger is still down
  const held = await run(async () => {
    const wait = () => new Promise((r) => setTimeout(r, 500));
    t.touch("touchstart", 1); t.touch("touchend", 0); t.touch("touchstart", 1); await wait();
    const next = t.view.touching;
    t.touch("touchstart", 2); t.touch("touchend", 1); await wait();
    const other = t.view.touching;
    t.touch("touchend", 0); await wait();
    return { next, other, lifted: t.view.touching };
  });
  check("AC-52 web: updates stay paused for a new touch and a finger still down, and go on after the lift",
    held.next && held.other && !held.lifted, JSON.stringify(held));

  // one line iTerm soft-wrapped 900 times (lines 5000-5899) is cut into blocks of at most 400
  await run(async () => { t.hist("reset", 4900, 1100); });
  s = await state();
  check("AC-52 web: one huge soft-wrapped line is cut into bounded blocks", !s.broken.length, JSON.stringify(s));
  // older lines that end inside such a line: a block of their own when the next one is full
  await run(() => { t.hist("reset", 5500, 500); t.hist("prepend", 5200, 300); });
  s = await state();
  check("AC-52 web: older lines of a huge soft-wrapped line keep blocks bounded", !s.broken.length && s.first === 5200, JSON.stringify(s));

  // the Copy button: shown while terminal text is selected, copying it even when the tap
  // cleared the selection and the terminal then caught up (moving the selected line into a
  // block), then clearing it
  const fab = () => run(() => document.getElementById("copyfab").hidden);
  await run(() => { window.picked = [...document.querySelectorAll("#hist > .ln")].at(-1); getSelection().selectAllChildren(window.picked); });
  await page.waitForTimeout(100);
  const word = await run(() => String(getSelection()).trimEnd());
  check("AC-52 web: a Copy button appears while terminal text is selected", !(await fab()) && word.length > 0);
  await run(() => { t.hist("append", 6000, 150); });                     // queued: the terminal is paused
  await run(() => getSelection().removeAllRanges());                     // what a tap on it does on iOS
  await page.waitForTimeout(100);
  check("AC-52 web: (the terminal caught up and moved the selected line into a block)", await run(() => window.picked.parentElement.classList.contains("blk")));
  await run(() => document.getElementById("copyfab").click());
  await page.waitForTimeout(100);
  const copied = await run(() => window.copied);
  check("AC-52 web: … and copies the selection the tap cleared", copied.length === 1 && copied[0] === word, JSON.stringify(copied));
  await page.waitForTimeout(800);
  check("AC-52 web: … then the selection is gone and so is the button", await fab() && !(await run(() => String(getSelection()))));
  await run(() => { getSelection().selectAllChildren(document.getElementById("note")); });
  await page.waitForTimeout(800);
  check("AC-52 web: a selection outside the terminal shows no Copy button", await fab());
  // without HTTPS (a Tailscale address) the button copies with the older copy command
  const byCommand = await run(() => {
    let got = null;
    const grab = () => { got = String(getSelection()); };
    document.addEventListener("copy", grab);
    const ok = window.copyByCommand("line one\n  line two");
    document.removeEventListener("copy", grab);
    return { ok, got, insecure: !window.isSecureContext, left: String(getSelection()) };
  });
  check("AC-52 web: without HTTPS the text is copied by the older copy command, line ends kept",
    byCommand.insecure && byCommand.got === "line one\n  line two" && byCommand.left === "", JSON.stringify(byCommand));
  // a long selection holds at most one history limit's worth of lines (audit #3): 1201 appends
  // with a limit of 500 queue as one message of 500 lines, and the release shows exactly those
  const long = await run(() => {
    getSelection().selectAllChildren([...document.querySelectorAll("#hist .ln")].at(-1));
    const start = t.view.hist.at(-1).n + 1;
    for (let k = 0; k < 1201; k++) t.view.onHist({ mode: "append", first: start + k, oldest: Math.max(0, start + k + 1 - 500), truncated: true,
      lines: [{ r: [["held " + (start + k), null, null, 0]], e: true }] });
    const q = t.view.queued.map((m) => [m.first, m.lines.length]);
    const t0 = performance.now();
    getSelection().removeAllRanges(); t.view.resume();
    return { q, start, ms: performance.now() - t0, first: t.view.hist[0]?.n, last: t.view.hist.at(-1)?.n, broken: t.broken() };
  });
  check("AC-52 web: a selection held over 1201 appends queues one message within the 500-line limit, and the release catches up",
    long.q.length === 1 && long.q[0][1] === 500 && long.last === long.start + 1200 && long.first >= long.start + 701 && !long.broken.length, JSON.stringify(long));
  // a terminal hidden behind Files or View (a phone) draws nothing until shown (audit #16)
  const behind = await run(async () => {
    const term = document.getElementById("term"), rows = () => [...document.querySelectorAll("#screen .ln")].map((el) => el.textContent);
    term.hidden = true;
    const before = rows(), last = t.view.hist.at(-1).n;
    t.view.onScreen({ full: true, n: 3, cols: 80, rows: 3, ch: [0, 1, 2].map((i) => [i, { r: [[i ? "row " + i : "behind files", null, null, 0]], e: true }]) });
    t.view.onHist({ mode: "append", first: last + 1, oldest: t.view.oldest, truncated: true, lines: [{ r: [["hidden line", null, null, 0]], e: true }] });
    await new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
    const hidden = { same: rows().join() === before.join(), histLast: t.view.hist.at(-1).n, queued: t.view.queued.length, banner: !document.getElementById("paused").hidden };
    term.hidden = false; t.view.resume();
    return { hidden, last, after: rows()[0], histLast: t.view.hist.at(-1).n, queued: t.view.queued.length, broken: t.broken() };
  });
  check("AC-52 web: a terminal hidden behind Files draws nothing, without the paused note, and shows the latest screen and lines when shown",
    behind.hidden.same && behind.hidden.histLast === behind.last && behind.hidden.queued === 1 && !behind.hidden.banner &&
    behind.after === "behind files" && behind.histLast === behind.last + 1 && !behind.queued && !behind.broken.length, JSON.stringify(behind));
  // AC-31 the rows that scrolled go with the screen after them, or without one when none comes
  const due = await run(async () => {
    const wait = (ms) => new Promise((done) => setTimeout(done, ms)), frames = () => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
    const shot = (n) => ({ mode: "append", first: n, oldest: t.view.oldest, truncated: true, lines: [{ r: [["due " + n, null, null, 0]], e: true }] });
    const row = (s) => ({ full: false, n: 3, cols: 80, rows: 3, ch: [[0, { r: [[s, null, null, 0]], e: true }]] });
    const lastN = () => t.view.hist.at(-1).n, out = {};
    let n = lastN() + 1;
    t.view.onHist(shot(n));
    out.waits = lastN() === n - 1;
    t.view.onScreen(row("with it"));
    await frames();
    out.withScreen = lastN() === n;
    // a screen on its way as the next rows come: those wait for theirs
    n = lastN() + 1;
    t.view.onHist(shot(n));
    t.view.onScreen(row("first"));
    t.view.onHist(shot(n + 1));
    await frames();
    out.onlyItsOwn = lastN() === n;
    t.view.onScreen(row("second"));
    await frames();
    out.thenTheNext = lastN() === n + 1;
    // no screen comes: the screen did not change
    n = lastN() + 1;
    t.view.onHist(shot(n));
    await wait(40);
    out.stillWaits = lastN() === n - 1;
    await wait(120);
    out.goesAlone = lastN() === n;
    // terminumd's word: no screen follows (at once), or one does (waited for past 100 ms, then with it)
    n = lastN() + 1;
    t.view.onHist({ ...shot(n), screen: false });
    out.noneFollows = lastN() === n;
    n = lastN() + 1;
    t.view.onHist({ ...shot(n), screen: true });
    await wait(160);
    out.oneFollowsWaits = lastN() === n - 1;
    t.view.onScreen(row("late"));
    await frames();
    out.oneFollowsWith = lastN() === n;
    // the view frozen while they wait: queued in order, none lost
    n = lastN() + 1;
    t.view.onHist(shot(n));
    getSelection().selectAllChildren(document.querySelector("#hist .ln:last-child") ?? document.querySelectorAll("#hist .ln")[0]);
    t.view.onHist(shot(n + 1));
    out.frozenQueued = t.view.queued.length && lastN() === n - 1;
    getSelection().removeAllRanges();
    t.view.resume();
    await frames();
    out.thawed = lastN() === n + 1;
    // older lines while rows wait: they keep waiting
    n = lastN() + 1;
    const oldest = t.view.hist[0].n;
    t.view.onHist(shot(n));
    t.view.onHist({ mode: "prepend", first: oldest - 1, oldest: 0, truncated: false, lines: [{ r: [["older", null, null, 0]], e: true }] });
    out.prepend = t.view.hist[0].n === oldest - 1 && lastN() === n - 1;
    t.view.onScreen(row("third"));
    await frames();
    out.afterPrepend = lastN() === n;
    // a new history: what waited is dropped
    n = lastN() + 1;
    t.view.onHist(shot(n));
    t.view.onHist({ mode: "reset", first: 100, oldest: 0, truncated: false, lines: [{ r: [["anew", null, null, 0]], e: true }] });
    await wait(150);
    out.reset = lastN() === 100 && t.view.hist.length === 1 && !t.view.due.length && !t.view.met.length;
    return out;
  });
  check("AC-31 web: the rows that scrolled wait for the screen after them, only theirs, or 100 ms; at once when terminumd says none follows, past 100 ms when it says one does; frozen they queue in order; older lines pass; a new history drops them",
    Object.values(due).every(Boolean) && Object.keys(due).length === 14, JSON.stringify(due));
  // a history anew and its screen (as switchgate.js hands them on) are looked at once, both in place, whatever kept the view still
  const anew = await run(async () => {
    const out = {}, looks = [], frames = () => new Promise((d) => requestAnimationFrame(() => requestAnimationFrame(d)));
    const row = (x) => ({ r: [[x, null, null, 0]], e: true });
    const both = (n) => { t.view.onHist({ mode: "reset", first: 0, oldest: 0, truncated: false, screen: true, lines: [row(`hist ${n}`)] }); t.view.onScreen({ full: true, n: 1, cols: 80, rows: 1, ch: [[0, row(`screen ${n}`)]] }); };
    const texts = () => [...document.querySelectorAll("#hist .ln, #screen .ln")].map((el) => el.textContent).join();
    const seen = (n) => looks.splice(0).join("|") === `true hist ${n},screen ${n}` && texts() === `hist ${n},screen ${n}`;
    await frames();
    t.view.onRows = (full) => looks.push(`${full} ${texts()}`);
    both(1);
    out.atOnce = seen(1);
    await frames();
    out.once = !looks.length;
    const term = document.getElementById("term"), select = () => getSelection().selectAllChildren(document.querySelector("#screen .ln"));
    select(); both(2);
    out.selected = texts() === "hist 1,screen 1" && !looks.length;
    getSelection().removeAllRanges();
    t.view.flush();                                  // its frame may come before "selectionchange"
    out.letGo = seen(2);
    await frames();
    out.letGoOnce = !looks.length;
    term.hidden = true; both(3);
    out.hidden = texts() === "hist 2,screen 2" && !looks.length;
    term.hidden = false; t.view.resume();
    out.shown = seen(3);
    // older lines asked for while a history anew waits: folds go in as their rows do, in order, before the one look
    const told = [];
    t.view.onHistory = (m) => told.push(m.mode); t.view.onScreenFolds = (list) => told.push(`screen folds ${list.length}`);
    select();
    t.view.onHist({ mode: "reset", first: 5, oldest: 0, truncated: false, screen: true, lines: [row("hist 5")] });
    t.view.onScreen({ full: true, n: 1, cols: 80, rows: 1, ch: [[0, row("screen 5")]], folds: [[0, 0, "a fold"]] });
    t.view.onHist({ mode: "prepend", first: 4, oldest: 0, truncated: false, lines: [row("hist 4")] });
    out.foldsWait = !told.length && !looks.length;
    getSelection().removeAllRanges(); t.view.flush();
    out.foldsInOrder = told.join() === "reset,prepend,screen folds 1" && looks.join() === "true hist 4,hist 5,screen 5";
    t.view.onRows = t.view.onHistory = t.view.onScreenFolds = null;
    return out;
  });
  check("AC-02 web: a history anew is drawn with its screen, looked at once with both in place: at once, after a selection (its frame before the browser's word that it went), and when shown again; its folds and older lines' go in with their rows",
    Object.values(anew).every(Boolean) && Object.keys(anew).length === 9, JSON.stringify(anew));
  check("AC-52 web: no page errors", !errors.length, errors.join("; "));
  await page.close();
}
