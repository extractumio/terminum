// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// AC-311. Hub's reader shares the space remaining beside a docked attachment.
import { checkBand } from "./splitband.mjs";
import fs from "node:fs";
import { check, runningIn } from "./check.mjs";
import { openPage, ORIGIN, THEME, SIZES } from "./fake.mjs";

export async function webHubSplit(browser, name) {
  for (const [size, device] of SIZES) {
    runningIn(name + " " + size);
    const f = await openPage(browser, { device });
    const { page } = f;
    try {
      await page.route(ORIGIN + "/hub/", (r) => r.fulfill({ contentType: "text/html",
        body: fs.readFileSync(new URL("../static/hub.html", import.meta.url), "utf8").replace("__BUILD__", "test") }));
      await page.route("**/api/hub/theme", (r) => r.fulfill({ json: { theme: THEME } }));
      await page.route("**/api/hub", (r) => r.fulfill({ json: { items: [], sources: [], total: 0 } }));
      await page.goto(ORIGIN + "/hub/");
      await page.waitForSelector("#hubviews button");
      const grip = page.locator("#hubgrip");
      const measure = () => page.evaluate(() => {
        const width = (sel) => document.querySelector(sel).getBoundingClientRect().width;
        return { list: width(".hub-list"), reader: width("#reader"), file: width("#preview"), grip: width("#hubgrip") };
      });
      if (device.isMobile) {
        const phone = await measure();
        check("AC-311 the Inbox fills a phone with no separator", phone.list === 390 && !phone.reader && !phone.grip, JSON.stringify(phone));
        continue;
      }
      const drag = async (delta) => {
        const b = await grip.boundingBox();
        const x = b.x + b.width / 2, y = b.y + b.height / 2;
        await page.mouse.move(x, y);
        await page.mouse.down();
        await page.mouse.move(x + delta, y, { steps: 6 });
        await page.mouse.up();
      };
      await checkBand(page, "#hubgrip", "AC-311");
      const equal = await measure(), available = device.viewport.width - equal.grip;
      const half = available / 2, expanded = half + 140, share = expanded / available;
      check("AC-311 the default is half each", equal.reader === half && equal.list === half && equal.grip === 12, JSON.stringify(equal));
      await drag(-140);
      check("AC-311 drag left expands the reader", (await measure()).reader === expanded);
      await page.reload();
      await page.waitForSelector("#hubgrip[aria-valuenow]");
      check("AC-311 reload restores the split", (await measure()).reader === expanded);
      await page.locator("#preview").evaluate((e) => { e.hidden = false; });
      await page.waitForFunction((share) => {
        const width = (id) => document.getElementById(id).getBoundingClientRect().width;
        return Math.abs(width("reader") / (width("hubpanes") - width("hubgrip")) - share) < 0.001;
      }, share);
      const file = await measure();
      check("AC-311 the preview leaves the same ratio", file.file > 0 && Math.abs(file.reader / (file.list + file.reader) - share) < 0.001, JSON.stringify(file));
      await page.locator("#preview").evaluate((e) => { e.hidden = true; });
      await page.setViewportSize({ width: 390, height: 844 });
      check("AC-311 collapsing the page hides the grip", !await grip.isVisible());
      await page.setViewportSize(device.viewport);
      await page.waitForFunction((px) => document.getElementById("hubgrip").getAttribute("aria-valuenow") === String(px), expanded);
      await grip.press("ArrowRight");
      check("AC-311 arrow keys resize the reader", (await measure()).reader === expanded - 16);
      await drag(560);
      check("AC-311 drag stops before losing the reader", (await measure()).reader === 300);
      await drag(-1050);
      check("AC-311 drag stops before losing the Inbox", (await measure()).list === 280);
      await grip.dblclick();
      check("AC-311 double click restores half", (await measure()).reader === half);
    } finally {
      check("AC-311 no page errors", !f.errors.length, f.errors.join("; "));
      await f.close();
    }
  }
}
