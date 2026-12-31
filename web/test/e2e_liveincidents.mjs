// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// AC-224–226, AC-165: a real watchdog signal and owner keys on a private terminumd.
import path from "node:path";
import { boardKit, intoStore } from "./boardkit.mjs";
import { spendFirstNavigations } from "./firstnav.mjs";
import { check, playwright, until } from "./check.mjs";
import { NO_SIGNALS } from "../../ui/test/process-stop.mjs";

const FEED = "/api/supervisor/incidents";
const BAR = ".incident-bar:popover-open";

export async function liveIncidents(page, opts) {
  const { base, app, signIn, shots } = opts;
  const { j, open } = boardKit(page, opts);
  const made = await j("/api/task-projects", "POST", { name: "Incident drill" });
  if (!made.id) throw new Error(made.error);
  const project = made.id;
  const api = `/api/task-projects/${project}/supervisor`;
  const ordinary = await j("/api/tasks", "POST", { project, title: "Ordinary waiting task" });
  const moved = await j(`/api/tasks/${ordinary.id}`, "PATCH", { status: "WAIT FOR HUMAN" });
  if (moved.code !== 200) throw new Error(moved.error);
  await open(`?project=${project}`);

  const wideName = page.context().browser().browserType().name();
  const phoneName = wideName === "chromium" ? "webkit" : "chromium";
  const pw = await playwright();
  const other = spendFirstNavigations(await pw[phoneName].launch(NO_SIGNALS), base);
  const filesContext = await page.context().browser().newContext();
  try {
    const context = await other.newContext({ viewport: { width: 390, height: 844 }, hasTouch: true,
      isMobile: phoneName === "chromium", reducedMotion: "reduce" });
    const phone = await context.newPage();
    await signIn(phone);
    await phone.goto(`${base}/kanban/?project=${project}`, { waitUntil: "domcontentloaded" });
    await phone.locator("#newtask").click();
    await phone.locator("#newtitle").fill("Draft beside the drill");
    const signInPage = await filesContext.newPage();
    await signIn(signInPage);
    await signInPage.close();
    const files = await filesContext.newPage();
    // Observe the browser's opened socket, including any reconnect. Playwright's
    // websocket event alone reports an attempt before the upgrade succeeds.
    await files.addInitScript((feed) => {
      const watches = [];
      window.incidentWatches = watches;
      window.WebSocket = new Proxy(WebSocket, {
        construct(target, args) {
          const socket = Reflect.construct(target, args);
          if (new URL(socket.url).pathname === feed) {
            const state = { open: false, closed: false, changes: 0, other: 0 };
            watches.push(state);
            socket.addEventListener("open", () => { state.open = true; });
            socket.addEventListener("message", ({ data }) => { if (data === "changed") state.changes++; else state.other++; });
            socket.addEventListener("close", () => { state.closed = true; });
          }
          return socket;
        },
      });
    }, `${FEED}/watch`);
    await files.goto(`${base}/fb/`, { waitUntil: "domcontentloaded" });
    await files.waitForFunction(() => window.incidentWatches.some((w) => w.open && !w.closed));
    await files.waitForLoadState("networkidle", { timeout: 5000 });
    check("AC-225 the wake-up socket leaves standalone Files free to settle", true);
    await j(api, "PUT", { enabled: true });
    if (!await until(async () => Boolean((await j(api)).last_ok), 30000)) throw new Error("The drill's collector did not start.");

    const start = Date.now();
    // A quiet beat writes nothing (AC-217): a journal change makes the stalled collector try its commit.
    intoStore(app, `CREATE TRIGGER stall_incident_collector BEFORE UPDATE OF cursor ON project_supervisor
      WHEN NEW.project = '${project}' BEGIN SELECT RAISE(ABORT, 'test collector stopped'); END;
      INSERT INTO supervisor_changes (project, source, source_id) VALUES ('${project}', 'tasks', 'stall-drill');`);
    await Promise.all([page, phone, files].map((p) => p.locator(BAR).getByText("Incident drill", { exact: false })
      .waitFor({ timeout: 60000 })));
    check("AC-225 the live Incident level bar reached both signed-in browsers and standalone Files within one minute",
      Date.now() - start < 60000, `${Math.round((Date.now() - start) / 1000)} seconds · ${wideName} and ${phoneName}`);

    await page.locator('#colswitch button[data-status="WAIT FOR HUMAN"]').click();
    const watches = () => files.evaluate(() => window.incidentWatches);
    const notified = await until(async () => (await watches()).some((w) => w.changes && !w.closed), 5000);
    const frames = await watches();
    check("AC-225 the signed-in wake-up socket carries only a change notification",
      notified && frames.every((w) => w.other === 0), JSON.stringify(frames));

    const pinned = page.locator('.col[data-status="WAIT FOR HUMAN"] .cards > :first-child .incident-card');
    const id = await pinned.getAttribute("data-incident");
    const timeline = `${FEED}/${id}`;
    check("AC-225 the incident is pinned before an ordinary waiting task",
      Boolean(id) && await page.locator('.col[data-status="WAIT FOR HUMAN"] .cards > .card').count() === 1);
    const material = page.locator(BAR).locator(`[data-incident="${id}"]`);
    check("AC-225 fixed words give the measured failure, hold, requested action and disposition in order",
      /Monitoring delayed.*at least \d+ seconds without a monitoring update.*Project status may be out of date.*investigate/s.test(await material.innerText()));

    const reportLink = material.getByRole("link", { name: /^View report / });
    const report = new URL(await reportLink.getAttribute("href"), base).searchParams.get("report");
    const readReport = () => j(`/api/reports/${encodeURIComponent(report)}`);
    const initial = await readReport();
    check("AC-225 the linked report explains the delay before acknowledgment",
      initial.read === false && initial.summary.includes("without a monitoring update"));

    const buttons = phone.locator(BAR).getByRole("button");
    const ink = await phone.locator(BAR).locator(".incident-brief").evaluate((brief) =>
      getComputedStyle(brief).color === getComputedStyle(brief.closest(".incident-bar")).color);
    check("AC-225 the critical text keeps its contrast inside a phone dialog", ink);

    const position = await buttons.evaluateAll((keys) => keys.map((key) => {
      const r = key.getBoundingClientRect();
      return r.width >= 40 && r.height >= 40 && r.left >= 0 && r.right <= innerWidth;
    }));
    check("AC-225 the two phone keys fit in the viewport and each has a touch-size hit area",
      position.length === 2 && position.every(Boolean), JSON.stringify(position));
    check("AC-165 arrival leaves exactly one dialog and keeps the draft's focus",
      await phone.locator("dialog[open]").count() === 1 && await phone.locator("#newtitle").evaluate((f) => f === document.activeElement));
    if (shots) {
      await page.screenshot({ path: path.join(shots, `incident-${wideName}-wide.png`) });
      await phone.screenshot({ path: path.join(shots, `incident-${phoneName}-phone.png`) });
    }

    const unsigned = await fetch(`${base}${timeline}`, { method: "POST",
      headers: { "Content-Type": "application/json" }, body: JSON.stringify({ action: "acknowledge" }) });
    check("AC-226 the unsigned action is refused without an audit entry",
      unsigned.status === 401 && !(await j(timeline)).rows.some((e) => e.actor === "human"));

    const signedOut = await files.evaluate(async () => {
      const r = await fetch("/auth/logout", { method: "POST", headers: { "Content-Type": "application/json" }, body: "{}" });
      dispatchEvent(new Event("pageshow"));
      return r.status;
    });
    await files.locator(BAR).waitFor({ state: "hidden", timeout: 15000 });
    check("AC-226 revoking the Files sign-in closes its wake-up socket and clears the notice",
      signedOut === 204 && await until(async () => (await watches()).every((w) => !w.open || w.closed)),
      "logout HTTP " + signedOut + ", sockets " + JSON.stringify(await watches()));

    // Release the standalone WebKit page before opening another content process.
    await files.close();
    const screen = await page.context().newPage();
    await screen.goto(`${base}${await pinned.getByRole("link", { name: "Timeline" }).getAttribute("href")}`, { waitUntil: "domcontentloaded" });
    const entry = screen.locator(`#incident-${id}`);
    await entry.locator(".incident-events li").filter({ hasText: /Incident level.*without a monitoring update/ }).waitFor();
    check("AC-225 the Supervisor screen opens the same incident's timeline above the scoreboard",
      await entry.isVisible() && await screen.locator("#sv-content > section").first().getByRole("heading", { level: 2 }).textContent() === "Incidents");

    await phone.locator(BAR).getByRole("button", { name: "Snooze 1 hour" }).click();
    const snooze = await until(async () => {
      const primary = await j(timeline);
      const event = primary.rows.find((e) => e.kind === "snoozed");
      return event?.actor === "human" && event.at > 0;
    });
    check("AC-226 phone Snooze records who and when", snooze);
    await Promise.all([page, phone, screen].map((p) => p.locator(BAR).waitFor({ state: "hidden", timeout: 15000 })));
    await page.locator('#colswitch button[data-status="WAIT FOR HUMAN"]').click();
    check("AC-226 Snooze takes the bar off every page, and the pinned card says until when",
      await pinned.getByText(/Repeats snoozed until/).isVisible());
    intoStore(app, `UPDATE supervisor_incidents SET snoozed_until = CAST(strftime('%s', 'now') AS INTEGER) - 1 WHERE id = ${Number(id)}`);
    const back = Date.now();
    await Promise.all([page, phone].map((p) => p.locator(BAR).locator(`[data-incident="${id}"]`).waitFor({ timeout: 30000 })));
    check("AC-226 the bar comes back when the snooze ends", Date.now() - back < 30000, `${Math.round((Date.now() - back) / 1000)} seconds`);
    // AC-225. The same watchdog can recover on either side of the owner's press.
    const recover = async () => {
      intoStore(app, "DROP TRIGGER stall_incident_collector");
      await entry.getByText(/All-clear\. Every linked signal cleared\./).waitFor({ timeout: 30000 });
    };
    const early = wideName === "chromium";
    if (early) {
      const color = () => material.evaluate((node) => getComputedStyle(node).backgroundColor);
      const red = await color();
      await recover();
      await material.getByText("Monitoring restored", { exact: false }).waitFor();
      await screen.locator(BAR).waitFor({ state: "hidden" });
      check("AC-225 unread recovery is neutral and inline on the project screen",
        await color() !== red && await material.getByRole("status").isVisible()
        && await material.getByText(/Cleared .*No action needed/).isVisible()
        && await entry.getByRole("button", { name: "Mark as read" }).isVisible()
        && !/Snooze|No automatic action|No hold in effect/.test(await material.innerText()));
      const review = entry.getByText("Review incident", { exact: true });
      const investigate = entry.getByRole("button", { name: "Investigate now" });
      check("AC-225 recovery keeps diagnostics out of the primary actions", await review.isVisible() && !await investigate.count());
      await review.click();
      check("AC-225 the owner can still investigate a recovery", await investigate.isVisible());
      await review.click();
      if (shots) {
        await Promise.all([
          page.screenshot({ path: path.join(shots, "restored-wide.png") }),
          phone.screenshot({ path: path.join(shots, "restored-phone.png") }),
          screen.screenshot({ path: path.join(shots, "restored-screen.png") }),
        ]);
      }
    }
    await phone.locator(BAR).getByRole("button", { name: early ? "Mark as read" : "Acknowledge" }).click();
    await Promise.all([page, phone, screen].map((p) => p.locator(BAR).waitFor({ state: "hidden", timeout: 15000 })));
    check("AC-276 acknowledging the incident marks its report read", (await readReport()).read === true);
    const owner = (await j(timeline)).rows.filter((e) => e.actor === "human");
    check("AC-226 phone Acknowledge clears the bar across pages and records one owner action",
      owner.map((e) => e.kind).join() === "acknowledged,snoozed" && owner[0].at >= owner[1].at && (early || await pinned.isVisible()));
    check("AC-165 owner actions leave the draft dialog and typed text intact",
      await phone.locator("dialog[open]").count() === 1 && await phone.inputValue("#newtitle") === "Draft beside the drill");
    await phone.keyboard.press("Escape");
    await phone.locator("#newbox").waitFor({ state: "hidden" });
    await phone.locator("#newtask").click();
    check("AC-165 Escape closes just the draft and reopening restores it",
      await phone.locator("dialog[open]").count() === 1 && await phone.inputValue("#newtitle") === "Draft beside the drill");

    if (!early) await recover();
    check("AC-224 collector recovery appends the all-clear to the same timeline and unpins the acknowledged card",
      await entry.isVisible() && await until(async () => !(await pinned.count()), 15000));
    await screen.close();
  } finally {
    const cleanup = await Promise.allSettled([filesContext.close(), other.close(), j(api, "PUT", { enabled: false }),
      j(`/api/tasks/${ordinary.id}`, "PATCH", { status: "DONE" })]);
    // AC-201. A failed page can leave even a recovered drill pinned as unread.
    intoStore(app, `DROP TRIGGER IF EXISTS stall_incident_collector;
      UPDATE supervisor_incidents SET closed_at = coalesce(closed_at, unixepoch()),
        acknowledged_at = coalesce(acknowledged_at, unixepoch()) WHERE project = '${project}';`);
    for (const result of cleanup) {
      if (result.status === "rejected") throw result.reason;
      if (result.value?.code >= 400) throw Error(`Drill cleanup HTTP ${result.value.code}: ${result.value.error}`);
    }
  }
}
