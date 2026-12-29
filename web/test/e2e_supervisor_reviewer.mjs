// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// AC-251: the project's Design reviewer in the Supervisor tab.
import { check } from "./check.mjs";

/** The picker as the tab opens, before any group is opened; it leaves the pool's agent chosen. */
export async function chooseReviewer(panel) {
  const reviewer = panel.getByLabel("Design reviewer", { exact: true });
  check("AC-251 the Design reviewer picker stands in sight, over this project's pool, and says what None means",
    await reviewer.isVisible() && await reviewer.inputValue() === ""
    && await reviewer.locator("option").allTextContents().then((v) => v.join(",") === "None,API agent")
    && await panel.getByText("None: no review starts, and the task's agent is told to arrange one.", { exact: false }).isVisible());
  await reviewer.selectOption("mine");
}

/** What the screen's fake answers, and what the page shows of it. */
export const designReviews = [
  { task: "API-7", title: "Change the route", state: "No review starts: no Design reviewer is chosen for this project." },
  { task: "API-3", title: "Rename a field", state: "It is DONE without an approved design review: no Design reviewer is chosen for this project.", landed: true },
];

export async function checkDesignReviews(page) {
  const section = page.getByRole("region", { name: "Design reviews" });
  const words = await section.locator(".msay").allTextContents();
  const link = section.getByRole("link", { name: "API-7", exact: true });
  check("AC-251 the Supervisor screen says why no reviewer ran and what landed without a review",
    JSON.stringify(words) === JSON.stringify(designReviews.map((d) => d.state)) && await link.isVisible()
    && await section.evaluate((node) => node.scrollWidth <= node.clientWidth), JSON.stringify(words));
}

export const checkReviewerSave = (settings) =>
  check("AC-251 Save keeps the chosen Design reviewer", settings.tiers.design === "mine", JSON.stringify(settings.tiers));
