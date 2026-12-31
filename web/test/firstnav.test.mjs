// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
import test from "node:test";
import assert from "node:assert/strict";
import { spendFirstNavigations } from "./firstnav.mjs";

const BASE = "http://127.0.0.1:1", ICON = `${BASE}/favicon.svg`;
const lost = () => Object.assign(new Error("stalled"), { name: "TimeoutError" });

/** A new page of `engine` whose navigations end by `ends` in turn (an error: fails so), then well; `opened`: what it was asked to open; `given`: with which options. */
function made(engine, ...ends) {
  const opened = [], given = [];
  const page = {
    url: () => "about:blank",
    goto: async (url, options) => { opened.push(url); given.push(options); const e = ends.shift(); if (e) throw e; return "the response"; },
  };
  const browser = spendFirstNavigations({ browserType: () => ({ name: () => engine }), newContext: async () => ({ newPage: async () => page }) }, BASE);
  return { opened, given, newPage: async () => (await browser.newContext()).newPage() };
}

test("AC-201: a new WebKit page opens terminumd's icon before a suite has it; the suite's navigations are its own", async () => {
  const { opened, newPage } = made("webkit"), page = await newPage();
  assert.deepEqual(opened, [ICON]);
  assert.equal(await page.goto(`${BASE}/kanban/`), "the response");
  assert.deepEqual(opened, [ICON, `${BASE}/kanban/`]);
});

test("AC-201: a first navigation that does not end is said and made again, three times at most", async (t) => {
  const said = t.mock.method(console, "error", () => {}).mock;
  const once = made("webkit", lost());
  await once.newPage();
  assert.deepEqual(once.opened, [ICON, ICON]);
  assert.deepEqual(said.calls.map((c) => c.arguments[0]), ["A new WebKit page's first navigation did not end in 10 s, at about:blank (1 of 3)"]);
  const never = made("webkit", lost(), lost(), lost());
  await assert.rejects(never.newPage(), /stalled/);
  assert.deepEqual(never.opened, [ICON, ICON, ICON]);
  assert.deepEqual(never.given, Array(3).fill({ timeout: 10000 }), "the time the line says");
  assert.equal(said.callCount(), 4);
});

test("AC-201: a first navigation that fails otherwise, and a suite's own that does not end, are not repeated", async () => {
  const refused = made("webkit", new Error("Provisional navigation canceled."));
  await assert.rejects(refused.newPage(), /canceled/);
  assert.equal(refused.opened.length, 1);
  const { opened, newPage } = made("webkit", null, lost()), page = await newPage();
  await assert.rejects(page.goto(`${BASE}/kanban/`), /stalled/);
  assert.deepEqual(opened, [ICON, `${BASE}/kanban/`]);
});

test("AC-201: Chromium's pages are left as they are", async () => {
  const { opened, newPage } = made("chromium");
  await newPage();
  assert.deepEqual(opened, []);
});
