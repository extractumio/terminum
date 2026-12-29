// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
import { check, until } from "./check.mjs";
import { shot } from "./fake.mjs";

export function configFixture(at) {
  let reverted = false;
  let shadowed = [{ detector: "flow.main_red", watches: "a main branch whose checks fail", open: 0 }, { detector: "arch.hotspot", watches: "files changed far more often than others", open: 77 }];
  return {
    reverts(suffix, method) {
      if (suffix !== "/config/7/revert" || method !== "POST") return false;
      reverted = true;
      return true;
    },
    makesLive(suffix, method) {
      const live = method === "POST" && shadowed.find(({ detector }) => suffix === `/detectors/${detector}/live`);
      if (live) shadowed = shadowed.filter((entry) => entry !== live);
      return Boolean(live);
    },
    screen: () => ({
      config_changes: [{ id: 7, check: "the check for “runs that fail without a reason”", at, applied: true, reverted, by_owner: true,
        changed: ["Its limit: over 3 failed runs → over 4 failed runs"], tried: "The check would have reported 5 times instead of 6 times." }],
      sunset: [{ detector: "flow.backlog_growth", removal: true }],
      shadowed,
    }),
  };
}

export async function checkConfiguration(page, suffix) {
  const reports = page.locator("#sv-reports");
  const config = reports.locator("#sv-config-changes");
  await config.locator("summary").focus();
  await config.locator("summary").press("Enter");
  const revert = config.getByRole("button", { name: "Revert change" });
  await revert.focus();
  const replay = await config.getByText(/^Its limit: over 3 failed runs .+ over 4 failed runs$/).isVisible()
    && await config.getByText("The check would have reported 5 times instead of 6 times.", { exact: true }).isVisible();
  const sunset = await config.getByText("flow.backlog_growth · Proposed for removal", { exact: true }).isVisible();
  const dimensions = await revert.evaluate((key) => ({
    focus: key === document.activeElement, fits: document.documentElement.scrollWidth <= innerWidth,
    touch: !("ontouchstart" in window) || key.getBoundingClientRect().height >= 40,
  }));
  check("AC-253 AC-257 configuration history, its undo, and sunset fit the Supervisor screen",
    replay && sunset && Object.values(dimensions).every(Boolean), JSON.stringify({ replay, sunset, ...dimensions }));
  await shot(page, `supervisor-configuration-${suffix}`);
  await revert.press("Enter");
  check("AC-253 one owner key reverts the recorded change",
    await until(() => config.getByText(/^Reverted · by your key/).isVisible()));
  const shadow = reports.locator("#sv-shadowed");
  check("AC-253 the Supervisor screen says how many detectors are in shadow and that they raise no incident",
    await shadow.getByText("2 detectors in shadow: their findings raise no incident", { exact: true }).isVisible());
  await shadow.locator("summary").click();
  const hotspot = shadow.locator("li").filter({ hasText: "arch.hotspot" });
  check("AC-253 a detector's open shadow findings and what it watches stand beside its key",
    await hotspot.getByText("arch.hotspot · files changed far more often than others", { exact: true }).isVisible()
    && await hotspot.getByText("77 findings in shadow: those it finds again are raised once live", { exact: true }).isVisible());
  await shadow.locator("li").filter({ hasText: "flow.main_red" }).getByRole("button", { name: "Make live" }).click();
  check("AC-253 the owner's key alone makes a shadow detector live, no rating asked",
    await until(() => shadow.getByText("1 detector in shadow: their findings raise no incident", { exact: true }).isVisible())
    && await shadow.locator("li").filter({ hasText: "flow.main_red" }).count() === 0);
  const digest = reports.getByText("Exception digest ·");
  if (!await digest.evaluate((node) => node.parentElement.open)) await digest.click();
}
