// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
import test from "node:test";
import assert from "node:assert/strict";
import { holdFirstNavigations } from "./firstnav.mjs";

const BOARD = "http://127.0.0.1:1/kanban/?project=example";

/** A browser that writes down what is asked of its one page, in order; `goto` plays WebKit's side. */
function played(engine, goto = async () => {}) {
  const said = [];
  let at = "about:blank";
  const page = {
    url: () => at,
    route: async (which) => { said.push(`hold ${which(new URL(BOARD))} ${which(new URL("http://127.0.0.1:1/style.css"))}`); },
    unroute: async () => { said.push("let go"); },
    goto: async (url, options) => { said.push(`goto ${options.waitUntil}`); await goto(); at = url; return "the response"; },
    waitForLoadState: async (state, options) => { said.push(`wait ${state} ${JSON.stringify(options)}`); },
  };
  const context = { newPage: async () => page };
  return { said, browser: { browserType: () => ({ name: () => engine }), newContext: async () => context } };
}
const opened = async (browser) => (await browser.newContext()).newPage();

test("AC-201: WebKit's first navigation of a page is held for its document alone, let go at the commit, then waited for", async () => {
  const { said, browser } = played("webkit");
  const page = await opened(holdFirstNavigations(browser));
  assert.equal(await page.goto(BOARD, { timeout: 5 }), "the response");
  assert.deepEqual(said, ["hold true false", "goto commit", "let go", 'wait load {"timeout":5}']);
  said.length = 0;
  await page.goto(BOARD, { waitUntil: "domcontentloaded" });
  assert.deepEqual(said, ["goto domcontentloaded"], "a page that has its process is opened as it is");
});

test("AC-201: a first navigation that waits for its commit only waits for no more", async () => {
  const { said, browser } = played("webkit");
  await (await opened(holdFirstNavigations(browser))).goto(BOARD, { waitUntil: "commit" });
  assert.deepEqual(said, ["hold true false", "goto commit", "let go"]);
});

test("AC-201: a document never answered fails the check, let go and not opened again unseen", async () => {
  const stalled = Object.assign(new Error("stalled"), { name: "TimeoutError" });
  const { said, browser } = played("webkit", async () => { throw stalled; });
  const page = await opened(holdFirstNavigations(browser));
  await assert.rejects(page.goto(BOARD), stalled);
  assert.deepEqual(said, ["hold true false", "goto commit", "let go"]);
  await assert.rejects(page.goto(BOARD), stalled);
  assert.equal(said.length, 6, "asked again by the suite, it is still the page's first and held");
});

test("AC-201: Chromium's pages are left as they are", async () => {
  const { said, browser } = played("chromium");
  await (await opened(holdFirstNavigations(browser))).goto(BOARD, { waitUntil: "load" });
  assert.deepEqual(said, ["goto load"]);
});
