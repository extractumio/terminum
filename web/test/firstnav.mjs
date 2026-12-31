// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// The first navigation of each new WebKit page, made before a suite has the page (terminum-lifecycle.md AC-201).
//
// terminumd sends Cross-Origin-Opener-Policy (terminum.md AC-09), so WebKit moves a new page's first navigation to
// another web process once the document's answer has come. On Linux it now and then cancels that navigation by itself
// (WebKit bug 325840): the page stays at about:blank and Playwright waits until its timeout. From one page of
// terminumd to another, under the same policy, no later navigation measured moved again. So the first one goes to
// terminumd's icon, and only it is repeated: a suite's own navigations and their failures are as Playwright makes them.
// Not by a route that holds the document's request: WebKit crashes now and then when the route goes.

const TRIES = 3, TIMEOUT = 10000;

async function spendFirst(page, icon) {
  for (let attempt = 1; ; attempt++) {
    try {
      await page.goto(icon, { timeout: TIMEOUT });
      return page;
    } catch (e) {
      if (e.name !== "TimeoutError") throw e;
      console.error(`A new WebKit page's first navigation did not end in ${TIMEOUT / 1000} s, at ${page.url()} (${attempt} of ${TRIES})`);
      if (attempt === TRIES) throw e;
    }
  }
}

/** `browser`, each new page of its contexts opened once on the terminumd at `base`; another engine's is left as it is. */
export function spendFirstNavigations(browser, base) {
  if (browser.browserType().name() !== "webkit") return browser;
  const newContext = browser.newContext.bind(browser);
  browser.newContext = async (options) => {
    const context = await newContext(options), newPage = context.newPage.bind(context);
    context.newPage = async () => spendFirst(await newPage(), `${base}/favicon.svg`);
    return context;
  };
  return browser;
}
