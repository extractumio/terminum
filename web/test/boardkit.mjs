// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// What the board's live checks share: terminumd's routes from the page, panes of their own and an
// agent's hooks and tools in them, by the built binary under its command's name.
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { DatabaseSync } from "node:sqlite";
import { until } from "./check.mjs";
import { ownTmp } from "./testrun.mjs";

export const nap = (ms) => new Promise((r) => setTimeout(r, ms));

/** A task as terminumd has it now, read by `j`: its status, its history's words, its session's pane. */
export const taskKit = (j) => {
  const status = async (id) => (await j(`/api/tasks/${id}`)).status;
  return {
    status,
    history: async (id) => (await j(`/api/tasks/${id}`)).history.map((e) => e.text ?? "").join(" | "),
    paneOf: async (id) => (await j(`/api/tasks/${id}`)).session?.key?.split(":").pop(),
    hasStatus: (id, s, ms = 8000) => until(async () => await status(id) === s, ms),
  };
};

/** AC-305. Show the private server's task sessions for a check of the session list. */
export async function withTaskSessions(home, run) {
  const settings = path.join(home, "settings.json"), was = fs.existsSync(settings) ? fs.readFileSync(settings, "utf8") : null;
  const kept = JSON.parse(was || "{}");
  fs.writeFileSync(settings, JSON.stringify({ ...kept, page: { ...kept.page, taskSessions: true } }));
  try {
    await run();
  } finally {
    if (was === null) fs.rmSync(settings); else fs.writeFileSync(settings, was);
  }
}

/** SQL into the private store beside terminumd, for what only a test does to it: Python's sqlite3, since the Linux
 *  runner has no sqlite3 command; it waits while terminumd holds the store, as terminumd's own connections do, and
 *  the FTS triggers need a trusted schema (rusqlite's default, not every SQLite build's). */
export const intoStore = (app, sql) => execFileSync("python3", ["-I", "-c", `import sqlite3, sys
store = sqlite3.connect(sys.argv[1], timeout=15)
store.executescript("PRAGMA trusted_schema = ON; " + sys.stdin.buffer.read().decode("utf-8"))
store.close()`, path.join(app, "kanban.sqlite")], { input: sql });
/** Schedule `id` of the private store due at once, an hour of minutes missed; `due` off: not before next year. */
export const scheduleDue = (app, id, due = true) => intoStore(app, `UPDATE schedules SET ${due ? "cron = '*/1 * * * *', last_due = last_due - 3600" : "cron = '0 0 1 1 *'"} WHERE id = '${id}'`);
/** Who started the newest run of task `slug` (of no task: + Session's) and how, as the private store keeps them
 *  (terminum-dispatcher.md AC-183): "user way". */
export function startOf(app, slug = null) {
  const store = new DatabaseSync(path.join(app, "kanban.sqlite"), { readOnly: true });
  try {
    const r = store.prepare(`SELECT r.started_by || ' ' || r.started_how AS said FROM runs r
      WHERE CASE WHEN ?1 IS NULL THEN r.task IS NULL ELSE r.id IN (SELECT m.run FROM run_tasks m JOIN tasks t ON t.id = m.task WHERE t.slug = ?1) END ORDER BY r.rowid DESC LIMIT 1`).get(slug);
    return r?.said ?? null;
  } finally { store.close(); }
}
/** Columns of the newest run of task `slug`, read from the private store: `lastRunOf(app, "API-12", "r.closing_for")`. */
export function lastRunOf(app, slug, cols) {
  const store = new DatabaseSync(path.join(app, "kanban.sqlite"), { readOnly: true });
  try { return store.prepare(`SELECT ${cols} FROM runs r JOIN run_tasks rt ON rt.run = r.id JOIN tasks t ON t.id = rt.task WHERE t.slug = ? ORDER BY r.rowid DESC LIMIT 1`).get(slug); }
  finally { store.close(); }
}
/** Whether `pane` still stands on the private tmux server. */
export const paneAlive = (tmux, pane) => tmux("list-panes", "-a", "-F", "#{pane_id}").split("\n").some((l) => l.trim() === pane);
/** A card's column in sight: wider than a phone the panel shows one column at a time, by its tab (terminum-kanban.md AC-105). */
export async function showColumnOf(page, id) {
  const status = await page.$eval(`.card[data-id="${id}"]`, (c) => { const col = c.closest(".col"); return col.offsetWidth ? "" : col.dataset.status; }).catch(() => "");
  if (status) await page.click(`#colswitch button[data-status="${status}"]`);
}
/** A card in sight: drawn, then its column shown, then visible (`timeout` each). The column is looked for anew each
 *  second: the page may move the card after it was read, into a column whose tab is not the one shown. */
export async function cardInSight(page, id, timeout = 30000) {
  const sel = `.card[data-id="${id}"]`;
  await page.waitForSelector(sel, { state: "attached", timeout });
  await showColumnOf(page, id);
  for (const end = Date.now() + timeout; ;) {
    try { await page.waitForSelector(sel, { timeout: Math.min(1000, timeout) }); return; } catch (e) {
      if (e.name !== "TimeoutError") throw e;       // a closed page, say
      if (Date.now() >= end) { e.message = `${id}'s card not in sight in ${timeout} ms: ${e.message}`; throw e; }
    }
    await showColumnOf(page, id);
  }
}
/** A press that opens a task's window: a folded card's first press shows it whole (terminum-kanban.md AC-159). What a
 *  press did is read from the page: its window's address, or the card shown whole, pressed once more; a press on a
 *  card the board drew anew meanwhile (its task left TODO) did neither and is made again; any other is an error. */
export async function pressCard(page, id) {
  const sel = `.card[data-id="${id}"]`;
  const took = ({ id, sel, card }) => location.pathname.endsWith(`/${id}`) ? "window"
    : document.querySelector(`${sel}.compact.open`) ? "whole" : card && !card.isConnected ? "redrawn" : null;
  for (let press = 0; press < 3; press++) {
    await cardInSight(page, id);
    const card = await page.$(sel);
    await page.click(sel);
    const did = await page.waitForFunction(took, { id, sel, card }, { timeout: 5000 }).then((h) => h.jsonValue(), () => null);
    if (did === "window") return;
    if (!did) throw new Error(`a press on ${id}'s card did nothing, at ${await page.evaluate(() => location.pathname)}`);
  }
  throw new Error(`three presses on ${id}'s card opened no window`);
}
/** terminumd's answers to `method` on `url` held until `release()`, or lost by `release("abort")`; `sent()` counts
 *  the requests. */
export async function hold(page, url, method) {
  let release, sent = 0;
  const gate = new Promise((r) => { release = r; });
  const handler = async (route) => {
    if (route.request().method() !== method) return route.fallback();
    sent++;
    return await gate === "abort" ? route.abort() : route.continue();
  };
  await page.route(url, handler);
  return { sent: () => sent, release, end: () => page.unroute(url, handler) };
}
/** Card `from` dragged and dropped on `on` by the drag's own events (Playwright's WebKit carries no drag through the
 *  mouse alone): whether `on` lit and took it. */
export const dropCard = (page, from, on) => page.evaluate(([from, on]) => {
  const dt = new DataTransfer(), held = document.querySelector(from), zone = document.querySelector(on), r = zone.getBoundingClientRect();
  const at = { bubbles: true, cancelable: true, dataTransfer: dt, clientX: r.left + 4, clientY: r.top + 4 };
  held.dispatchEvent(new DragEvent("dragstart", { bubbles: true, dataTransfer: dt }));
  const over = new DragEvent("dragover", at);
  zone.dispatchEvent(over);
  const lit = zone.classList.contains("over");
  if (over.defaultPrevented) zone.dispatchEvent(new DragEvent("drop", at));
  held.dispatchEvent(new DragEvent("dragend", { bubbles: true, dataTransfer: dt }));
  return { taken: over.defaultPrevented, lit };
}, [from, on]);
/** A press on a card's Run key: a folded card no agent ran shows the key only when whole (terminum-kanban.md AC-159). */
export async function pressRun(page, id) {
  await showRun(page, id);
  await page.click(`.card[data-id="${id}"] .crun`);
}
/** A card's Run key shown: a folded card with no agent is shown whole first. */
export async function showRun(page, id) {
  const sel = `.card[data-id="${id}"]`;
  await cardInSight(page, id);
  if (await page.$(`${sel}.compact:not(.open, .onagent)`)) await page.click(`${sel} .ctitle`);
}
/** A key's focus ring as the page draws it (docs/UI-GUIDELINES.md "Focus"): lit, focused, matching :focus-visible. */
export const ring = (page, sel) => page.$eval(sel, (b) => ({ lit: getComputedStyle(b).outlineStyle !== "none", focused: document.activeElement === b, visible: b.matches(":focus-visible") }));
/** A press on `sel`; `close` shuts what it opened (Esc by default); then a key typed: Chrome lights a focused key's
 *  ring by either. Answers `ring`. */
export async function pressed(page, sel, close = () => page.keyboard.press("Escape")) {
  await page.click(sel);
  await nap(250);
  await close();
  await nap(250);
  await page.keyboard.press("Shift+ArrowRight");
  return ring(page, sel);
}
/** Tab as a Mac's browser takes it to a key: WebKit with Option, as Safari. */
export const tabKey = (page) => page.keyboard.press(page.context().browser().browserType().name() === "webkit" ? "Alt+Tab" : "Tab");
export const rpc = (id, method, params) => JSON.stringify({ jsonrpc: "2.0", ...(id === null ? {} : { id }), method, ...(params ? { params } : {}) });
/** How a client opens `terminum mcp`, before its calls. */
export const mcpOpening = [rpc(1, "initialize", { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "e2e", version: "1" } }), rpc(null, "notifications/initialized")];

/** AC-201. Only for setup followed by a check of the actual UI. Give a stalled
 *  navigation one more try and report whether the document reached the browser. */
export async function openBoardPage(page, url) {
  for (let attempt = 1; attempt <= 2; attempt++) {
    let answer = "no document response";
    const observe = (response) => {
      if (response.request().isNavigationRequest() && response.frame() === page.mainFrame())
        answer = "HTTP " + response.status();
    };
    page.on("response", observe);
    try {
      await page.goto(url, { waitUntil: "domcontentloaded" });
      return;
    } catch (e) {
      if (e.name !== "TimeoutError") throw e;
      console.error(`Board navigation ${new URL(url).pathname} attempt ${attempt} timed out (${answer})`);
      if (attempt === 2) throw e;
    } finally { page.off("response", observe); }
  }
}

export function boardKit(page, { base, tmux, work, bin, home, app }) {
  const cli = path.join(ownTmp("tmb-"), "terminum");
  fs.symlinkSync(bin, cli);
  /** A request by this document's signed fetch: await its module rather than guessing readiness from
   *  the function's source or sending unsigned after a polling deadline. A 401 throws terminumd's words. */
  const j = async (p, method = "GET", body) => {
    const r = await page.evaluate(async ([p, method, body]) => {
      await import("/signin.js");
      const r = await fetch(p, { method, headers: method === "GET" ? undefined : { "Content-Type": "application/json" }, body: method === "GET" ? undefined : JSON.stringify(body ?? {}) });
      return { code: r.status, ...(await r.json().catch(() => ({}))) };
    }, [p, method, body]);
    if (r.code === 401) throw new Error(`${method} ${p} refused as signed out: ${r.message ?? r.error}`);
    return r;
  };
  const panes = [];
  /** A new window's pane; `dir`: its folder (tmux's own otherwise: the checkout, a long path on a runner); `command`:
   *  what it runs (tmux's default shell otherwise). */
  const newPane = (name, dir, command) => {
    const pane = tmux("new-window", "-d", "-P", "-F", "#{pane_id}", "-n", name, ...(dir ? ["-c", dir] : []), ...(command ? [command] : [])).trim();
    panes.push(pane);
    return pane;
  };
  const keyOf = async (pane) => { let k; await until(async () => (k = (await j("/api/tasks/meta")).sessions.find((s) => s.key.endsWith(`:${pane}`))?.key)); return k; };
  const envOf = (pane) => {
    const sock = tmux("display", "-p", "#{socket_path}"), pid = tmux("display", "-p", "#{pid}");
    return { ...process.env, TM_HOME: home, TM_APP_DIR: app, TMUX: `${sock},${pid},0`, TMUX_PANE: pane };
  };
  const hook = (pane, event, more = {}, kind = "claude") => execFileSync(cli, ["hook", kind], { input: JSON.stringify({ session_id: `s-${pane}`, cwd: work, hook_event_name: event, ...more }), env: envOf(pane), encoding: "utf8", timeout: 8000 });
  /** One tool of `terminum mcp`, as the pane's agent calls it. */
  const tool = (pane, name, args) => {
    const lines = [...mcpOpening, rpc(2, "tools/call", { name, arguments: args })];
    return execFileSync(cli, ["mcp"], { input: `${lines.join("\n")}\n`, env: envOf(pane), encoding: "utf8", timeout: 8000 });
  };
  const endPanes = () => { for (const pane of panes.splice(0)) tmux("kill-pane", "-t", pane); };
  const card = (id) => `.card[data-id="${id}"]`;
  /** The board (`query`: its filters) with its columns' first read drawn, a card or "No tasks" in
   *  each: on CI's runner WebKit's read outlasts any fixed wait, and a check then found no card.
   *  Then its socket is open: the board subscribes only after that read, and says so (kanban.js listen). */
  const open = async (query = "") => {
    await openBoardPage(page, `${base}/kanban/${query}`);
    await page.waitForFunction(() => document.querySelector(".col .cards") && !document.querySelector(".col .cards:empty") && document.body.dataset.socket === "open");
  };
  /** Where the live test goes on: a session shown on the session page. */
  const backToSessions = async () => {
    await page.goto(`${base}/sessions/`);
    await page.waitForFunction(() => document.querySelectorAll("#sessions .item").length > 0, null, { timeout: 10000 });
    // the row's own press: lines of tasks that need a human, drawn after the list, move its rows under a pointer
    await page.$eval("#sessions .item", (b) => b.click());
    await page.waitForSelector("#term", { state: "visible", timeout: 5000 });
  };
  /** The new task's window, in Default when the board leaves none chosen: other suites' projects stand on it (AC-106). */
  const newTask = async () => {
    await page.click("#newtask");
    await page.waitForSelector("#newbox[open]");
    if (await page.inputValue("#newproj") === "") await page.selectOption("#newproj", "default");
  };
  return { j, newPane, keyOf, envOf, hook, tool, endPanes, card, open, backToSessions, cli, newTask };
}
