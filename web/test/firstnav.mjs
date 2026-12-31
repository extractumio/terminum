// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// The first navigation of each new WebKit page, kept from being lost (terminum-lifecycle.md AC-201).
//
// terminumd sends Cross-Origin-Opener-Policy (terminum.md AC-09), so WebKit moves a new page's first navigation to
// another web process once the document's answer has come. On Linux, under load more often, a late message of the first
// process then cancels it: the page stays at about:blank, and Playwright waits until its timeout (WebKit bug 325840).
// Held until Playwright has heard of it, the document's request leaves after that message, so its answer cannot come
// before. Nothing is opened twice: a document terminumd does not answer still fails the check.

const BLANK = "about:blank";
const letGo = (route) => route.fallback();   // to the suite's own routes, else to terminumd

function holdFirst(page) {
  const goto = page.goto.bind(page);
  page.goto = async (url, options = {}) => {
    if (page.url() !== BLANK) return goto(url, options);   // it has its process: WebKit moves it no more
    const { waitUntil = "load", ...rest } = options, { href } = new URL(url), theDocument = (asked) => asked.href === href;
    await page.route(theDocument, letGo);
    let response;
    try {
      response = await goto(url, { ...rest, waitUntil: "commit" });
    } finally {
      // after the commit alone: WebKit crashes when interception ends while the navigation moves
      await page.unroute(theDocument, letGo).catch(() => {});   // a page closed meanwhile: the navigation's own error is said
    }
    if (waitUntil !== "commit") await page.waitForLoadState(waitUntil, rest);
    return response;
  };
  return page;
}

/** `browser`, the first navigation of every page its suites open held as above; another engine's is left as it is. */
export function holdFirstNavigations(browser) {
  if (browser.browserType().name() !== "webkit") return browser;
  const newContext = browser.newContext.bind(browser);
  browser.newContext = async (options) => {
    const context = await newContext(options), newPage = context.newPage.bind(context);
    context.newPage = async () => holdFirst(await newPage());
    return context;
  };
  return browser;
}
