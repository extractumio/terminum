// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// AC-227, AC-229: the Critical line section of the Supervisor tab, already open.
import { check } from "./check.mjs";
import { shot } from "./fake.mjs";

export async function criticalLine(page, panel, calls, suffix, phone) {
  const line = panel.locator('[data-section="Critical line"]');
  const test = line.getByRole("button", { name: "Send a test alert" });
  await test.waitFor();
  check("AC-227 the critical line names shared settings and starts without a channel",
    await test.isDisabled() && await line.getByText("Delivery settings apply to every project.").isVisible()
    && await line.getByLabel("Quiet hours start").inputValue() === "23:00"
    && await line.getByLabel("First repeat, minutes").inputValue() === "10");
  await shot(page, `supervisor-critical-line-${suffix}`);
  const paths = line.getByLabel("Channel executables", { exact: false });
  await paths.fill("/opt/example/channel-one\n/opt/example/channel-two");
  const saveLine = line.getByRole("button", { name: "Save line settings" });
  await saveLine.click();
  await line.getByText("Critical line settings saved.").waitFor();
  check("AC-227 the line saves ordered channels separately from project settings",
    calls.find(({ method, suffix }) => method === "PUT" && suffix === "/line").body.settings.channels.join(",")
      === "/opt/example/channel-one,/opt/example/channel-two" && await saveLine.evaluate((node) => node === document.activeElement));
  await line.getByLabel("Saved channel to test").selectOption("1");
  await test.click();
  await line.getByText("Exit status 17.").waitFor();
  await test.click();
  await line.getByText("The command accepted the test alert.", { exact: false }).waitFor();
  check("AC-229 the tab reports both outcomes for the selected saved channel",
    calls.filter(({ suffix }) => suffix === "/line/test").every(({ body }) => body.channel === 1 && body.revision === 1));
  await shot(page, `supervisor-line-result-${suffix}`);
  check("AC-229 the line controls fit and have touch-size buttons on a phone",
    await line.locator("button").evaluateAll((buttons, touch) => buttons.every((key) => {
      const box = key.getBoundingClientRect();
      return box.left >= 0 && box.right <= innerWidth && (!touch || (box.width >= 40 && box.height >= 40));
    }), phone));
}
