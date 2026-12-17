// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// AC-225. The same popover can contain both an active alert and an unread recovery.
import { check, runningIn } from "./check.mjs";
import { drawn, LIGHT, openPage, shot, SIZES, THEME } from "./fake.mjs";
import { INCIDENT, DATE, HOLD } from "./e2e_supervisor_fixtures.mjs";

async function incidentRecovery(page, suffix, phone) {
  const recovered = { ...INCIDENT, headline: "Monitoring restored", closed_at: DATE, resolved: true,
    happened: "Supervisor went at least 30 seconds without a monitoring update. Project status may have been out of date.", needed: "No action needed.", no_answer: "" };
  const active = { ...INCIDENT, id: 41, project: "web", project_name: "Web service",
    held: HOLD.label, needed: "Keep or release the hold.", holds: [HOLD] };
  let items = [recovered, active];
  const feed = "**/api/supervisor/incidents";
  const send = (route) => route.fulfill({ json: items });
  const refresh = () => page.evaluate(() => dispatchEvent(new Event("pageshow")));
  await page.route(feed, send);
  try {
    await refresh();
    const bar = page.locator(".incident-bar:popover-open"), cards = bar.locator("article");
    const status = bar.locator(".incident-resolved");
    await status.waitFor({ timeout: 5000 });
    const color = (node) => node.evaluate((el) => getComputedStyle(el).backgroundColor);
    const red = await bar.evaluate((node) => {
      const probe = document.createElement("span");
      probe.style.backgroundColor = "var(--danger-fill)";
      node.append(probe);
      const value = getComputedStyle(probe).backgroundColor;
      probe.remove();
      return value;
    });
    check("AC-225 active alert comes first and keeps its hold decisions beside a neutral recovery",
      await cards.first().getAttribute("data-incident") === "41" && await cards.first().getByRole("alert").first().isVisible()
      && await cards.first().getByRole("button", { name: "Release the hold" }).isVisible() && red === await color(cards.first()) && red !== await color(status));
    items = [recovered];
    await refresh();
    await bar.locator('[data-incident="41"]').waitFor({ state: "detached" });
    const key = status.getByRole("button", { name: "Mark as read" });
    await key.focus();
    check("AC-225 recovery has a neutral backdrop, readable status and reachable key",
      await color(bar) !== red && await status.getByRole("status").isVisible()
      && await key.evaluate((el, touch) => el === document.activeElement && (!touch || el.offsetHeight >= 44), phone)
      && await bar.evaluate((el) => el.scrollWidth <= el.clientWidth && el.scrollHeight <= el.clientHeight));
    await shot(page, `incident-restored-${suffix}`);
  } finally { await page.unroute(feed, send); }
}

export async function webIncidentRecovery(browser, engine) {
  for (const [size, device] of SIZES) {
    runningIn(`${engine} ${size}`);
    const theme = device.hasTouch ? LIGHT : THEME;
    const f = await openPage(browser, { device, secret: "a".repeat(64), stored: "a".repeat(64), hook(m, say) {
      if (m.t === "sub") say({ t: "theme", sid: m.id, theme });
    } });
    try {
      await drawn(f.page);
      await incidentRecovery(f.page, `${engine}-${device.hasTouch ? "phone" : "wide"}`, device.hasTouch);
      check("AC-225 no page errors", !f.errors.length, f.errors.join("\n"));
    } finally { await f.close(); }
  }
}
