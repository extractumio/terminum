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
  await reviewer.focus();
  const look = await reviewer.evaluate((node, level) => {
    const at = node.getBoundingClientRect(), own = getComputedStyle(node);
    return { focused: document.activeElement === node, ring: own.outlineStyle !== "none" || own.boxShadow !== "none",
      alike: at.height === level.getBoundingClientRect().height, inside: at.left >= 0 && at.right <= innerWidth };
  }, await panel.getByLabel("Level", { exact: true }).elementHandle());
  check("AC-251 the picker takes the keyboard's focus and shows it, stays inside the page and is as high as the Level beside it",
    look.focused && look.ring && look.alike && look.inside, JSON.stringify(look));
  await reviewer.selectOption("mine");
  await reviewer.selectOption("");
  check("AC-251 a chosen reviewer can be taken back to None", await reviewer.inputValue() === "");
  await reviewer.selectOption("mine");
}

/** What the screen's fake answers, and what the page shows of it. */
export const designReviews = [
  { task: "API-7", title: "Change the route", state: "No review starts: no Design reviewer is chosen for this project." },
  { task: "API-3", title: `Rename a field ${"in-every-saved-document".repeat(6)}`, landed: true,
    state: `API-3 is DONE without an approved design review. It changed files other parts rely on: \`src/${"storage-".repeat(16)}\`. Critic asked for changes since: API-9.` },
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
