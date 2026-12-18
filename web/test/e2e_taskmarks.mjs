// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// AC-113. A busy session leaves room for its title. Every linked task still opens.
import { check, runningIn } from "./check.mjs";
import { drawn, fakeBoard, group, item, LIGHT, openPage, ORIGIN, shot, SIZES } from "./fake.mjs";

const host = "devbox.example";
const id = "tmux:devbox.example:default:%4";
const tasks = Array.from({ length: 7 }, (_, i) => `TEST-${1000 + i}`);
const layout = [group(host, [
  item("tmux:devbox.example:default:%1", "Review the latest changes", { host, manager: true }),
  item(id, "A session title that should stay readable even with seven tasks", { host, manager: true, index: "4", agent: "claude", window: "@4" }),
], { host, state: "attached", session: "terminum", server: host + ":default" })];
const project = { id: "p1", name: "API service", color: 2, host, members: layout[0].items.map((it) => it.id) };
const marks = (ids) => ({ t: "taskmarks", marks: { [id]: ids }, reports: { sessions: { [id]: ["R-1"] } }, counts: {}, lines: [] });
const row = `#sessions .item[data-id="${id}"]`;
const more = row + " .taskmore";
const choices = '#rowmenu button[data-action="task"]';

async function measure(page, width) {
  return page.evaluate(async ([selector, w]) => {
    if (w) document.documentElement.style.setProperty("--nav-w", w + "px");
    await new Promise((ok) => requestAnimationFrame(() => requestAnimationFrame(ok)));
    const list = document.querySelector("#sessions"), r = document.querySelector(selector);
    const visible = (el) => getComputedStyle(el).visibility === "visible";
    const ids = [...r.querySelectorAll(".tasktitle .taskmark")].filter(visible).map((el) => el.textContent);
    const m = r.querySelector(".taskmore"), head = r.querySelector(".head");
    return { ids, more: visible(m) ? m.textContent : "", title: r.querySelector(".t").clientWidth,
      fits: list.scrollWidth === list.clientWidth && head.scrollWidth === head.clientWidth,
      report: r.querySelector(".reportmark")?.textContent };
  }, [row, width]);
}

export async function webTaskMarks(browser, name) {
  for (const [size, device] of SIZES) {
    runningIn(`${name} ${size}`);
    const f = await openPage(browser, { device, layout, hook(m, say) {
      if (device.hasTouch && m.t === "sub") say({ t: "theme", sid: m.id, theme: LIGHT });
    } });
    const { page, say } = f;
    page.setDefaultTimeout(5000);
    await drawn(page);
    say({ t: "projects", items: [project] });
    say(marks(tasks));
    if (device.hasTouch) await page.click("#navbtn");
    await page.waitForSelector(more);
    for (const width of device.hasTouch ? [null] : [464, 200, 300, 640]) {
      const r = await measure(page, width);
      const n = r.ids.length;
      check(`AC-113 ${width ? width + "px" : "phone"} fits the title, report and up to three tasks`,
        r.fits && r.title >= 25 && r.report === "1" && n <= 3 && (width !== 640 || n === 3)
        && r.ids.join() === tasks.slice(0, n).join() && r.more === `+${tasks.length - n}`, JSON.stringify(r));
      if (!width || width === 464) await shot(page, `tasks-${name}-${size}`);
    }
    const shown = (await measure(page)).ids.length;
    if (device.hasTouch) await page.focus(more);
    else {
      await page.focus(row);
      for (let i = 0; i <= shown; i++) await page.keyboard.press("Tab");
      check("AC-113 Tab reaches +N after the visible IDs", await page.locator(more).evaluate((m) => m === document.activeElement));
    }
    await page.keyboard.press("Enter");
    await page.waitForSelector(choices);
    check("AC-113 the menu contains exactly the remaining tasks", (await page.locator(choices).allTextContents()).join() === tasks.slice(shown).join());
    check("AC-113 +N is expanded", await page.getAttribute(more, "aria-expanded") === "true");
    await shot(page, `tasks-menu-${name}-${size}`);
    await page.keyboard.press("Escape");
    await page.waitForSelector(more + '[aria-expanded="false"]');
    check("AC-113 Escape keeps the selected session", !await page.isVisible("#rowmenu") && !await page.isVisible(row + ".on") && (!device.hasTouch || await page.isVisible("#app.nav-open")));
    say(marks(["API-1"]));
    await page.waitForSelector(row + " .tasktitle .taskmark:visible");
    await page.waitForSelector(more, { state: "hidden" });
    check("AC-113 removing links clears the count", (await measure(page)).ids.join() === "API-1");
    if (!device.hasTouch) {
      say(marks(Array.from({ length: 11 }, (_, i) => "TEST-" + (1000 + i))));
      await page.waitForSelector(more);
      const wide = await measure(page, 640), small = await measure(page, 300), again = await measure(page, 640);
      check("AC-113 +N fits across a digit change", wide.more === "+8" && small.more === "+11" && small.fits && again.more === wide.more);
    }
    say(marks(tasks));
    await page.waitForFunction((s) => document.querySelector(s)?.dataset.total === "7", row + " .tasktitle");
    await page[device.hasTouch ? "tap" : "click"](more);
    await page.route("**/kanban/TEST-*", (r) => r.fulfill({ contentType: "text/html", body: "Task" }));
    await page.locator(choices).last().click();
    await page.waitForURL("**/kanban/TEST-1006");
    check("AC-113 a hidden task opens on the board", page.url().endsWith("/kanban/TEST-1006") && !f.errors.length, f.errors.join());
    await f.close();
    if (!device.hasTouch) await boardMarks(browser, device);
  }
}

// On the board, a task on the overflow menu uses the same in-page opener as a visible ID.
async function boardMarks(browser, device) {
  const f = await openPage(browser, { device, layout, secret: "a".repeat(64), stored: "a".repeat(64) });
  const { page, say } = f;
  page.setDefaultTimeout(5000);
  await drawn(page);
  await fakeBoard(page, { meta: () => ({ projects: [project], agents: [], users: [], sessions: [], hosts: [], theme: LIGHT }),
    tasks: () => [], counts: { TODO: 0, "IN PROGRESS": 0, "WAIT FOR HUMAN": 0, FAILED: 0, DONE: 0 } });
  await page.goto(ORIGIN + "/kanban/");
  await page.waitForFunction(() => document.body.dataset.socket === "open");
  const many = Array.from({ length: 60 }, (_, i) => `API-${i + 1}`);
  say(marks(many));
  await page.click(more);
  const last = page.locator(choices).last();
  await last.scrollIntoViewIfNeeded();
  const inside = await last.evaluate((e) => e.getBoundingClientRect().bottom <= innerHeight);
  check("AC-113 a long menu scrolls to the final task inside the viewport", inside && await last.textContent() === "API-60");
  await page.route("**/api/tasks/API-60", (r) => r.fulfill({ json: { id: "API-60", title: "Test", project: "p1",
    status: "TODO", severity: "P2", text: "", owner: "human", history: [], children: [], files: [],
    owner_name: "Alex", created_at: 1794435120, updated_at: 1794435120, uid: "abfed14f", text_rev: 1, subtasks: 0, subtasks_done: 0 } }));
  const sockets = f.sockets.length;
  await last.click();
  await page.waitForSelector("#taskbox[open]");
  check("AC-113 on the board a hidden task opens in place", page.url().endsWith("/kanban/API-60") && !f.errors.length && f.sockets.length === sockets, f.errors.join());
  await f.close();
}
