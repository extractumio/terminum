// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// Races of the Files panel and regressions beside them, against its private terminumd, answers held back where a
// case needs one late: a part of e2e_panel.mjs, in a tab and a folder of its own. A pane is shown by loading the panel at its
// URL, as the page does. A case that fails leaves nothing to the next: its routes go, what it held is let go.
//
//   node test/e2e_panel_races.mjs      (alone; from ui/, as e2e_panel.mjs)
import assert from "node:assert/strict";
import fs from "node:fs";
import { fileURLToPath } from "node:url";
import { thrown, until } from "../../web/test/check.mjs";
import { base, check, cleanup, panelUrl, results, SB, signIn, waitFor, wsKey } from "./e2e_harness.mjs";
import { hostRaces } from "./e2e_panel_races_hosts.mjs";
import { NO_SIGNALS } from "./process-stop.mjs";

const LIMIT = 10_000;    // ms a case waits for anything: none waits for ever

/** A request a case holds back: `hold()` in its route, `reached()` in the case, then `release()`. */
function gate() {
  const free = Promise.withResolvers();
  let held = false;
  return { release: free.resolve, hold: () => { held = true; return free.promise; }, reached: () => waitFor(() => held, LIMIT) };
}

/** The checks, in a tab of `context`, signed in with `secret`. */
export async function panelRaces(context, secret) {
  const page = await context.newPage(), errors = [], dir = `${SB}/races`;
  page.setDefaultTimeout(LIMIT);
  page.on("pageerror", (e) => errors.push(thrown(e)));
  page.on("dialog", (d) => void d.accept());   // leaving a panel with unsaved edits for the next case
  await page.addInitScript(() => {              // the panel's own event socket: the incident bar has another
    const Native = window.WebSocket;
    window.WebSocket = class extends Native { constructor(...args) { super(...args); if (new URL(this.url).pathname === "/fb/api/ws") window.eventSocket = this; } };
  });
  /** Case `name`: `fn` makes its gates by `hold`; they and the page's routes end with it. */
  const test = async (name, fn) => {
    const gates = [], hold = () => { gates.push(gate()); return gates.at(-1); };
    try { await fn(hold); check(name, true); } catch (e) { check(name, false, thrown(e)); }
    for (const g of gates) g.release();
    await page.unrouteAll({ behavior: "wait" });
  };
  /** terminumd's event `event`, as the panel hears it. */
  const hear = (event, data) => page.evaluate((frame) => window.eventSocket.dispatchEvent(new MessageEvent("message", { data: frame })), JSON.stringify({ event, data }));
  const row = (p) => page.locator(`#tree .row[data-p="${p}"]`);
  const picked = (p) => page.locator(`#tree .row.sel[data-p="${p}"]`).waitFor();
  const text = (s) => page.locator(".cm-content", { hasText: s }).waitFor();
  const edit = async (s) => { await page.click(".cm-content"); await page.keyboard.press("ControlOrMeta+End"); await page.keyboard.type(s); };
  const saved = () => page.locator(".tab.active:not(.dirty)").waitFor();
  const toasted = (s) => page.locator("#toast", { hasText: s }).waitFor();
  const headers = { "X-TM-Session": secret, "Content-Type": "application/json", Origin: base };
  const workspaceUrl = (key) => `${base}/fb/api/workspace?key=${encodeURIComponent(key)}`;
  const workspace = async (key) => (await fetch(workspaceUrl(key), { headers })).json();
  /** Shows pane `key` (on `host`) in `root` with `tabs` open: its workspace (`kept`: more of it), then the panel at its URL. */
  const focus = async (key, root, tabs, host = "", kept = {}) => {
    for (let left = 3; ; left--) {
      const body = { ...await workspace(wsKey(key, host)), root, tabs: tabs.map((path) => ({ path, view: "auto" })), active_tab: tabs.length ? 0 : null, expanded: [], selected: [], scroll: 0, ...kept };
      const r = await fetch(workspaceUrl(wsKey(key, host)), { method: "PUT", headers, body: JSON.stringify(body) });
      if (r.status === 200) break;
      assert.ok(r.status === 409 && left > 1, `${r.status} ${await r.text()}`);   // 409: the last panel's own save came between
    }
    await page.goto(panelUrl(key, root, host || null));
  };

  const many = `${dir}/many`, file = (i) => `${many}/f${String(i).padStart(4, "0")}.txt`, last = file(1204);
  // rows for the tree's whole height, but not for what open tabs leave it
  const tall = `${dir}/tall`, line = (i) => `${tall}/t${String(i).padStart(2, "0")}.txt`;
  for (const d of [many, tall, `${dir}/nest/deep`]) fs.mkdirSync(d, { recursive: true });
  for (let i = 0; i < 32; i++) fs.writeFileSync(line(i), "x");
  for (let i = 0; i < 1205; i++) fs.writeFileSync(file(i), "x");
  for (const [name, content] of Object.entries({ "crlf.py": "one\r\ntwo\r\n", "rename.py": "rename\n", "close.py": "close\n", "trash.py": "trash\n",
    "percent.html": '<h1>Percent image</h1><img src="100%.png">', "encoded.md": "![reserved](a%23b%3Fc.png)" })) fs.writeFileSync(`${dir}/${name}`, content);
  for (const name of ["100%.png", "a#b?c.png"]) fs.copyFileSync(`${SB}/docs/logo.png`, `${dir}/${name}`);

  try {
    await test("AC-56 CRLF survives edit and save", async () => {
      await focus("race-crlf", dir, [`${dir}/crlf.py`]); await text("one");
      await edit("three"); await page.keyboard.press("ControlOrMeta+s"); await saved();
      assert.equal(fs.readFileSync(`${dir}/crlf.py`, "utf8"), "one\r\ntwo\r\nthree");
    });
    await test("AC-58 the editor keeps the keys while a rename ends, and ⌘S saves its text under the new name", async (hold) => {
      await focus("race-rename", dir, [`${dir}/rename.py`]); await text("rename");
      await row(`${dir}/rename.py`).click(); await page.focus("#tree"); await page.keyboard.press("F2");
      const list = hold();
      await page.route("**/fb/api/ls?*", async (r) => { await list.hold(); await r.continue(); });
      await page.locator(".inline-edit.on input").fill("renamed.py"); await page.keyboard.press("Enter");
      await page.locator('.tab.active .tname:text("renamed.py")').waitFor(); await list.reached();
      await edit("after ");
      list.release(); await picked(`${dir}/renamed.py`); await page.waitForTimeout(150);
      await page.keyboard.type("rename"); await page.keyboard.press("ControlOrMeta+s"); await saved();
      assert.equal(fs.readFileSync(`${dir}/renamed.py`, "utf8"), "rename\nafter rename");
    });
    await test("AC-56 Save on closing a tab keeps what was typed while it was sent", async (hold) => {
      await focus("race-close", dir, [`${dir}/close.py`]); await text("close"); await edit("first edit");
      const put = hold();
      await page.route("**/fb/api/file?*", async (r) => { if (r.request().method() === "PUT") await put.hold(); await r.continue(); });
      await page.click(".tab.active .close"); await page.click('.modal button[data-id="save"]');
      await put.reached(); await edit(" later edit"); put.release();
      await toasted("Saved close.py");
      assert.equal(await page.locator(".tab.active.dirty").count(), 1);
      assert.ok((await page.textContent(".cm-content")).includes("later edit"));
      assert.equal(fs.readFileSync(`${dir}/close.py`, "utf8"), "close\nfirst edit");
    });
    await test("AC-59 a Trash request that fails keeps the unsaved edits", async () => {
      await focus("race-trash", dir, [`${dir}/trash.py`]); await text("trash"); await edit(" unsaved");
      await page.route("**/fb/api/fs/trash", (r) => r.abort());
      await row(`${dir}/trash.py`).click(); await page.focus("#tree"); await page.keyboard.press("Meta+Backspace");
      await page.click('.modal button[data-id="trash"]');
      await toasted("terminumd not reachable");
      assert.equal(await page.locator(".tab.active.dirty").count(), 1);
      assert.ok((await page.textContent(".cm-content")).includes("unsaved"));
      assert.ok(fs.existsSync(`${dir}/trash.py`));
    });
    await test("AC-67 an HTML document's image named with a bare % shows", async () => {
      await focus("race-percent", dir, [`${dir}/percent.html`]);
      await page.waitForFunction(() => document.querySelector("iframe")?.contentDocument?.querySelector("img")?.naturalWidth === 1);
    });
    await test("AC-67 a Markdown image whose name holds an encoded # and ? shows", async () => {
      await focus("race-image", dir, [`${dir}/encoded.md`]);
      await page.waitForFunction(() => document.querySelector(".md-body img")?.naturalWidth === 1);
    });
    await test("AC-62 End selects the last row, on a page not read yet, before Delete", async () => {
      await focus("race-end", many, []); await row(file(0)).click();
      await page.focus("#tree"); await page.keyboard.press("End"); await picked(last);
      await page.keyboard.press("Meta+Backspace");
      assert.ok((await page.textContent(".modal .mtitle")).includes("f1204.txt"));
      await page.click('.modal button[data-id="cancel"]');
    });
    await test("AC-62 End selects the last row though a file is made while its page is read", async (hold) => {
      await focus("race-end-made", many, []); await row(file(0)).click();
      const tail = hold(), made = `${many}/a-new.txt`;
      await page.route("**/fb/api/ls?*", async (r) => { if (r.request().url().includes("offset=1000")) await tail.hold(); await r.continue(); });
      await page.focus("#tree"); await page.keyboard.press("End"); await tail.reached();
      const reread = page.waitForResponse(async (r) => r.url().includes("/fb/api/ls?") && (await r.text()).includes("a-new.txt"));
      fs.writeFileSync(made, "x");
      try { await reread; tail.release(); await picked(last); } finally { fs.rmSync(made); }
    });
    await test("AC-66 ⇧End reads the pages between and selects all 1205 rows", async () => {
      await focus("race-range", many, []); await row(file(0)).click();
      await page.focus("#tree"); await page.keyboard.press("Shift+End"); await picked(last);
      // as the panel saves it: only the rows in sight are drawn
      assert.ok(await until(async () => (await workspace(wsKey("race-range"))).selected.length === 1205, LIMIT));
    });
    await test("AC-61 a late page of an older listing does not bring its rows back", async (hold) => {
      const host = "paged.example", late = hold();
      let gen = 1;
      await page.route("**/fb/api/ls?*", async (r) => {
        if (r.request().headers()["x-tm-host"] !== host) return r.continue();
        const offset = Number(new URL(r.request().url()).searchParams.get("offset") ?? 0), read = gen, total = read === 1 ? 1205 : 700;
        if (read === 1 && offset === 1000) await late.hold();
        const entries = Array.from({ length: Math.max(0, Math.min(500, total - offset)) }, (_, i) => ({ n: `f${String(offset + i).padStart(4, "0")}.txt`, k: "f", s: 1 }));
        await r.fulfill({ json: { status: "ready", writable: true, gen: read, total, entries } });
      });
      await focus("race-page-order", many, [], host); await row(file(0)).waitFor();
      await page.focus("#tree"); await page.keyboard.press("End"); await late.reached();
      const rows = (n) => until(() => page.evaluate((want) => { const el = document.querySelector("#tree"), h = el.querySelector(".row").offsetHeight; return Math.round(el.querySelector(".spacer").offsetHeight / h) === want; }, n), LIMIT);
      const seen = () => page.evaluate(() => { const s = document.querySelector("#tree .spacer"), h = s.offsetHeight; window.others = 0; new MutationObserver(() => { if (s.offsetHeight !== h) window.others++; }).observe(s, { attributes: true }); });
      const older = page.waitForResponse((r) => r.url().includes("offset=1000") && r.request().headers()["x-tm-host"] === host);
      gen = 2;
      await hear("rescan", { host }); assert.ok(await rows(700), "the newer listing shows"); await seen();
      late.release(); await (await older).finished(); await page.waitForTimeout(150);
      assert.equal(await page.evaluate(() => window.others), 0, "the older answer never showed");
      await page.keyboard.press("Home"); await picked(file(0));
      await page.keyboard.press("End"); await picked(file(699));
      assert.equal(await row(last).count(), 0);
    });
    await test("AC-71 a row picked while a reconnect reads the panel's state stays picked, and is saved", async (hold) => {
      const key = wsKey("race-reconnect"), read = hold(), kept = (p) => until(async () => (await workspace(key)).selected[0] === p, LIMIT);
      await focus("race-reconnect", many, []); await row(file(1)).click(); assert.ok(await kept(file(1)));
      await page.route("**/fb/api/workspace?*", async (r) => {
        if (r.request().method() !== "GET") return r.continue();
        const response = await r.fetch(); await read.hold(); await r.fulfill({ response });
      });
      await page.evaluate(() => window.eventSocket.close()); await read.reached();
      await page.focus("#tree"); await page.keyboard.press("ArrowDown"); await picked(file(2));
      read.release();
      assert.ok(await kept(file(2)), "the newer selection is saved");
      await picked(file(2));
    });
    await test("AC-58 F2 follows the file after a sibling appears and disappears above it", async () => {
      const root = `${dir}/changing`, app = `${root}/app.py`, sibling = `${root}/aaa.txt`;
      fs.mkdirSync(root);
      fs.writeFileSync(app, "app");
      fs.writeFileSync(`${root}/next.py`, "next");
      await focus("race-rename-shift", root, []);
      await row(app).click();
      const f2 = async () => {
        await page.focus("#tree"); await page.keyboard.press("F2");
        assert.equal(await page.locator(".inline-edit.on input").inputValue(), "app.py");
        await page.keyboard.press("Escape");
      };
      fs.writeFileSync(sibling, "a");
      await row(sibling).waitFor();
      await f2();
      await row(app).click();
      fs.unlinkSync(sibling);
      await row(sibling).waitFor({ state: "detached" });
      await f2();
    });
    await test("AC-55 after reload the first arrow moves from the selection without losing the scroll", async () => {
      await focus("race-arrow", tall, [line(0)], "", { scroll: 154, selected: [line(12)] });
      await picked(line(12));
      await page.reload();
      await page.waitForFunction(() => document.querySelector("#tree")?.scrollTop === 154);
      await page.focus("#tree"); await page.keyboard.press("ArrowDown");
      await picked(line(13));
      assert.equal(await page.locator("#tree").evaluate((t) => t.scrollTop), 154);
    });
    await test("AC-55 a silent host at load restores the cursor and scroll when the root returns", async () => {
      const ls = "**/fb/api/ls?*";
      await page.route(ls, (r) => r.abort());
      await focus("race-unread-root", tall, [line(0)], "", { scroll: 154, selected: [line(12)] });
      await page.locator("#tree .note", { hasText: "⚠" }).waitFor();
      await page.unroute(ls);
      await hear("rescan", {});
      await picked(line(12));
      await page.focus("#tree"); await page.keyboard.press("ArrowUp");
      await picked(line(11));
      assert.equal(await page.locator("#tree").evaluate((t) => t.scrollTop), 154);
    });
    await test("AC-71 a reconnect with a newer selection in the same folder moves the cursor too", async (hold) => {
      const key = wsKey("race-new-selection"), read = hold();
      await focus("race-new-selection", tall, [line(0)], "", { selected: [line(1)] });
      await picked(line(1));
      await page.route("**/fb/api/workspace?*", async (r) => {
        if (r.request().method() === "GET") await read.hold();
        await r.continue();
      });
      await page.evaluate(() => window.eventSocket.close()); await read.reached();
      const body = { ...await workspace(key), selected: [line(12)], scroll: 154 };
      assert.equal((await fetch(workspaceUrl(key), { method: "PUT", headers, body: JSON.stringify(body) })).status, 200);
      read.release();
      await picked(line(12));
      await page.focus("#tree"); await page.keyboard.press("ArrowDown");
      await picked(line(13));
      assert.equal(await page.locator("#tree").evaluate((t) => t.scrollTop), 154);
    });
    await test("AC-55 with tabs open, a load brings back the tree's scroll, or shows the selected row", async () => {
      await focus("race-scroll", tall, [line(0)], "", { scroll: 154 });
      await page.waitForFunction(() => document.querySelector("#app.has-tabs #tree")?.scrollTop === 154);
      await focus("race-selected", tall, [line(0)], "", { selected: [line(31)] });
      await page.waitForFunction((sel) => {
        const t = document.querySelector("#app.has-tabs #tree")?.getBoundingClientRect(), r = document.querySelector(sel)?.getBoundingClientRect();
        return t && r && r.top >= t.top - 1 && r.bottom <= t.bottom + 1;
      }, `#tree .row.sel[data-p="${line(31)}"]`);
    });
    // a pane of two folders, one in the other, whose tree still waits for the outer one's rows
    const nest = `${dir}/nest`, deep = `${nest}/deep`, was = `${dir}/crlf.py`, now = `${dir}/close.py`, slow = "**/fb/api/ls?*";
    const kept = async (key) => { const w = await workspace(wsKey(key)); return [w.expanded.toSorted(), w.selected, w.tabs.map((t) => t.path)]; };
    const opening = async (key, hold) => {
      const g = hold();
      await page.route(slow, async (r) => { if (new URL(r.request().url()).searchParams.get("path") === nest) await g.hold(); await r.continue(); });
      await focus(key, dir, [was], "", { expanded: [nest, deep], selected: [was] }); await g.reached();
      return g;
    };
    const isOpen = (p) => page.locator(`#tree .row[data-p="${p}"] .chev.open`);
    await test("AC-55 the first arrow after a nested folder recovers starts at its selected file", async () => {
      for (const name of ["one", "two"]) fs.writeFileSync(`${deep}/${name}`, "x");
      await page.route(slow, (r) => new URL(r.request().url()).searchParams.get("path") === nest ? r.abort() : r.continue());
      await focus("race-unread-selected", dir, [], "", { expanded: [nest, deep], selected: [`${deep}/one`] });
      await page.locator("#tree .note", { hasText: "⚠" }).waitFor();
      await page.unroute(slow);
      await hear("fs-change", { dirs: [nest], files: [], moved: [] });
      await picked(`${deep}/one`);
      await page.focus("#tree"); await page.keyboard.press("ArrowDown");
      await picked(`${deep}/two`);
    });
    await test("AC-55 a failed parent listing keeps nested folders through a save until a successful refresh", async () => {
      const key = "race-unread";
      await page.route(slow, (r) => new URL(r.request().url()).searchParams.get("path") === nest
        ? r.fulfill({ json: { status: "error", error: "offline", gen: 0, writable: false, total: 0, entries: [] } }) : r.continue());
      await focus(key, dir, [], "", { expanded: [nest, deep] });
      await page.locator("#tree .note", { hasText: "offline" }).waitFor();
      await row(now).click();
      assert.ok(await until(async () => (await kept(key))[1][0] === now, LIMIT));
      assert.deepEqual((await kept(key))[0], [nest, deep]);
      await page.unroute(slow);
      await hear("fs-change", { dirs: [nest], files: [], moved: [] });
      await isOpen(deep).waitFor();
    });
    await test("AC-55 what is opened and refreshed while the tree still opens its folders is saved with all of them and the tabs", async (hold) => {
      const listing = await opening("race-restore", hold), whole = JSON.stringify([[nest, deep], [now], [was, now]]);
      await row(now).click();
      assert.ok(await until(async () => JSON.stringify(await kept("race-restore")) === whole, LIMIT), JSON.stringify(await kept("race-restore")));
      await page.click("#refresh");
      listing.release(); await isOpen(deep).waitFor(); await picked(now);
      await page.waitForTimeout(500);                 // a write would come after 300 ms
      assert.equal(JSON.stringify(await kept("race-restore")), whole);
    });
    await test("AC-55 another page's newer state replaces the one the tree is still bringing back", async (hold) => {
      const listing = await opening("race-two-pages", hold), key = wsKey("race-two-pages");
      const read = page.waitForResponse((r) => r.url().includes("/fb/api/workspace?") && r.request().method() === "GET");
      const r = await fetch(workspaceUrl(key), { method: "PUT", headers, body: JSON.stringify({ ...await workspace(key), expanded: [nest] }) });
      assert.equal(r.status, 200);
      await (await read).finished();
      listing.release(); await row(deep).waitFor();
      await row(now).click();
      assert.ok(await until(async () => (await kept("race-two-pages"))[1][0] === now, LIMIT));
      assert.deepEqual([await isOpen(deep).count(), (await kept("race-two-pages"))[0]], [0, [nest]]);
    });
    await hostRaces({ page, test, focus, text, edit, saved, toasted, hear, dir });
    check("races: no uncaught page errors", errors.length === 0, errors.join("; "));
  } finally { await page.close(); }   // its folder goes with the sandbox: removed here, the next part's tree would move under it
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const { chromium } = await import(process.env.PLAYWRIGHT_CORE ?? "playwright-core");
  const browser = await chromium.launch(NO_SIGNALS);
  try {
    const context = await browser.newContext({ viewport: { width: 520, height: 900 } }), page = await context.newPage();
    const secret = await signIn(page);
    await page.close();
    await panelRaces(context, secret);
  } finally { await browser.close(); await cleanup(); }
  process.exit(results.length && results.every(Boolean) ? 0 : 1);
}
