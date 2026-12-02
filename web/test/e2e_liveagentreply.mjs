// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// AC-31: replay the structure of a colored agent response in a private tmux pane.
// A regular program prints the transcript; the pane has the agent window name.
import fs from "node:fs";
import path from "node:path";
import { check, shownPane, until } from "./check.mjs";

export async function liveAgentReply(page, { tmux, work }) {
  const previous = await shownPane(page, { tmux, work }), size = page.viewportSize();
  const file = path.join(work, "review.txt");
  const grid = ["  ┌──────┬──────┐", "  │ Band │ Rule │", "  ├──────┼──────┤", "  │ one  │    5 │", "  └──────┴──────┘"];
  fs.writeFileSync(file, ["● Bash(check)", "  ⎿  finished", "", "● Here are the three changes.",
    "  - Keep the log", "  - Check each item", "  - Record the result", "", "  The same review is in \x1b[34mnotes.md\x1b[0m.",
    "", ...Array(9).fill("  This paragraph explains how the items are scored."), "", "  ## Results", "",
    "  Read `$LOG` once per item.", ...grid, ...grid, "  The final paragraph stays with the reply.", "", "● Next message.", ""].join("\n"));
  const pane = tmux("new-window", "-d", "-P", "-F", "#{pane_id}", "-n", "claude", "-c", work, `cat '${file}'; exec sleep 120`);
  try {
    await page.click(`#sessions .item[data-id$=":${pane}"]`);
    for (const width of [size.width, 390]) {
      await page.setViewportSize({ width, height: size.height });
      const read = () => page.evaluate(() => {
        const hosts = [...document.querySelectorAll("#term .ln.wg-host")];
        const host = hosts.find(el => el.textContent.includes("Here are the three changes."));
        const doc = host?.shadowRoot?.querySelector(".body.markdown");
        return { hosts: hosts.length, intro: doc?.firstElementChild?.textContent, heading: doc?.querySelector("h2")?.textContent,
          tables: [...(doc?.querySelectorAll("table") ?? [])].map(t => t.tBodies[0].rows.length), list: doc?.querySelectorAll("li").length,
          end: doc?.lastElementChild?.textContent, next: [...document.querySelectorAll("#term .ln:not(.wg-hid)")].some(el => el.textContent.includes("Next message.")) };
      });
      const ok = r => r.hosts === 1 && r.intro === "Here are the three changes." && r.heading === "Results"
        && r.list === 3 && r.tables.join() === "1,1" && r.end === "The final paragraph stays with the reply." && r.next;
      check(`AC-31 live at ${width}px: one reply from the colored introduction through adjacent grids and closing prose`,
        await until(async () => ok(await read())), JSON.stringify(await read()));
    }
    await page.evaluate(() => { navigator.clipboard.writeText = async s => { window.copiedReply = s; }; });
    await page.locator('#term .wg[data-kind="markdown"] [data-act="copy"]').click();
    check("AC-31 live: Copy includes the introduction, Markdown tables and closing paragraph",
      await until(() => page.evaluate(() => window.copiedReply?.startsWith("Here are the three changes.")
        && window.copiedReply.includes("| Band | Rule |") && window.copiedReply.endsWith("The final paragraph stays with the reply."))));
    const raw = page.locator('#term .wg[data-kind="markdown"] [data-act="raw"]');
    await raw.click({ timeout: 5000 });
    const rawRows = () => page.evaluate(() => [...document.querySelectorAll("#term .ln:not(.wg-hid)")]
      .map(el => el.textContent.replace(/[\uFE0E\uFE0F]/g, "").trim()));
    const restored = text => text.includes("● Here are the three changes.") && text.includes("The same review is in notes.md.")
      && text.filter(t => t === "┌──────┬──────┐").length === 2;
    check("AC-31 live: Raw restores the original bullet, colored file name and box rules",
      await until(async () => restored(await rawRows())));
  } finally {
    await page.setViewportSize(size);
    tmux("kill-pane", "-t", pane);
    fs.rmSync(file, { force: true });
    await page.click(`#sessions .item[data-id$=":${previous}"]`);
  }
}
