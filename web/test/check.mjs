// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// The web page's browser checks share these helpers: a check prints PASS or FAIL with the
// browser and size it ran in (e2e_all.mjs sets them), and results counts them per run.

import os from "node:os";

/** How much later than on a quiet machine timers and frames may come: the load per core, 1 to
 *  4, or TM_TEST_SLACK. A check of timing waits and budgets by `slack(ms)`; a quiet machine keeps
 *  them exact, a busy one (another build, another suite) no longer fails them for its load. */
export const SLACK = Number(process.env.TM_TEST_SLACK) || Math.min(4, Math.max(1, os.loadavg()[0] / os.cpus().length));
export const slack = (ms) => Math.round(ms * SLACK);
if (SLACK > 1) console.log(`timing slack ×${SLACK.toFixed(1)} (load ${os.loadavg()[0].toFixed(0)} on ${os.cpus().length} cores)`);

export const results = [];
let where = "", suite = "";
/** The browser and size the next checks run in, e.g. "webkit 390×844"; "" for none. */
export const runningIn = (label) => { where = label ? `[${label}] ` : ""; };
/** The named suite (one a run can start alone) the next checks belong to; "" for none. */
export const inSuite = (name) => { suite = name; };
export const check = (name, ok, extra = "") => {
  const line = `${ok ? "PASS" : "FAIL"} ${where}${name}${extra ? " — " + extra : ""}`;
  results.push({ ok: !!ok, where, suite, failure: ok ? undefined : line.replace(/[\r\n]+/g, " ").slice(0, 512) });
  console.log(line);
};
/** Keep the first failures within Verify's last 15 lines / 16 KiB, even after a long run. */
export function liveResult() {
  const failed = results.filter((r) => !r.ok);
  for (const r of failed.slice(0, 6)) console.log(r.failure);
  if (failed.length > 6) console.log(`… ${failed.length - 6} more failed checks`);
  // the full run's retry runs these alone (AC-201): said only when every failure was in one of them
  if (failed.length && failed.every((r) => r.suite)) console.log(`red suites: ${[...new Set(failed.map((r) => r.suite))].join(" ")}`);
  if (!results.length) console.log("FAIL (0 checks ran)");
  else console.log(failed.length ? `FAIL (${failed.length} of ${results.length})` : `PASS (${results.length} checks)`);
  return failed.length || !results.length ? 1 : 0;
}
/** A page's or run's error with its stack, so a failure says where it was thrown. */
export const thrown = (e) => String(e?.stack ?? e);
/** A run that threw, said whole: Playwright's call log says why an action waited, the first frame where. */
export const ranToItsEnd = (e, name = "ran to its end") => {
  const lines = thrown(e).split("\n"), at = lines.findIndex((l) => /^\s+at /.test(l));
  check(name, false, lines.slice(0, at < 0 ? undefined : at + 1).join(" | "));
};
/** WebKit reports a load that failed as the page's error, "Fetch API cannot load … due to access control
 *  checks", though the code caught it (the Panel's reads while terminumd restarts: AC-14, AC-34); said, not counted. */
export const recordLivePageError = (errors, name, e) => {
  const said = thrown(e);
  // the stack's first line: Playwright cuts a message at its first colon, the one in "http:"
  if (/^(Error: )?Fetch API cannot load \S+ due to access control checks\.?$/.test(said.split("\n")[0])) console.log(`NOTE [${name}] WebKit's own report of a failed load: ${said.split("\n")[0]}`);
  else errors.push(said);
};
export const within = async (name, fn, ms = 5000) => {
  const t0 = Date.now();
  try { await fn(ms); check(name, true, `${Date.now() - t0} ms`); } catch (e) { check(name, false, e.message.split("\n")[0]); }
};
/** Whether `ok()` comes true within `ms`, `slack(ms)` on a busy machine. */
export const until = async (ok, ms = 8000) => { for (const end = Date.now() + slack(ms); Date.now() < end; await new Promise((r) => setTimeout(r, 150))) if (await ok()) return true; return false; };
/** `command` typed into the shown pane's shell, and Enter. */
export const runInTerm = async (page, command) => {
  await page.click("#term");
  await page.keyboard.type(command);
  await page.keyboard.press("Enter");
};
/** In the page (page.evaluate's function): the browser's focus and visibility played, then `ev`
    fired where the browser fires it (visibilitychange on the document); a test cannot take the
    window's focus away. */
export function playLook([focused, hidden, ev]) {
  document.hasFocus = () => focused;
  Object.defineProperty(document, "hidden", { get: () => hidden, configurable: true });
  (ev === "visibilitychange" ? document : window).dispatchEvent(new Event(ev));
}
/** The pane the page shows, where the keys go (another pane may be in the same folder: a split, the
 *  other browser's); none shown: the first in folder `work`. */
export const shownPane = async (page, { tmux, work }) => await page.evaluate(() => document.querySelector('#sessions .item[aria-current="true"]')?.dataset.id?.split(":").pop())
    ?? tmux("list-panes", "-a", "-F", "#{pane_id} #{pane_current_path}").split("\n").map((l) => l.split(" ")).find((p) => p[1] === work)?.[0];
/** Nothing to stop: the web checks run against fakes in the browser (no server, no tmux). */
export const cleanup = () => {};
/** playwright-core, ui/'s devDependency (PLAYWRIGHT_CORE may name another copy). */
export const playwright = () => import(process.env.PLAYWRIGHT_CORE ?? new URL("../../ui/node_modules/playwright-core/index.mjs", import.meta.url).href);

/** Whether `pane` is zoomed to the whole of its window (AC-13). */
export function fills(tmux, pane) {
  const [zoomed, active, width, whole] = tmux("display", "-p", "-t", pane, "#{window_zoomed_flag} #{pane_active} #{pane_width} #{window_width}").split(" ");
  return zoomed === "1" && active === "1" && width === whole;
}
/** Whether the element `sel` finds covers the page's window (terminum.md AC-184): its box the window's, and the window's
 *  corners and middle its own (a box clipped by a dialog or under another fails). Answers { covers, rect }. */
export const coversWindow = (page, sel) => page.evaluate((sel) => {
  const box = document.querySelector(sel), r = box?.getBoundingClientRect();
  const at = [[1, 1], [innerWidth - 2, 1], [1, innerHeight - 2], [innerWidth - 2, innerHeight - 2], [innerWidth / 2, innerHeight / 2]];
  const covers = !!r && !r.x && !r.y && Math.abs(r.width - innerWidth) <= 1 && Math.abs(r.height - innerHeight) <= 1
    && at.every(([x, y]) => box.contains(document.elementFromPoint(x, y)));
  return { covers, rect: r && [r.x, r.y, r.width, r.height].map(Math.round), win: [innerWidth, innerHeight] };
}, sel);

/** Marks the Files frame's document and notes every tree it draws that is no folder's rows (AC-51): `window.__kept`
 *  goes with the document when the frame loads anew; `window.__between` holds each tree drawn empty or "reading…". */
export const watchTree = (frame) => frame.evaluate(() => {
  window.__kept = true;
  window.__between = [];
  const rows = document.querySelector("#tree .rows");
  new MutationObserver(() => {
    if (!rows.querySelector(".row[data-p]") || rows.querySelector(".spin")) window.__between.push(rows.textContent || "(empty)");
  }).observe(rows, { childList: true, subtree: true });
});
