// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// AC-06, AC-12, AC-36, AC-100 against a real private terminumd (e2e_live.mjs) with the real programs a user
// runs, where the other checks' stand-ins only imitate them: vim and mc (full-screen, their keys),
// and Claude Code in both of its TUIs, which copy and paste differently:
//   default     the normal screen, no mouse: the page selects and copies the rows itself;
//   fullscreen  the alternate screen and the mouse: Claude Code selects, and on the release copies
//               with pbcopy (here a stub) and OSC 52 twice, plain and in tmux's passthrough.
// Both take a pasted multi-line text as one paste, never as lines sent. A program not on PATH is a
// visible SKIP. Claude Code is the user's own install, not their login or state: it runs with --safe-mode
// (no CLAUDE.md, hooks, plugins or MCP servers), --tools '', an unreachable ANTHROPIC_BASE_URL (no model
// call) and a CLAUDE_CONFIG_DIR of its own in the run's folder, which says onboarding is done and its
// working folder trusted: ~/.claude.json and ~/.claude stay as they were, and the run's exit removes all.
// TM_TEST_NO_CLAUDE=1 leaves it out.
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { check, fills, shownPane, until } from "./check.mjs";
import { touchTypes } from "./e2e_livetouch.mjs";
import { watch } from "./e2e_widgetsteady.mjs";

const found = (cmd) => { try { return execFileSync("sh", ["-c", `command -v ${cmd}`], { encoding: "utf8" }).trim(); } catch { return ""; } };
const skip = (what, why) => console.log(`SKIP real program ${what}: ${why}`);
const text = (page) => page.evaluate(() => document.getElementById("screen").innerText);
const waitText = (page, t, ms = 15000) => page.waitForFunction((t) => document.getElementById("screen").innerText.includes(t), t, { timeout: ms }).then(() => true, () => false);
const SHELLS = /^-?(zsh|bash|sh|fish|dash)$/;
// the header's full-screen mark is in sight (AC-05), and beside it a coding agent's orange ! (turn its full screen off)
const inSight = (page, id) => page.evaluate((id) => document.getElementById(id).getBoundingClientRect().width > 0, id);
const marked = (page) => inSight(page, "curscreen");
const why = (page) => inSight(page, "curscreenwhy");
// AC-208's window: its title while open, else ""; closed by its Close
const notice = (page) => page.evaluate(() => (document.getElementById("noticebox").open ? document.getElementById("noticetitle").textContent : ""));
const noNotice = async (page, ms = 2500) => { await page.waitForTimeout(ms); return (await notice(page)) === ""; };
async function closeNotice(page) { await page.click("#noticeclose").catch(() => {}); await page.waitForTimeout(300); }

/** `cmd` in a new window of the private tmux, shown on the page as the user opens it: its pane. */
async function open(page, tmux, work, name, cmd) {
  const pane = tmux("new-window", "-P", "-F", "#{pane_id}", "-n", name, "-c", work);
  const row = `#sessions .item[data-id$=":${pane}"]`;
  await page.waitForSelector(row, { timeout: 8000 });
  await page.click(row);                                        // once: a second press would hide one the page lost
  const on = await until(() => page.evaluate((s) => !!document.querySelector(`${s}.on`), row), 5000);
  check(`real ${name}: the page shows the pane its row was pressed for`, on, on ? pane : `pressed ${pane}, shown ${await shownPane(page, { tmux, work })}: what follows is judged on another pane`);
  await page.waitForTimeout(500);                               // its size settles
  tmux("send-keys", "-t", pane, cmd, "Enter");
  return pane;
}
const close = (tmux, pane) => tmux("kill-pane", "-t", pane);

async function vim(page, { tmux, work }) {
  const file = path.join(work, "real-vim.txt");
  fs.writeFileSync(file, "first line in vim\n");
  const pane = await open(page, tmux, work, "vim", `vim -u NONE -N -n ${file}`);
  const up = await waitText(page, "first line in vim");
  check("real vim: its full-screen grid is on the page", up && tmux("display", "-p", "-t", pane, "#{alternate_on}") === "1", (await text(page)).slice(0, 80));
  check("AC-05 live: the header marks vim's full screen, with no agent's !", await until(() => marked(page)) && !(await why(page)));
  check("AC-208 live: no window for vim on the alternate screen", await noNotice(page));
  // AC-100: the row's menu shows what terminumd and tmux see of the pane, here vim's; its Copy copies it
  await page.evaluate(() => { window.copied = []; navigator.clipboard.writeText = async (t) => { window.copied.push(t); }; });
  await page.click(`#sessions .item[data-id$=":${pane}"]`, { button: "right" });
  await page.click('[data-action="diag"]').catch(() => {});
  const shownDiag = await page.waitForFunction(() => document.getElementById("lastlines").open
    && document.getElementById("lastlinestext").textContent.startsWith("terminum diagnostics"), null, { timeout: 5000 }).then(() => true, () => false);
  const diag = shownDiag ? await page.textContent("#lastlinestext") : "";
  const meta = shownDiag ? await page.textContent("#lastlinesmeta") : "";
  if (shownDiag) await page.click("#lastlinescopy");
  const copied = await until(() => page.evaluate((d) => window.copied.includes(d), diag), 3000);
  const home = process.env.HOME ?? "";
  check("AC-100 live: Diagnostics… shows the pane's state as tmux has it (vim, the alternate screen, the folder with ~), its Copy copies it",
    /^  alternate_on: 1$/m.test(diag) && /^  pane_current_command: vim$/m.test(diag) && /^build: /m.test(diag) && /^  pane_current_path: \S/m.test(diag)
      && (!home || !diag.includes(home)) && meta.includes("folder, host and title") && copied,
    diag.split("\n").filter((l) => /alternate_on|pane_current_command|pane_current_path|build/.test(l)).join(" | ") + ` copied ${copied}`);
  await page.keyboard.press("Escape").catch(() => {});
  await page.focus("#kbd");                                     // the window took the keys: back to the terminal
  await page.keyboard.type("Oadded on the page");
  await page.keyboard.press("Escape");
  await page.keyboard.type(":wq");
  await page.keyboard.press("Enter");
  const saved = await until(() => fs.readFileSync(file, "utf8").startsWith("added on the page\nfirst line in vim"));
  check("real vim: keys typed on the page edit and save the file", saved, JSON.stringify(fs.readFileSync(file, "utf8")));
  check("real vim: :wq gives the shell back", await until(() => SHELLS.test(tmux("display", "-p", "-t", pane, "#{pane_current_command}"))));
  check("AC-05 live: the mark goes with vim", await until(async () => !(await marked(page))));
  close(tmux, pane);
}

async function mc(page, { tmux, work }) {
  const pane = await open(page, tmux, work, "mc", "mc -u -d");
  const up = await until(async () => /Left|File|Command/.test(await text(page)) && tmux("display", "-p", "-t", pane, "#{alternate_on}") === "1", 15000);
  check("real mc: its panels are on the page", up, (await text(page)).slice(0, 80));
  await page.keyboard.press("F10");
  const gone = await until(() => SHELLS.test(tmux("display", "-p", "-t", pane, "#{pane_current_command}")));
  check("real mc: F10 on the page quits it", gone, tmux("display", "-p", "-t", pane, "#{pane_current_command}"));
  close(tmux, pane);
}

const PASTE = "alpha one\nbeta two\ngamma three";

/** Claude Code in its `tui` mode in a new window (after the shell's `before`), its config and working folder this call's: {pane, dir, stubLog}. */
async function claude(page, { tmux, work }, tui, before = "") {
  const own = fs.realpathSync(fs.mkdtempSync(path.join(work, "cc-"))), dir = path.join(own, "dir"), config = path.join(own, "config");
  fs.mkdirSync(dir);
  fs.mkdirSync(config);
  fs.writeFileSync(path.join(config, ".claude.json"), JSON.stringify({ hasCompletedOnboarding: true, projects: { [dir]: { hasTrustDialogAccepted: true } } }));
  const stub = fs.mkdtempSync(path.join(work, "pb-")), stubLog = path.join(stub, "copied.txt");
  // the user's clipboard is never written: pbcopy is a stub that keeps what it was given; on Linux Claude Code
  // copies with xclip once it sees a display (no display: its own addon), the clipboard then the primary selection,
  // and with neither when it takes itself for a remote session (SSH_CONNECTION: a check run over ssh)
  fs.writeFileSync(path.join(stub, "pbcopy"), `#!/bin/sh\ncat >> '${stubLog}'\n`, { mode: 0o755 });
  fs.writeFileSync(path.join(stub, "xclip"), `#!/bin/sh\ncase " $* " in *" -o "*) ;; *" clipboard "*) cat >> '${stubLog}' ;; *) cat > /dev/null ;; esac\n`, { mode: 0o755 });
  const display = process.platform === "linux" ? "DISPLAY=:tm-test " : "";
  const env = `PATH='${stub}':"$PATH" ${display}EDITOR='vim -u NONE -N' CLAUDE_CONFIG_DIR='${config}' ANTHROPIC_AUTH_TOKEN=no-model-call ANTHROPIC_BASE_URL=http://127.0.0.1:9 DISABLE_AUTOUPDATER=1 CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1`;
  // a check run from a Claude Code agent Dispatcher started inherits its CLAUDE_CODE_NO_FLICKER=0 (AC-156),
  // which overrides the tui setting: without it, Claude Code takes the TUI the check names
  const pane = await open(page, tmux, dir, `claude-${tui}`, `${before}env -u CLAUDE_CODE_NO_FLICKER -u WAYLAND_DISPLAY -u SSH_CONNECTION ${env} claude --safe-mode --tools '' --settings '{"tui":"${tui}"}'`);
  const ready = await until(async () => {
    const t = tmux("capture-pane", "-p", "-t", pane);
    return t.includes("Safe mode") && /^❯/m.test(t);
  }, 30000);
  return { pane, dir, stubLog, ready };
}

/** `command` run by Claude Code's shell mode (no model call), as typed and sent. */
async function bang(tmux, pane, command) {
  tmux("send-keys", "-t", pane, "-l", `!${command}`);
  await new Promise((r) => setTimeout(r, 300));
  tmux("send-keys", "-t", pane, "Enter");
}

/** Ctrl-C twice: Claude Code ends; the shell is back. */
async function quit(tmux, pane) {
  for (let i = 0; i < 3 && !SHELLS.test(tmux("display", "-p", "-t", pane, "#{pane_current_command}")); i++) {
    tmux("send-keys", "-t", pane, "C-c"); await new Promise((r) => setTimeout(r, 400));
    tmux("send-keys", "-t", pane, "C-c"); await until(() => SHELLS.test(tmux("display", "-p", "-t", pane, "#{pane_current_command}")), 3000);
  }
  return SHELLS.test(tmux("display", "-p", "-t", pane, "#{pane_current_command}"));
}

/** A teammate's split under real Claude Code, as it makes its first: 70% of the leader's window (AC-13):
 *  its pane is zoomed and it lays its input box out across the whole window; the box still takes keys. */
async function teammate(tmux, pane, tui) {
  const mate = tmux("split-window", "-d", "-t", pane, "-h", "-l", "70%", "-P", "-F", "#{pane_id}");
  const say = () => tmux("display", "-p", "-t", pane, "#{window_zoomed_flag} #{pane_active} #{pane_width} #{window_width}");
  check(`AC-13 real claude (${tui}): a teammate's split: its pane is zoomed to the window`, await until(() => fills(tmux, pane), 5000), say());
  const rule = () => Math.max(0, ...tmux("capture-pane", "-p", "-t", pane).split("\n").map((l) => (l.match(/─+/) ?? [""])[0].length));
  const across = await until(() => rule() >= Number(say().split(" ")[3]) - 2, 5000);
  check(`AC-13 real claude (${tui}): its input box runs across the window`, across, `${rule()}: ${say()}`);
  tmux("send-keys", "-t", pane, "-l", "zoomkeys");
  const keys = await until(() => tmux("capture-pane", "-p", "-t", pane).includes("zoomkeys"), 5000);
  check(`AC-13 real claude (${tui}): zoomed, it takes keys`, keys);
  tmux("send-keys", "-t", pane, "C-u");
  tmux("kill-pane", "-t", mate);
}

/** AC-13: Claude Code on the normal screen prints its transcript again on each new size, into a
 *  history tmux has re-wrapped. A page that only looks (its view narrower, the pane opened again)
 *  leaves the window as it is and re-flows the pane, so the history holds each output once; a key
 *  typed on the page gives the window the page's grid. */
async function looking(page, tmux, pane, dir) {
  fs.writeFileSync(path.join(dir, "tall.txt"), Array.from({ length: 90 }, (_, i) => `tall line ${i + 1} of the answer`).join("\n") + "\n");
  tmux("send-keys", "-t", pane, "Escape");                      // no model answers here: the retry ends, so "!" runs at once
  await new Promise((r) => setTimeout(r, 800));
  await bang(tmux, pane, "cat tall.txt");
  const size = () => tmux("display", "-p", "-t", pane, "#{window_width}x#{window_height}");
  const history = () => tmux("capture-pane", "-p", "-J", "-S", "-", "-E", "-", "-t", pane).split("\n");
  // the answer's lines in the history and on the screen: [how many, how many of them differ]
  const answer = () => { const got = history().flatMap((l) => l.match(/tall line \d+ of the answer/g) ?? []); return [got.length, new Set(got).size]; };
  const tall = await until(() => Number(tmux("display", "-p", "-t", pane, "#{history_size}")) > 0 && history().some((l) => l.includes("tall line 90 of")), 10000);
  const before = size(), wide = page.viewportSize();
  await page.setViewportSize({ width: 1000, height: 640 });      // a narrower, lower view, nothing typed
  await page.waitForTimeout(2500);                               // the view settles (300 ms); a resize would wait a second at most
  const other = await page.evaluate(() => document.querySelector("#sessions .item:not(.on)")?.dataset.id);
  if (other) {                                                   // and the pane opened again, as a phone's page opens it
    await page.click(`#sessions .item[data-id="${other}"]`);
    await page.waitForSelector(`#sessions .item.on[data-id="${other}"]`, { timeout: 3000 }).catch(() => {});
    await page.click(`#sessions .item[data-id$=":${pane}"]`);
    await page.waitForTimeout(1500);                             // an opening's resize would be there
  }
  const reflowed = await page.evaluate(() => document.getElementById("term").classList.contains("reflow"));
  const now = size(), [lines, differ] = answer();
  check("AC-13 real claude (default): a page that only looks (a narrower view, the pane opened again) leaves its window as it is and re-flows the pane",
    tall && !!other && now === before && reflowed, JSON.stringify({ tall, before, now, reflowed, other: !!other }));
  check("AC-13 real claude (default): its history holds each of the answer's 90 lines once", lines === 90 && differ === 90,
    `${lines} lines, ${differ} of them differ; ${tmux("display", "-p", "-t", pane, "#{history_size}")} rows of history`);
  await page.focus("#kbd");
  await page.keyboard.type("x");
  const typed = await until(() => size() !== before, 5000);
  check("AC-13 real claude (default): a key typed on the page gives the window the page's grid", typed, `${before} -> ${size()}`);
  await page.keyboard.press("Backspace");
  await page.setViewportSize(wide);
  await page.waitForTimeout(400);                                // the view settles; the window stays until a key
}

/** `t` pasted with ⌘V into the page's keyboard field. */
const pasteText = (page, t) => page.evaluate((t) => {
  const dt = new DataTransfer(); dt.setData("text/plain", t);
  document.getElementById("kbd").dispatchEvent(new ClipboardEvent("paste", { clipboardData: dt, bubbles: true, cancelable: true }));
}, t);

/** A paste of three lines from the page: all in Claude Code's input, none sent. */
async function pasted(page, tmux, pane, tui) {
  await pasteText(page, PASTE);
  const inBox = () => {
    const t = tmux("capture-pane", "-p", "-t", pane);
    return /^\s*❯\s+alpha one/m.test(t) && t.includes("beta two") && t.includes("gamma three") && t.split("alpha one").length === 2;   // ❯ and a no-break space
  };
  const landed = await until(inBox, 6000);
  await new Promise((r) => setTimeout(r, 1500));   // a line sent would leave the input and draw an answer
  const t = tmux("capture-pane", "-p", "-t", pane);
  check(`real claude (${tui}): a pasted multi-line text lands in its input as one paste, nothing sent`,
    landed && inBox(), t.split("\n").filter((l) => l.trim()).slice(-9).join(" | "));
  tmux("send-keys", "-t", pane, "C-c");   // the input emptied, Claude Code still up
  await new Promise((r) => setTimeout(r, 400));
  // a longer one Claude Code folds is unfolded: its text is seen, once, nothing sent (AC-03)
  const LONG = Array.from({ length: 7 }, (_, i) => `folded line ${i + 1}`).join("\n");
  await pasteText(page, LONG);
  const unfolded = () => { const t = tmux("capture-pane", "-p", "-t", pane); return t.includes("folded line 1") && t.includes("folded line 7") && !t.includes("[Pasted text") && t.split("folded line 7").length === 2; };
  const seen = await until(unfolded, 6000);
  await new Promise((r) => setTimeout(r, 1000));
  check(`AC-03 real claude (${tui}): a paste it folds is unfolded, its text in the input once, nothing sent`, seen && unfolded(), tmux("capture-pane", "-p", "-t", pane).split("\n").filter((l) => l.trim()).slice(-11).join(" | "));
  tmux("send-keys", "-t", pane, "C-c");
  await new Promise((r) => setTimeout(r, 400));
  // one taller than the pane: on the normal screen it stays folded (its box would break the redraw,
  // its top out of the cursor's reach); full screen, Claude Code scrolls its box: unfolded
  const TALL = Array.from({ length: 3 * Number(tmux("display", "-p", "-t", pane, "#{pane_height}")) }, (_, i) => `tall line ${i + 1}`).join("\n");
  await pasteText(page, TALL);
  const shown = () => tmux("capture-pane", "-p", "-t", pane), full = tui === "fullscreen";
  const tall = full ? () => shown().includes("tall line") && !shown().includes("[Pasted text")
    : () => /❯\s+\[Pasted text #\d+ \+\d+ lines\]/.test(shown()) && !shown().includes("tall line");
  const tallSeen = await until(tall, 6000);
  await new Promise((r) => setTimeout(r, 1500));   // an unfold comes within 0.8 s
  check(`AC-03 real claude (${tui}): a paste taller than the pane is ${full ? "unfolded" : "left folded"}`, tallSeen && tall(), shown().split("\n").filter((l) => l.trim()).slice(-6).join(" | "));
  tmux("send-keys", "-t", pane, "C-c");
  await new Promise((r) => setTimeout(r, 400));
}

/** Where `words` stand on the page's row that holds them: {x, x2, y}, or null. */
const rowOf = (page, words) => page.evaluate((w) => {
  const l = [...document.querySelectorAll("#screen .ln")].find((e) => e.textContent.includes(w));
  if (!l) return null;
  // the row's text nodes in order (a row is runs of styled spans): the words' first and last character
  const walk = document.createTreeWalker(l, NodeFilter.SHOW_TEXT), nodes = [];
  for (let n; (n = walk.nextNode());) nodes.push(n);
  const all = nodes.map((n) => n.data).join(""), from = all.indexOf(w), to = from + w.length;
  const at = (i) => { for (const n of nodes) { if (i <= n.data.length) return [n, i]; i -= n.data.length; } return null; };
  const r = document.createRange();
  r.setStart(...at(from)); r.setEnd(...at(to));
  const rects = [...r.getClientRects()];
  return { x: rects[0].left + 1, x2: rects.at(-1).right - 1, y: rects[0].top + rects[0].height / 2 };
}, words);

/** AC-40 on Claude Code's own input: lines ended by the user, a blank one among them, and a paragraph
 *  that wraps, selected as a person does, then Backspace: exactly the selected text goes. Claude Code
 *  as it comes: it hides the terminal's cursor, and the page still knows its input box (AC-52). */
async function selectionCut(page, ctx) {
  const { pane, ready } = await claude(page, ctx, "default");
  const { tmux } = ctx;
  check("AC-52 real claude: it hides the terminal's cursor, the page draws it in its input box",
    ready && tmux("display", "-p", "-t", pane, "#{cursor_flag}") === "0" && await until(() => page.evaluate(() => !!document.querySelector("#screen .inbox .cur")), 5000), tmux("display", "-p", "-t", pane, "#{cursor_flag}"));
  const LONG = "Еще один важный момент: при создании worktree папка project_memory должна быть симлинком на основную рабочую папку проекта, чтобы у всех копий были одинаковые актуальные версии и если они вносили изменения, чтобы они появлялись у всех. Подумай, как обеспечить";
  const shot = () => tmux("capture-pane", "-p", "-t", pane);
  check("AC-40 real claude: its row knows the agent as soon as a frame shows it", await knowsClaude(page, 2000));
  // the paragraph's rows on the page: its first and last character, each row's height
  const box = () => page.evaluate(() => {
    const rows = [...document.querySelectorAll("#screen .ln")], first = rows.find((l) => l.textContent.includes("Еще один")), last = rows.find((l) => l.textContent.includes("обеспечить"));
    if (!first || !last) return null;
    const at = (l, word) => { const n = document.createTreeWalker(l, NodeFilter.SHOW_TEXT); for (let t = n.nextNode(); t; t = n.nextNode()) { const i = t.data.indexOf(word); if (i >= 0) { const r = document.createRange(); r.setStart(t, i); r.setEnd(t, i + word.length); return r.getBoundingClientRect(); } } return null; };
    const a = at(first, "Еще"), b = at(last, "обеспечить"), f = first.getBoundingClientRect();
    return { rowLeft: f.left + 1, x: a.left + 1, y: a.top + a.height / 2, end: b.right - 1, y2: b.top + b.height / 2, h: b.height, right: last.getBoundingClientRect().right - 4 };
  });
  const ways = { "from its first character to its last": (r) => [r.x, r.y, r.end, r.y2], "from the row's left, past the last row's end": (r) => [r.rowLeft, r.y, r.right, r.y2],
    "down to the rule under the input": (r) => [r.x, r.y, r.end, r.y2 + r.h], "from its end, backwards": (r) => [r.right, r.y2, r.x, r.y], "a triple click on its last row": null };
  for (const [how, points] of Object.entries(ways)) {
    for (const l of ["> Quote #0032", ">  a quoted line", "", "Where are these rules?", "", "=====", ""]) {
      if (l) tmux("send-keys", "-t", pane, "-l", l);
      tmux("send-keys", "-t", pane, "C-j");
    }
    tmux("send-keys", "-t", pane, "-l", LONG);
    await until(() => shot().includes("обеспечить"), 6000);
    await waitText(page, "обеспечить");
    await page.waitForTimeout(400);
    const r = await box();
    if (r && points) { const [x1, y1, x2, y2] = points(r); await page.mouse.move(x1, y1); await page.mouse.down(); await page.mouse.move(x2, y2, { steps: 6 }); await page.mouse.up(); }
    else if (r) await page.mouse.click(r.end - 20, r.y2, { clickCount: 3 });
    const sel = await page.evaluate(() => String(getSelection()).length);
    await page.keyboard.press("Backspace");
    const triple = how.startsWith("a triple");   // its last row alone
    const gone = await until(() => !shot().includes(triple ? "обеспечить" : "Еще один"), 4000), left = shot();
    const partOnly = triple && left.includes("Еще один");
    check(`AC-40 real claude: a typed paragraph selected ${how}, Backspace deletes it, the lines above stay`,
      !!r && sel > 0 && gone && left.includes("=====") && left.includes("> Quote #0032") && (partOnly || !left.includes("Еще один")), JSON.stringify({ sel, gone, rows: left.split("\n").filter((l) => l.trim()).slice(-12) }));
    await page.evaluate(() => getSelection().removeAllRanges());   // a selection left would hold the screen
    tmux("send-keys", "-t", pane, "C-c");   // the input emptied
    await until(() => !shot().includes("Quote #0032"), 3000);
    await page.waitForTimeout(500);
  }
  check("AC-40 real claude: Ctrl-C twice ends it", await quit(tmux, pane));
  close(tmux, pane);
}

/** The page's row of the shown pane names Claude Code within ms. */
const knowsClaude = (page, ms) => until(() => page.evaluate(() => /Claude Code/.test(document.querySelector("#sessions .item.on")?.textContent ?? "")), ms);

/** Page Up and Page Down in Claude Code's classic TUI page the page's history (AC-03). */
async function paged(page, tmux, pane) {
  const known = await knowsClaude(page, 10000);
  const filled = await page.waitForFunction(() => { const t = document.getElementById("term"); return t.scrollHeight - t.clientHeight > 1000; }, null, { timeout: 10000 }).then(() => true, () => false);
  check("real claude (default): the filler's lines before it are history to page", filled);
  if (!filled) return;
  await page.evaluate(() => { document.getElementById("kbd").focus(); const t = document.getElementById("term"); t.scrollTop = t.scrollHeight; });
  await page.waitForTimeout(300);
  const top = () => page.evaluate(() => document.getElementById("term").scrollTop);
  const end = await top(), screen = tmux("capture-pane", "-p", "-t", pane);
  await page.keyboard.press("PageUp"); await until(async () => (await top()) < end, 3000);
  const up = await top();
  await page.keyboard.press("PageDown"); await until(async () => (await top()) > up, 3000);
  const down = await top();
  await page.waitForTimeout(300);   // a key the pane got would have redrawn it by now
  const same = tmux("capture-pane", "-p", "-t", pane) === screen;
  check("real claude (default): Page Up pages the page's history up and Page Down back, Claude Code gets neither",
    known && up < end - 100 && down > up + 100 && same, JSON.stringify({ known, end, up, down, same }));
}

async function claudeDefault(page, ctx) {
  const { pane, dir, ready } = await claude(page, ctx, "default", "seq -f 'filler %g' 1 300; ");   // a history to page
  const { tmux } = ctx;
  check("real claude (default): it runs on the normal screen with no mouse",
    ready && tmux("display", "-p", "-t", pane, "#{alternate_on}#{mouse_any_flag}") === "00", tmux("capture-pane", "-p", "-t", pane).slice(-200));
  if (!ready) return quit(tmux, pane).then(() => close(tmux, pane));
  check("AC-05 live: no full-screen mark for Claude Code's default TUI", !(await marked(page)));
  await paged(page, tmux, pane);   // before the C-l below, which clears the history
  check("AC-208 live: no window for Claude Code in its default TUI", await noNotice(page));
  // AC-31 a table in Claude Code's own output, by its shell mode (no model call): a widget, its head whole, no frame of its rows
  fs.writeFileSync(path.join(dir, "claude-table.txt"), ["┌───┬────────┐", "│ # │ Server │", "│   │ name   │", "├───┼────────┤", "│ 1 │ alpha  │", "└───┴────────┘", "between them",
    "│ gamma │ a first │", "│       │ part    │", "├───────┼─────────┤", "│ delta │ two     │", "└───────┴─────────┘"].join("\n") + "\n");
  await page.evaluate(watch);
  await bang(tmux, pane, "cat claude-table.txt");
  const inClaude = await until(() => page.evaluate(() => [...document.querySelectorAll("#term .ln.wg-host")].some((h) => h.shadowRoot?.querySelector("table"))), 10000);
  await new Promise((r) => setTimeout(r, 300));
  const claudeTable = await page.evaluate(() => [...document.querySelectorAll("#term .ln.wg-host")].map((h) => h.shadowRoot?.querySelector("table")).filter(Boolean).map((t) => [...t.querySelectorAll("th")].map((c) => c.textContent).join()));
  const claudeSeen = await page.evaluate(() => window.steady());
  check("AC-31 live: a table in Claude Code's output is a widget with its whole head, no frame of its rows", inClaude && claudeTable.includes("#,Server name") && !claudeSeen.raw, JSON.stringify({ claudeTable, ...claudeSeen, screen: inClaude ? "" : tmux("capture-pane", "-p", "-t", pane).slice(-300) }));
  // and one that lost its top, in the same output (a second "!" would wait in its queue: no model answers here)
  const cutCells = () => page.evaluate(() => [...document.querySelectorAll("#term .ln.wg-host")].map((h) => h.shadowRoot?.querySelector("tbody td")?.textContent));
  const cutThere = await until(async () => (await cutCells()).includes("gamma"), 3000);
  check("AC-31 live: a table that lost its top in Claude Code's output is a widget of its rows", cutThere, JSON.stringify({ cells: await cutCells(), pane: tmux("capture-pane", "-p", "-t", pane).split("\n").filter((l) => l.trim()).slice(-14) }));
  tmux("send-keys", "-t", pane, "C-l");
  await pasted(page, tmux, pane, "default");
  // the page selects and copies itself (⌘C: the copy event the page fills): the row's words as shown
  await waitText(page, "Safe mode");
  const at = await rowOf(page, "Safe mode: all customizations");
  if (at) { await page.mouse.move(at.x, at.y); await page.mouse.down(); await page.mouse.move(at.x2, at.y, { steps: 5 }); await page.mouse.up(); }
  const got = await page.evaluate(() => {
    let text = null;
    const spy = (e) => { text = e.clipboardData.getData("text/plain"); };
    window.addEventListener("copy", spy);                      // after the page's own handler (document)
    document.execCommand("copy");
    window.removeEventListener("copy", spy);
    return text;
  });
  check("real claude (default): the page's own selection copies the row's words as shown",
    got === "Safe mode: all customizations", JSON.stringify({ at, got, sel: await page.evaluate(() => String(getSelection())) }));
  await page.evaluate(() => getSelection().removeAllRanges());
  await looking(page, tmux, pane, dir);
  await touchTypes(page, tmux, pane, ctx.signIn);
  await teammate(tmux, pane, "default");
  check("real claude (default): Ctrl-C twice ends it", await quit(tmux, pane));
  close(tmux, pane);
}

async function claudeFullscreen(page, ctx) {
  const { pane, stubLog, ready } = await claude(page, ctx, "fullscreen");
  const { tmux } = ctx;
  check("real claude (fullscreen): it runs on the alternate screen with the mouse",
    ready && tmux("display", "-p", "-t", pane, "#{alternate_on}#{mouse_any_flag}") === "11", tmux("capture-pane", "-p", "-t", pane).slice(-200));
  if (!ready) return quit(tmux, pane).then(() => close(tmux, pane));
  check("AC-05 live: the header marks Claude Code's fullscreen TUI, an orange ! beside the mark", await until(() => marked(page)) && await until(() => why(page)));
  const said = await until(async () => (await notice(page)) === "Claude Code runs full screen", 10000);
  const mark = tmux("show-options", "-pv", "-t", pane, "@tm-noticed");
  await closeNotice(page);
  check("AC-208 live: Claude Code's fullscreen TUI gets its window once its page shows it, the run kept in the pane's @tm-noticed",
    said && /^\d+ fullScreen$/.test(mark), JSON.stringify({ said, mark }));
  const row = `#sessions .item[data-id$=":${pane}"]`;
  await page.evaluate((r) => [...document.querySelectorAll("#sessions .item")].find((i) => !i.matches(r))?.click(), row);
  await page.waitForTimeout(800);
  await page.click(row);
  check("AC-208 live: back on the same run's pane, no window again", await noNotice(page));
  // its Ctrl+G editor, a program in its pane that tmux still names Claude Code: the terminal's cursor shows, no !
  tmux("send-keys", "-t", pane, "C-g");
  const editing = await until(() => tmux("display", "-p", "-t", pane, "#{cursor_flag}") === "1", 10000) && await until(async () => !(await why(page)));
  tmux("send-keys", "-t", pane, "Escape", ":q!", "Enter");
  check("AC-05 live: no ! over Claude Code's Ctrl+G editor (vim), the ! again back in Claude Code", editing && await until(() => why(page)));
  await pasted(page, tmux, pane, "fullscreen");
  // Claude Code selects on the mouse the page passes on, and copies on the release
  await waitText(page, "Safe mode");
  const at = await rowOf(page, "Safe mode");
  if (at) { await page.mouse.move(at.x, at.y); await page.mouse.down(); await page.mouse.move(at.x2, at.y, { steps: 5 }); await page.mouse.up(); }
  const copied = await until(() => fs.existsSync(stubLog) && fs.readFileSync(stubLog, "utf8").length > 0, 5000) ? fs.readFileSync(stubLog, "utf8") : "";
  const shown = await page.waitForSelector("#markadd:not([hidden])", { timeout: 4000 }).then(() => true, () => false);
  check("real claude (fullscreen): its own copy of the selection (OSC 52, plain and in tmux's passthrough) shows Copy, [+] and Ask",
    shown && copied.includes("Safe mode") && !(await page.evaluate(() => String(getSelection()))), JSON.stringify({ copied, shown }));
  if (shown) {
    await page.click("#markadd"); await page.waitForTimeout(300);
    const quote = await page.evaluate(() => document.getElementById("markbox").open && document.getElementById("markbox").textContent);
    const times = typeof quote === "string" ? quote.split(copied.trim()).length - 1 : 0;
    check("real claude (fullscreen): [+] holds Claude Code's text once (its two OSC 52 writes are one copy)",
      !!copied.trim() && times === 1, String(quote).replace(/\s+/g, " ").slice(0, 120));
    await page.keyboard.press("Escape"); await page.waitForTimeout(200);
  }
  await teammate(tmux, pane, "fullscreen");
  check("real claude (fullscreen): Ctrl-C twice ends it", await quit(tmux, pane));
  close(tmux, pane);
  fs.rmSync(path.dirname(stubLog), { recursive: true, force: true });
}

/** Codex in its own process (`--no-daemon`), its home this call's (no login, no model call; the user's shared server untouched):
 *  on the alternate screen its window says so, inline nothing (AC-208). */
async function codexScreens(page, { tmux, work }) {
  const home = fs.realpathSync(fs.mkdtempSync(path.join(work, "cx-")));
  for (const [how, words, title] of [["on the alternate screen", "", "Codex runs full screen"], ["inline", " --no-alt-screen", ""]]) {
    const pane = await open(page, tmux, home, `codex${words ? "-inline" : ""}`,
      `CODEX_HOME='${home}' codex --no-daemon${words} -c check_for_update_on_startup=false`);
    const runs = await until(() => tmux("display", "-p", "-t", pane, "#{pane_current_command}") === "codex", 10000);
    const alt = () => tmux("display", "-p", "-t", pane, "#{alternate_on}");
    const got = title ? await until(async () => (await notice(page)) === title, 15000) : await noNotice(page, 8000);
    // the window starts it again as this run was started: its own options, the fix's added (AC-208)
    const again = await page.evaluate(() => [...document.querySelectorAll("#noticebox .noticecmd code")].map((c) => c.textContent));
    if (title) check("AC-208 live: real Codex's window starts it again with its own options and the fix's",
      again[0] === "codex --no-daemon -c check_for_update_on_startup=false -c tui.alternate_screen=never", JSON.stringify(again));
    check(`AC-208 live: real Codex (--no-daemon) ${how}: ${title ? "its window says so" : "no window"}`, runs && got && alt() === (title ? "1" : "0"),
      JSON.stringify({ runs, alt: alt(), shown: await notice(page), screen: tmux("capture-pane", "-p", "-t", pane).split("\n").filter((l) => l.trim()).slice(0, 4) }));
    await closeNotice(page);
    check(`real Codex (--no-daemon) ${how}: Ctrl-C ends it`, await quit(tmux, pane));
    close(tmux, pane);
  }
  fs.rmSync(home, { recursive: true, force: true });
}

export async function livePrograms(page, ctx) {
  const back = await page.evaluate(() => document.querySelector("#sessions .item.on")?.dataset.id);
  if (found("vim")) await vim(page, ctx); else skip("vim", "not on PATH");
  if (found("mc")) await mc(page, ctx); else skip("mc", "not on PATH");
  if (process.env.TM_TEST_NO_CLAUDE === "1") skip("claude", "TM_TEST_NO_CLAUDE=1");
  else if (!found("claude")) skip("claude", "not on PATH");
  else {
    await claudeDefault(page, ctx);
    await selectionCut(page, ctx);
    await claudeFullscreen(page, ctx);
  }
  if (process.env.TM_TEST_NO_CODEX === "1") skip("codex", "TM_TEST_NO_CODEX=1");
  else if (!found("codex")) skip("codex", "not on PATH");
  else await codexScreens(page, ctx);
  if (back) await page.click(`#sessions .item[data-id="${back}"]`).catch(() => {});
}
