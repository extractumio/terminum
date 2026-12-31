// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// AC-02 against a real private terminumd (e2e_live.mjs): a coding agent's redraw that reaches tmux
// in two parts (Claude Code's cursor up to its spinner row, the row, the cursor back; measured on
// Claude Code: the cursor hidden mid-redraw now and then) is never a frame: the input box stays
// one block in one place and the cursor in it, frame after frame.
//   node web/test/e2e_live.mjs [chromium|webkit] redraw: these checks alone
import fs from "node:fs";
import path from "node:path";
import { check, until } from "./check.mjs";

/** What a sample needs to say anything: so many frames of so many redraws, over `ms` at least. A browser short of processor
 *  paints few (WebKit without a screen: 18 to 73 in 3 s on one busy core, the page's own thread free), so it is looked at
 *  for longer, `limit` at most: a sample not whole by then is red, however many frames it counted. */
const SAMPLE = { ms: 3000, frames: 61, redraws: 21, limit: 30000 };

// every 107 ms (no whole number of a screen's frames: a browser that paints seldom but evenly does not stay in step with it) the
// spinner row rewritten in two writes `gap` ms apart, the cursor on that row between; the row's end comes with the second, so a
// frame caught between them shows a spinner without it
const program = (gap) => `const G = ["·", "✢", "✳", "✶", "✻", "✽"];
let k = 0;
const spin = () => G[k % G.length] + " Beaming… (" + k + "s", rest = " · esc to interrupt)";
// drawn whole at the start and at each new size (the page sizes the window it shows), the cursor in the box
let back;
const draw = () => {
  clearTimeout(back);    // a size between the two writes: drawn whole, the cursor already in the box
  const rule = "─".repeat(process.stdout.columns);
  const lines = ["⏺ Bash(npm test)", "  ⎿  Running…", "", spin() + rest, "", rule, "❯\\u00a0", rule, "  ~/p Opus 5.5 (high) main", "  ⏵⏵ bypass permissions on (shift+tab to cycle)"];
  process.stdout.write("\\x1b[2J\\x1b[H" + lines.join("\\r\\n") + "\\x1b[3A\\r\\x1b[2C");
};
draw();
process.stdout.on("resize", draw);
setInterval(() => {
  k++;
  process.stdout.write("\\x1b[3A\\r\\x1b[2K" + spin());
  back = setTimeout(() => process.stdout.write(rest + "\\x1b[3B\\r\\x1b[2C"), ${gap});
}, 107);`;

export async function liveJitter(page, opts) {
  await redraws(page, opts, 2, 0, "AC-02 a coding agent's redraw that reaches tmux in two parts is never a frame: its input box one block in one place, the cursor in it, for 3 s or more");
  // past terminumd's quiet (SETTLE, stream.rs): every other frame caught between the parts, as a stall of the program does now and then
  await redraws(page, opts, 20, 10, "AC-02 and when its parts come further apart than terminumd waits, frames caught between them: the box and the cursor as they were, for 3 s or more");
}

/** caught: how many of the frames looked at must be ones caught between the two writes. */
async function redraws(page, { tmux, work }, gap, caught, name) {
  const need = { ...SAMPLE, caught }, prog = path.join(work, "standin-claude.js");
  fs.writeFileSync(prog, program(gap));
  // a window named claude (-n: tmux renames it no more): its pane is a coding agent's (titles.rs); its row found by its pane
  const pane = tmux("new-window", "-P", "-F", "#{pane_id}", "-n", "claude", `node ${prog}`);
  try {
    // right after the restart checks (e2e_live.mjs): the page settled first (no status line; a hidden one keeps its old text), then the row shown
    await page.waitForFunction(() => document.getElementById("status").hidden, null, { timeout: 8000 }).catch(() => {});
    // pressed until shown: right after a restart the list draws anew, and a press across a redraw is no click
    await until(async () => {
      await page.click(`#sessions .item[data-id$=":${pane}"]`);
      return page.evaluate((p) => !!document.querySelector("#sessions .item.on")?.dataset.id.endsWith(`:${p}`), pane);
    }, 8000);
    const ready = await page.waitForFunction(() => document.querySelector("#screen .blk.inbox .cur"), null, { timeout: 8000 }).then(() => "", (e) => e.message);
    if (ready) {
      // the precondition failed: what the page showed, to tell a wrong row, a hidden page or a lost link from a redraw bug
      const state = await page.evaluate(() => {
        const on = document.querySelector("#sessions .item.on");
        return { row: on?.dataset.id, title: on?.innerText.split("\n")[0], focus: document.hasFocus(), visibility: document.visibilityState,
          status: document.getElementById("status").hidden ? "" : document.getElementById("status").innerText.trim(), hasbox: document.getElementById("term").classList.contains("hasbox"),
          screen: [...document.querySelectorAll("#screen .ln")].map((l) => l.textContent).filter((t) => t.trim()).slice(0, 6).map((t) => t.slice(0, 40)) };
      });
      state.tmux = tmux("capture-pane", "-p", "-t", pane).split("\n").filter(Boolean).slice(0, 4);
      check("AC-02 the coding agent's input box with the cursor in it is shown (precondition)", false, `${ready} ${JSON.stringify(state)}`);
      return;
    }
    await page.waitForTimeout(500);                          // sized for the view and drawn again
    const got = await page.evaluate((need) => new Promise((done) => {
      const screen = document.getElementById("screen"), seen = { frames: 0, caught: 0, lost: 0, away: 0, redraws: new Set(), boxes: new Set(), tops: new Set() };
      const t0 = performance.now();
      let over = false;
      const end = (whole) => {
        over = true;
        clearTimeout(limit);
        done({ whole, frames: seen.frames, redraws: seen.redraws.size, caught: seen.caught, ms: Math.round(performance.now() - t0), lost: seen.lost, away: seen.away, boxes: seen.boxes.size, tops: [...seen.tops],
          shown: document.querySelector("#sessions .item.on")?.innerText.split("\n")[0], hasbox: document.getElementById("term").classList.contains("hasbox"),
          screen: [...screen.querySelectorAll(".ln")].slice(-6).map((l) => l.textContent.slice(0, 30)) });
      };
      const limit = setTimeout(end, need.limit, false);   // no frame's: a browser that paints none ends too
      const tick = () => {
        if (over) return;
        seen.frames++;
        const spinner = screen.textContent.match(/Beaming… \((\d+)s( · esc)?/);
        if (spinner) { seen.redraws.add(spinner[1]); if (!spinner[2]) seen.caught++; }
        const box = screen.querySelector(".blk.inbox");
        if (!box) seen.lost++;
        else {
          seen.boxes.add(box);
          seen.tops.add(Math.round(box.getBoundingClientRect().top));
          if (!box.querySelector(".cur")) seen.away++;
        }
        const ms = performance.now() - t0;
        if (ms >= need.ms && ms <= need.limit && seen.frames >= need.frames && seen.redraws.size >= need.redraws && seen.caught >= need.caught) end(true);
        else requestAnimationFrame(tick);
      };
      requestAnimationFrame(tick);
    }), need);
    if (got.lost) got.tmux = { pane, screen: tmux("capture-pane", "-p", "-t", pane).split("\n").filter(Boolean).slice(0, 4), cmd: tmux("display", "-p", "-t", pane, "#{pane_current_command} #{pane_dead}") };
    check(name, got.whole && got.lost === 0 && got.away === 0 && got.boxes === 1 && got.tops.length === 1,
      (got.whole ? "" : `too little to judge in ${need.limit / 1000} s: wanted ${need.frames} frames or more, of ${need.redraws} redraws or more, ${caught} or more caught between the writes: `) + JSON.stringify(got));
  } finally {
    tmux("kill-window", "-t", pane);
    fs.rmSync(prog, { force: true });
  }
}
