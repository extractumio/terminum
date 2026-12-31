// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// The page against a real private terminumd and a real private tmux server (never the
// user's): sign-in with the password, the list following tmux, a pane's screen, typing,
// sizing for the view, a full-screen program as its grid and what it copies, Files docked beside the
// terminal, custom.css, settings and themes changed live, and a terminumd restart.
// Chromium and WebKit, at a wide (1400×900) and a phone (390×844) size. smoke: a landing's (AC-104):
// signing in, the list, a pane drawn, typing and Files, at the wide size only.
//
// The full run's steps: noboards (all but the board's suites) and boards (those alone, the wide size only; board adds
// the phone's board suites and its scale budgets); a red board suite is said by name ("red suites: …") and runs alone by it (AC-201).
//
//   node web/test/e2e_live.mjs [chromium|webkit] [board|boards|noboards|smoke|redraw|incidents|<suite…>]
//     (needs terminumd built: cd terminumd && cargo build; and ui built: cd ui && npm run build)
import { execFileSync, spawn } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { check, inSuite, playwright, ranToItsEnd, recordLivePageError, liveResult, runningIn, shownPane, slack, until, within } from "./check.mjs";
import { openBoardPage } from "./boardkit.mjs";
import { holdFirstNavigations } from "./firstnav.mjs";
import { freePort, liveSocket, shortTmp } from "./testrun.mjs";
import { endOnAbort, NO_SIGNALS, stopChild } from "../../ui/test/process-stop.mjs";
import { liveDrop, livePaste } from "./e2e_livepaste.mjs";
import { liveQuick } from "./e2e_livequick.mjs";
import { ciPrograms } from "./e2e_liveci.mjs";
import { liveSplit, observeWidths } from "./e2e_livesplit.mjs";
import { liveView } from "./e2e_liveview.mjs";
import { liveRequests } from "./e2e_liverequests.mjs";
import { liveFolds } from "./e2e_livefolds.mjs";
import { liveJitter } from "./e2e_livejitter.mjs";
import { liveLinks } from "./e2e_livelinks.mjs";
import { liveLimit } from "./e2e_livelimit.mjs";
import { liveFocus } from "./e2e_livefocus.mjs";
import { liveListPlace, liveRaise } from "./e2e_livelistplace.mjs";
import { liveAgentReply } from "./e2e_liveagentreply.mjs";
import { liveWidgetPng } from "./e2e_livewidgetpng.mjs";
import { liveWidgetSteady } from "./e2e_livewidgetsteady.mjs";
import { liveWidgetGrow } from "./e2e_livewidgetgrow.mjs";
import { liveClip } from "./e2e_liveclip.mjs";
import { livePrograms } from "./e2e_liveprogs.mjs";
import { liveKeys } from "./e2e_livekeys.mjs";
import { livePlans } from "./e2e_liveplans.mjs";
import { layoutKept } from "./e2e_livelayout.mjs";
import { BOARDS, BY_NAME, liveBoardSignin, liveBoardSort, liveBoardPhone, liveBoardScale, liveBoardSessionsPhone, liveBoardAgents, liveIncidents, liveMain, liveBoardBusy, liveBoardTasks, liveBoardIds, liveBoardAttrs, liveDispatcher, liveDispatcherReal, liveBackground, liveArchived, liveWaitingRun, liveHistory, liveHistoryPhone, liveFolded, liveSchedules, liveNoStart, liveQueue, liveAuto, livePrerequisite, liveIconKeys } from "./e2e_liveboards.mjs";
import { liveIntegrationSlots } from "./e2e_liveintegrationslots.mjs";
import { SHORT, INCIDENTS_ALONE, REPLY_ALONE, GROW_ALONE, SORT_ALONE, BOARD_ALONE, TASKS_ALONE, WAITING_ALONE, POOL_ALONE, SMOKE, LINKS_ALONE, HISTORY_ALONE,
  AUTO_ALONE, PREREQUISITE_ALONE, SCHEDULES_ALONE, NOTES_ALONE, ICONS_ALONE, REQUESTS_ALONE, SIGNIN_ALONE, QUEUE_ALONE, INTEGRATION_SLOTS_ALONE, MAIN_ALONE, BACKGROUND_ALONE, ARCHIVED_ALONE, FOLDS_ALONE, FOLDED_ALONE, SPLIT_ALONE, RAISE_ALONE, REDRAW_ALONE, NO_BOARDS, BOARDS_STEP } from "./e2e_livemodes.mjs";
const NAMED = process.argv.slice(2).filter((a) => /^live[A-Z]/.test(a));   // board suites by name, alone: the full run's retry
const unknown = NAMED.filter((n) => !Object.hasOwn(BY_NAME, n));
if (unknown.length) {
  console.error(`unknown suite: ${unknown.join(", ")}\nsuites: ${Object.keys(BY_NAME).join(" ")}`);
  process.exit(2);
}
const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..");
const BIN = process.env.TERMINUMD_BIN ?? path.join(ROOT, "terminumd/target/debug/terminumd");
// this run's: checks in several worktrees at once never meet, and purge() ends only this run's server
const PORT = await freePort(), SOCKET = liveSocket();
const BASE = `http://127.0.0.1:${PORT}`;
const UI_BUILD = fs.readFileSync(path.join(ROOT, "ui/.build-id"), "utf8").trim();
const tmp = fs.mkdtempSync(`${shortTmp()}/tml-`);
const HOME = path.join(tmp, "h"), APP = path.join(tmp, "a"), WORK = fs.realpathSync(fs.mkdtempSync(`${shortTmp()}/tmlw-`));
fs.mkdirSync(HOME);
for (const f of ["alpha.txt", "beta.md"]) fs.writeFileSync(path.join(WORK, f), `${f}\n`);
// macOS's drag pasteboard played by a stub (dragged.rs runs TM_OSASCRIPT): it answers drag.json, else no paths; the user's own drag is never read
const DRAG = path.join(tmp, "drag.json"), OSASCRIPT = path.join(tmp, "osascript");
fs.writeFileSync(OSASCRIPT, `#!/bin/sh\ncat '${DRAG}' 2>/dev/null || echo '[]'\n`, { mode: 0o755 });
const tmux = (...a) => { try { return execFileSync("tmux", ["-L", SOCKET, ...a], { encoding: "utf8", timeout: 5000 }).trim(); } catch { return ""; } };   // a hung server answers nothing, never holds the run
/** The pids of this test's tmux server and terminumd's control clients, noted while they answer:
    a server that hangs does not take kill-server, so it is ended by them (never by a name or pattern). */
const ours = new Set();
const note = () => {
  for (const p of [tmux("display", "-p", "#{pid}"), ...tmux("list-clients", "-F", "#{client_pid}").split("\n")]) if (Number(p) > 0) ours.add(Number(p));
};
const ps = (pid) => { try { return execFileSync("ps", ["-o", "command=", "-p", String(pid)], { encoding: "utf8" }); } catch { return ""; } };
const nap = (ms) => Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, ms);
/** This test's tmux server gone (after terminumd stopped: running, it would start it again); one
    left after kill-server is ended by its noted pid, said aloud, and fails the run if it stays. */
const purge = () => {
  note();
  tmux("kill-server");
  for (const pid of ours) {
    const ourTmux = () => ps(pid).includes(`-L ${SOCKET}`);   // still ours, not a reused pid
    for (let i = 0; i < 20 && ourTmux(); i++) nap(100);
    for (const sig of ["SIGTERM", "SIGKILL"]) {
      if (!ourTmux()) break;
      console.error(`purge: tmux pid ${pid} (-L ${SOCKET}) did not end on kill-server; sending ${sig}`);
      try { process.kill(pid, sig); } catch {}
      for (let i = 0; i < 20 && ourTmux(); i++) nap(100);
    }
    if (ourTmux()) check(`this test's tmux pid ${pid} ended`, false, ps(pid).trim());
  }
  ours.clear();
};

let proc = null;
const onSocket = (method, p, body) => new Promise((resolve, reject) => {
  const req = http.request({ socketPath: path.join(APP, "terminumd.sock"), method, path: p, headers: { "Content-Type": "application/json" } }, (res) => {
    let t = ""; res.on("data", (d) => (t += d)); res.on("end", () => resolve(JSON.parse(t || "null")));
  });
  req.on("error", reject);
  req.end(body === undefined ? undefined : JSON.stringify(body));
});
let ended = false;
async function start(clock = process.env.TM_TEST_CLOCK_SCALE ?? "300") {
  if (ended) throw new Error("the run was ended");   // a signal ended it while a browser ran
  // as the build the Files panel was bundled for: another one makes the panel reload itself (AC-34)
  // AC-102: pane programs (mc included) keep their temporary files inside this run's teardown.
  // a finished session stands 24 s times the slack, a timing budget like the checks' own: a busy machine slows the checks, not this close
  const env = { ...process.env, TMPDIR: tmp, TM_TEST_CLOCK_SCALE: clock, TM_TEST_CLOSE_AFTER: String(slack(7200)), TM_TEST_HOOKS: "1", TM_HOME: HOME, TM_APP_DIR: APP, TM_PORT: String(PORT), TM_TMUX_SOCKET: SOCKET, TM_LOG: process.env.TM_TEST_LOG ?? "warn", TM_BUILD_ID: UI_BUILD, TM_OSASCRIPT: OSASCRIPT };
  Object.assign(env, ciPrograms(tmp));
  delete env.TMUX;
  proc = spawn(BIN, [], { env, stdio: ["ignore", "ignore", "inherit"] });
  for (let i = 0; i < 100; i++) {
    try { await onSocket("GET", "/health"); } catch { await new Promise((r) => setTimeout(r, 100)); continue; }
    for (let j = 0; j < 30 && !tmux("list-clients"); j++) await new Promise((r) => setTimeout(r, 100));   // its control clients attached
    note();
    return;
  }
  throw new Error("terminumd did not start");
}
const stop = () => (proc ? stopChild(proc) : Promise.resolve());   // SIGTERM, then SIGKILL
/** Everything this run started ends, once: from its `finally`, a signal (a timeout, Ctrl-C) or an error outside its `try`. */
const teardown = endOnAbort(async () => {
  ended = true;
  runningIn("");
  try { await stop(); } finally {   // its tmux server ends even when terminumd would not, before the folders go
    purge(); for (const dir of [tmp, WORK]) fs.rmSync(dir, { recursive: true, force: true });
  }
});
// The password, set once as `terminum password` does (a new one would sign every page out).
const PASSWORD = "correct horse battery";
let passwordSet = false;
/** Signs in as a person does: the page's password form. */
const signIn = async (page) => {
  if (!passwordSet) passwordSet = (await onSocket("POST", "/password", { password: PASSWORD }))?.ok === true;
  await page.goto(`${BASE}/`);
  await page.waitForSelector("#login:not([hidden])", { timeout: 10000 });
  await page.fill("#password", PASSWORD);
  await page.press("#password", "Enter");
  // a debug build checks the password at PBKDF2's 600,000 rounds in about a second, longer on a busy Mac
  await page.waitForFunction(() => document.querySelectorAll("#sessions .item").length > 0, null, { timeout: 30000 });
};
const screenText = (page) => page.evaluate(() => document.getElementById("screen").innerText);
async function wide(browser, name) {
  runningIn(`${name} 1400×900`);
  const errors = [];
  let ctx, page, widths;
  /** A page in a context of its own, signed in with the last one's storage, the last one closed: with one
   *  page through the whole run, Linux WebKit's web process reached 1.6 GB under CI's 2 GiB and was killed */
  const renew = async () => {
    const storageState = await ctx?.storageState();
    await ctx?.close();
    ctx = await browser.newContext({ viewport: { width: 1400, height: 900 }, reducedMotion: "reduce", storageState });
    page = await ctx.newPage();
    widths = observeWidths(page);
    page.on("pageerror", (e) => recordLivePageError(errors, name, e));
    if (!storageState) return signIn(page);
    await page.goto(`${BASE}/`);
    await page.waitForFunction(() => document.querySelectorAll("#sessions .item").length > 0, null, { timeout: 30000 });
  };
  const live = { base: BASE, signIn, tmux, work: WORK, bin: BIN, home: HOME, app: APP, stop, start, shots: process.env.TM_TEST_SHOTS };
  /** Each suite on a fresh page, its failures and its page's errors its own: one that throws is said, the next runs;
   *  a page that cannot open (terminumd left down) ends the run in no suite, so the step runs again whole */
  const boards = async (suites = BOARDS) => {   // names of BY_NAME, or suites of their own
    for (const suite of suites) {
      const [name, run] = typeof suite === "string" ? [suite, BY_NAME[suite]] : [suite.name, suite];
      inSuite("");
      const began = performance.now();
      await renew();
      const before = errors.length;
      inSuite(name);
      try { await run(page, live); } catch (e) { ranToItsEnd(e, `${name} ran to its end`); }
      console.log(`Board suite ${name} took ${Math.round(performance.now() - began)} ms including page setup`);
      check(`${name}: no page errors`, errors.length === before, errors.slice(before, before + 3).join(" | "));
    }
    inSuite("");
  };
  if (NAMED.length) { await boards(NAMED); return ctx; }
  if (BOARD_ALONE || NOTES_ALONE || BOARDS_STEP) { await boards(NOTES_ALONE ? ["liveNotes"] : Object.keys(BY_NAME)); return ctx; }
  await renew();
  if (REPLY_ALONE || GROW_ALONE) { await (GROW_ALONE ? liveWidgetGrow : liveAgentReply)(page, live); return ctx; }
  if (INCIDENTS_ALONE) { await liveIncidents(page, live); return ctx; }
  if (INTEGRATION_SLOTS_ALONE) { await boards([liveIntegrationSlots]); return ctx; }
  if (FOLDS_ALONE) { await liveFolds(page, live); return ctx; }
  if (RAISE_ALONE) { await boards([liveRaise]); return ctx; }
  if (FOLDED_ALONE) { await liveFolded(page, live); return ctx; }
  if (BACKGROUND_ALONE) { await boards([liveBackground]); return ctx; }
  if (REDRAW_ALONE) { await boards([liveJitter]); return ctx; }
  if (SIGNIN_ALONE) { await boards([liveBoardBusy, liveBoardSignin, liveBoardTasks]); return ctx; }
  if (REQUESTS_ALONE) { await liveRequests(page, live); return ctx; }
  if (process.env.TM_TEST_REAL_AGENTS) {
    await liveDispatcherReal(page, { base: BASE, tmux, work: process.env.TM_TEST_REAL_DIR ?? WORK, bin: BIN, home: HOME, app: APP });
    return ctx;
  }
  if (SORT_ALONE) {
    await boards([liveBoardSort]);
    return ctx;
  }
  if (PREREQUISITE_ALONE) { await boards([livePrerequisite]); return ctx; }
  if (AUTO_ALONE) {
    await boards([liveAuto, livePrerequisite]);
    return ctx;
  }
  if (WAITING_ALONE || ARCHIVED_ALONE) {
    const suite = ARCHIVED_ALONE ? liveArchived : liveWaitingRun;
    await boards([suite]);
    return ctx;
  }
  if (MAIN_ALONE) {
    await boards([liveMain]);
    return ctx;
  }
  if (POOL_ALONE) {
    await boards([liveBoardAgents, liveBoardBusy, liveDispatcher, liveWaitingRun]);
    return ctx;
  }
  if (HISTORY_ALONE) {
    await boards([liveHistory]);
    return ctx;
  }
  if (ICONS_ALONE) {
    await boards([liveIconKeys]);
    return ctx;
  }
  if (SCHEDULES_ALONE || QUEUE_ALONE) {
    await boards(QUEUE_ALONE ? [liveQueue] : [liveFolded, liveSchedules, liveNoStart, liveQueue]);
    return ctx;
  }
  if (TASKS_ALONE) {
    await boards([liveBoardTasks, liveBoardIds, liveBoardAttrs]);
    return ctx;
  }
  check("AC-09 the page signs in with the password; its address holds no secret", new URL(page.url()).pathname === "/sessions/" && !new URL(page.url()).search);
  check("AC-09 the sign-in is kept in the origin's storage", await page.evaluate(() => /^[0-9a-f]{64}$/.test(localStorage.getItem("tm.session") ?? "")));
  // a page that sent its secret would be refused at once, not leak it unseen (the browser sends Sec-Fetch-Site)
  // (an XMLHttpRequest: signin.js puts the credential on every fetch)
  const bySecret = await page.evaluate(async () => {
    const s = localStorage.getItem("tm.session");
    const r = await new Promise((done) => { const x = new XMLHttpRequest(); x.open("GET", "/fb/api/prefs"); x.setRequestHeader("X-TM-Session", s); x.onloadend = () => done(x.status); x.send(); });
    const ws = await new Promise((done) => { const w = new WebSocket(`ws://${location.host}/ws`, ["tm", s]); w.onopen = () => { w.close(); done("open"); }; w.onerror = w.onclose = () => done("refused"); });
    return { r, ws };
  });
  // Chromium sends no Sec-Fetch-Site on a WebSocket's upgrade, WebKit does (that the page never puts the secret there: e2e_signin.mjs)
  check(`AC-09 terminumd refuses the secret itself from the browser: a request with it 401${name === "webkit" ? ", a WebSocket with it never opens" : ""}`,
    bySecret.r === 401 && (name !== "webkit" || bySecret.ws === "refused"), JSON.stringify(bySecret));
  check("AC-01 the list shows the session main", (await page.textContent("#sessions")).includes("main"));
  await within("AC-02 the shown pane's screen is drawn", () => page.waitForFunction(() => document.querySelectorAll("#screen .ln").length > 3, null, { timeout: 5000 }));
  // the browser's name in the echo: the first browser's line stays on this pane's screen
  await page.keyboard.type(`cd ${WORK} && echo live-$((6*7))-${name}`);
  await page.keyboard.press("Enter");
  await within("AC-03 typed keys reach the pane and echo", () => page.waitForFunction((n) => document.getElementById("screen").innerText.includes(`live-42-${n}`), name, { timeout: 5000 }));
  // its own name per browser: the tmux server is both runs' (the first run's window and its marks stay)
  const byhandName = `byhand-${name}`;
  if (!SHORT) {
    if (!SPLIT_ALONE) {
      await livePaste(page, { home: HOME, name });
      // a drop's own paths come from Finder's drag pasteboard (dragged.rs): macOS only, elsewhere terminumd says so
      if (process.platform === "darwin") await liveDrop(page, { home: HOME, work: WORK, drag: DRAG });
      else console.log("SKIP AC-36 files dropped from Finder: their own paths are found on macOS only (dragged.rs)");
    }
    // the shown pane's window: without -t tmux answers for its current session, maybe another browser's or Dispatcher's
    const size = tmux("display", "-p", "-t", await shownPane(page, { tmux, work: WORK }), "#{window_width}x#{window_height} #{window-size}");
    check("AC-13 the pane is sized for this view (window-size manual)", /^\d+x\d+ manual/.test(size) && Number(size.split("x")[0]) > 80, size);
    await liveQuick(page, { tmux, work: WORK });
    await liveSplit(page, { tmux, work: WORK, socket: SOCKET, widths });
    if (SPLIT_ALONE) return ctx;
    tmux("new-window", "-d", "-n", byhandName);
    await within("AC-01 a window made by hand shows in the list", () => page.waitForFunction((n) => document.getElementById("sessions").innerText.includes(n), byhandName, { timeout: 3000 }));
  }
  await within("AC-70 Files is docked and shows the pane's folder", async () => {
    const frame = await (await page.waitForSelector("#files:not([hidden])", { timeout: 5000 })).contentFrame();
    await frame.waitForFunction(() => document.body.innerText.includes("alpha.txt"), null, { timeout: 8000 });
  });
  if (LINKS_ALONE) await liveLinks(page, { work: WORK });
  if (SMOKE) await liveDispatcher(page, { ...live, requestOnly: true });
  if (SHORT) return ctx;
  const files = await (await page.$("#files")).contentFrame();
  await files.click("#new-file");
  // typed into the name's field once it is there (under load it came after 3 s, and the name went elsewhere)
  const named = await files.waitForSelector("#tree input", { timeout: 10000 });
  await named.type(`fresh-${name}.txt`);                        // the folder is shared by both browsers
  await named.press("Enter");
  await within("AC-70 a new file opens in View, where a click opens files, not under the tree", async () => {
    await page.waitForSelector("#filewin:not([hidden])", { timeout: 5000 });
    const view = await (await page.$("#file")).contentFrame();
    await view.waitForSelector(`.tab.active .tname:text("fresh-${name}.txt")`, { timeout: 5000 });
    if (await files.$(".tab")) throw new Error("a tab opened in Files too");
  });
  await liveView(page, { work: WORK });
  if (await page.isVisible("#fileclose")) await page.click("#fileclose");   // liveView may have hidden it (Esc)
  await liveFolds(page, { tmux, work: WORK });
  await liveLinks(page, { work: WORK });
  await liveLimit(page, { tmux, work: WORK });
  await liveFocus(page, { tmux, work: WORK });
  await liveListPlace(page, { tmux, work: WORK, app: APP });
  await liveAgentReply(page, live);
  await liveWidgetPng(page, { tmux, work: WORK });
  await liveWidgetSteady(page, { tmux, work: WORK });
  await liveWidgetGrow(page, { tmux, work: WORK });
  await liveKeys(page, { tmux, work: WORK });
  await liveClip(page, { tmux, work: WORK });
  await livePrograms(page, { tmux, work: WORK, signIn });
  await livePlans(page, { tmux, work: WORK, bin: BIN, home: HOME, app: APP, stop, start, signIn, name });
  if (!NO_BOARDS) {
    await boards(Object.keys(BY_NAME));
    await renew();   // the board's last page holds as much again as the checks below need
  }
  await page.click("#term");
  await page.keyboard.type("vim -u NONE -N");
  await page.keyboard.press("Enter");
  await within("AC-05 a full-screen program hides the history (its grid alone)", () => page.waitForFunction(() => document.getElementById("term").classList.contains("fullscreen"), null, { timeout: 5000 }));
  await page.keyboard.type(":q");
  await page.keyboard.press("Enter");
  await within("AC-05 the history is back when the program ends", () => page.waitForFunction(() => !document.getElementById("term").classList.contains("fullscreen"), null, { timeout: 5000 }));
  fs.writeFileSync(path.join(HOME, "custom.css"), "#nav { --nav-w: 333px }\n");
  await within("AC-19 custom.css applies without a reload", () => page.waitForFunction(() => getComputedStyle(document.getElementById("nav")).getPropertyValue("--nav-w").trim() === "333px", null, { timeout: 5000 }));
  fs.writeFileSync(path.join(HOME, "settings.json"), JSON.stringify({ page: { textSize: 300 } }));
  await within("AC-19 a wrong setting is said once as a toast", () => page.waitForFunction(() => document.getElementById("toast").innerText.includes("page.textSize must be 8–40"), null, { timeout: 5000 }));
  fs.writeFileSync(path.join(HOME, "settings.json"), "{}");
  const theme = JSON.parse(fs.readFileSync(path.join(HOME, "themes/local.json"), "utf8"));
  fs.writeFileSync(path.join(HOME, "themes/local.json"), JSON.stringify({ ...theme, bg: "#102030" }));
  await within("AC-12 a changed theme file reaches the page without a reload", () => page.waitForFunction(() => getComputedStyle(document.documentElement).getPropertyValue("--t-bg").trim() === "#102030", null, { timeout: 5000 }));
  // a device without the theme's font (an iPhone): the shipped one draws the text; its icons file stays unfetched
  fs.writeFileSync(path.join(HOME, "themes/local.json"), JSON.stringify({ ...theme, bg: "#102030", font: "NoSuchFont-Regular" }));
  await within("AC-12 without the theme's font the terminal is drawn in the shipped one; the icons are not fetched", () => page.waitForFunction(() => {
    const faces = [...document.fonts].filter((f) => f.family.replace(/"/g, "") === "TermFontShipped");
    const icons = faces.find((f) => f.unicodeRange.toLowerCase().includes("f0000"));
    return faces.some((f) => f.status === "loaded" && f.weight === "400") && icons?.status === "unloaded";
  }, null, { timeout: 5000 }));
  fs.writeFileSync(path.join(HOME, "themes/local.json"), JSON.stringify({ ...theme, bg: "#102030" }));
  // a color scheme picked in one browser is every browser's (settings.json page.colorScheme)
  const other = await browser.newContext({ viewport: { width: 1000, height: 700 }, reducedMotion: "reduce" });
  const page2 = await other.newPage();
  await signIn(page2);
  const bg = (p) => p.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue("--t-bg").trim());
  const bgIs = (p, want) => p.waitForFunction((c) => getComputedStyle(document.documentElement).getPropertyValue("--t-bg").trim() === c, want, { timeout: 5000 });
  const kept = () => JSON.parse(fs.readFileSync(path.join(HOME, "settings.json"), "utf8")).page?.colorScheme ?? null;
  const board = await other.newPage();
  await openBoardPage(board, `${BASE}/kanban/`);
  await board.waitForFunction(() => document.documentElement.style.getPropertyValue("--t-bg"), null, { timeout: 5000 });   // its meta came
  const boardOwn = await bg(board);
  await page.click("#menubtn");
  await page.click('#schemes .swatch[data-scheme="Nord"]');
  await within("AC-12 a color scheme picked in one browser shows in another at once and is kept in settings.json", async () => {
    await bgIs(page2, "#2e3440");
    if (await bg(page) !== "#2e3440" || kept() !== "Nord") throw new Error(`${await bg(page)} ${kept()}`);
  });
  await within("AC-12 an open board takes the color scheme at once, and has it when opened again", async () => {
    await bgIs(board, "#2e3440");
    await board.reload();
    await bgIs(board, "#2e3440");
  });
  await page.click('#schemes .swatch[data-scheme=""]');
  await within("AC-12 Theme goes back to the theme's colors in every browser", async () => {
    await bgIs(page2, "#102030");
    if (kept() !== null) throw new Error(String(kept()));
    await bgIs(board, boardOwn);
  });
  await page.keyboard.press("Escape");
  fs.writeFileSync(path.join(HOME, "themes/local.json"), JSON.stringify({ ...theme, bg: "#203040" }));
  await within("AC-12 a changed theme file reaches an open board without a reload", () => bgIs(board, "#203040"));
  fs.writeFileSync(path.join(HOME, "themes/local.json"), JSON.stringify({ ...theme, bg: "#102030" }));
  await bgIs(board, "#102030");
  await other.close();
  check("AC-08 terminumd marks the tmux server it started with its own executable",
    tmux("show-options", "-gqv", "@terminum-started-by") === fs.realpathSync(BIN), tmux("show-options", "-gqv", "@terminum-started-by"));
  // what a restart of terminumd (an upgrade) keeps: a row marked unread (AC-93), a color scheme picked (AC-12)
  const byhand = page.locator("#sessions .item", { hasText: byhandName });
  await byhand.click({ button: "right" });
  await page.click('#rowmenu button[data-action="unread"]');
  const unreadRow = () => page.waitForFunction((n) => [...document.querySelectorAll("#sessions .item.unread")].some((r) => r.innerText.includes(n)), byhandName, { timeout: 5000 })
    .then(() => "", async (e) => `${e.message} — rows: ${JSON.stringify(await page.evaluate(() => [...document.querySelectorAll("#sessions .item")].map((r) => [r.innerText.split("\n")[0], r.className])))}`);
  const marked = await unreadRow();
  check("AC-93 Mark as Unread marks the row", !marked, marked);
  await page.click("#menubtn");
  await page.click('#schemes .swatch[data-scheme="Nord"]');
  await page.keyboard.press("Escape");
  const shown = await shownPane(page, { tmux, work: WORK });
  await stop();
  await page.waitForFunction(() => { const s = document.getElementById("status"); return !s.hidden && s.innerText.includes("not running"); }, null, { timeout: 8000 });
  await page.click("#menubtn");
  await page.click('#schemes .swatch[data-scheme="Dracula"]');
  check("AC-12 a swatch pressed while the link is down says so and changes nothing",
    await page.locator("#toast").innerText() === "Not connected: the colors stay as they were" && await page.getAttribute('#schemes .swatch[data-scheme="Nord"]', "aria-pressed") === "true" && await bg(page) === "#2e3440" && kept() === "Nord",
    `${await page.locator("#toast").innerText()} ${await bg(page)} ${kept()}`);
  await page.keyboard.press("Escape");
  // written while terminumd is down, so only the new one can bring it: the rows left on the page prove nothing
  tmux("send-keys", "-t", shown, "-l", "printf 'back-%s\\n' after-restart");
  tmux("send-keys", "-t", shown, "Enter");
  await start();
  await within("AC-14 the page reconnects after terminumd restarts and shows the pane", () => page.waitForFunction(() => document.getElementById("screen").innerText.includes("back-after-restart") && document.getElementById("status").hidden, null, { timeout: 8000 }));
  const still = await unreadRow();
  check("AC-93 a row marked unread is still unread after terminumd restarts", !still, still);
  check("AC-12 the color scheme picked is kept across the restart", kept() === "Nord" && await bg(page) === "#2e3440", `${kept()} ${await bg(page)}`);
  // pressed until kept: the page's link may still be coming back, and a press while it is down is not sent.
  // Left to come back then, the scheme redraws the page in the middle of the check below, and stays for the next browser
  await page.click("#menubtn");
  check("AC-12 Theme is kept once the link is back after the restart", await until(async () => {
    if (kept() === null) return true;
    await page.click('#schemes .swatch[data-scheme=""]');
  }, 10000), String(kept()));
  await page.keyboard.press("Escape");
  await liveJitter(page, { tmux, work: WORK });
  check("no page errors", errors.length === 0, errors.slice(0, 3).join(" | "));
  return ctx;
}

async function phone(browser, name) {
  runningIn(`${name} 390×844`);
  const ctx = await browser.newContext({ viewport: { width: 390, height: 844 }, isMobile: name === "chromium", hasTouch: true, reducedMotion: "reduce" });
  const page = await ctx.newPage();
  await signIn(page);
  const live = { base: BASE, signIn, tmux, work: WORK, bin: BIN, home: HOME, app: APP, stop, start };
  if (INTEGRATION_SLOTS_ALONE) { await liveIntegrationSlots(page, live); await ctx.close(); return; }
  if (REQUESTS_ALONE) { await liveRequests(page, live); await ctx.close(); return; }
  if (WAITING_ALONE || ARCHIVED_ALONE) {
    const suite = ARCHIVED_ALONE ? liveArchived : liveWaitingRun;
    await suite(page, live);
    await ctx.close();
    return;
  }
  if (SORT_ALONE) {
    await liveBoardSort(page, live);
    await ctx.close();
    return;
  }
  if (ICONS_ALONE) {
    await liveIconKeys(page, live, true);
    await ctx.close();
    return;
  }
  if (HISTORY_ALONE) {
    await liveHistoryPhone(page, { base: BASE, shots: process.env.TM_TEST_SHOTS });
    await ctx.close();
    return;
  }
  if (FOLDED_ALONE || SCHEDULES_ALONE || QUEUE_ALONE) {
    const shots = { ...live, shots: process.env.TM_TEST_SHOTS && `${process.env.TM_TEST_SHOTS}/phone-` };
    if (FOLDED_ALONE || !QUEUE_ALONE) await liveFolded(page, shots);
    if (!FOLDED_ALONE) await liveQueue(page, shots);
    await ctx.close();
    return;
  }
  if (BOARD_ALONE) {
    await liveBoardPhone(page, { base: BASE, shots: process.env.TM_TEST_SHOTS });
    await liveBoardSessionsPhone(page, { base: BASE });
    await liveBoardScale(page, { base: BASE, app: APP });
    await liveIconKeys(page, live, true);
    await ctx.close();
    return;
  }
  await page.waitForFunction(() => document.querySelectorAll("#screen .ln").length > 3, null, { timeout: 8000 });
  // the pane the phone shows, by its id: tmux's current window may be another session's (Dispatcher's)
  const shown = await shownPane(page, { tmux, work: WORK });
  const width = () => tmux("display", "-p", "-t", shown, "#{window_width}");
  const before = width();
  await page.evaluate(() => { const k = document.getElementById("kbd"); k.focus(); });
  await page.keyboard.type("echo phone");
  await page.keyboard.press("Enter");
  await within("AC-13 a phone that types sizes the pane to its narrow view", async () => {
    for (let i = 0; i < 50; i++) {
      const w = Number(width());
      if (w > 0 && w < 60) return;
      await new Promise((r) => setTimeout(r, 100));
    }
    throw new Error(`width of ${shown} ${width()} (was ${before})`);
  });
  await liveHistoryPhone(page, { base: BASE, shots: process.env.TM_TEST_SHOTS });
  await ctx.close();
}
try {
  purge();
  const pw = await playwright();
  const which = process.argv.slice(2).filter((a) => ["chromium", "webkit"].includes(a));
  for (const name of which.length ? which : ["chromium", "webkit"]) {
    await start();
    const browser = holdFirstNavigations(await pw[name].launch(NO_SIGNALS));
    try {
      const ctx = await wide(browser, name);
      if (!SHORT && !SIGNIN_ALONE && !BACKGROUND_ALONE && !SPLIT_ALONE && !BOARDS_STEP && !NAMED.length) await phone(browser, name);
      await ctx.close();
    } catch (e) {
      inSuite("");   // a run ended mid-suite is no suite's: the step runs again whole
      ranToItsEnd(e);
    } finally { await browser.close(); }
    check("the next browser starts on the layout this one left: terminumd kept it", await until(() => layoutKept(tmux, APP), 10000));
    await stop();
    purge();
    fs.rmSync(path.join(HOME, "themes"), { recursive: true, force: true });
    fs.rmSync(path.join(HOME, "custom.css"), { force: true });
    // the next browser starts on an empty board and Hub with no records: a check finds its own by name, and
    // the Hub's connection names are unique (AC-307)
    for (const f of fs.readdirSync(APP)) if (/^(kanban|web-bookmarks|hub\.sqlite)/.test(f)) fs.rmSync(path.join(APP, f), { recursive: true, force: true });
  }
} finally {
  await teardown();
}
process.exitCode = liveResult();
