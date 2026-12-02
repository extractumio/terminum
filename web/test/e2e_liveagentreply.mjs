// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// AC-31: replay the structure of a colored agent response in a private tmux pane.
// A regular program prints the transcript; the pane has the agent window name.
import fs from "node:fs";
import path from "node:path";
import { check, shownPane, until } from "./check.mjs";

export async function liveAgentReply(page, { tmux, work, shots }) {
  const previous = await shownPane(page, { tmux, work }), size = page.viewportSize();
  const file = path.join(work, "review.txt");
  const report = path.join(work, "weekly--report.html"), image = path.join(work, "review image.svg");
  fs.writeFileSync(report, "<!doctype html><p>Weekly report</p>");
  fs.writeFileSync(image, '<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32"><circle r="12"/></svg>');
  const grid = ["  ┌──────┬──────┐", "  │ Band │ Rule │", "  ├──────┼──────┤", "  │ one  │    5 │", "  └──────┴──────┘"];
  fs.writeFileSync(file, ["● Bash(check)", "  ⎿  finished", "", "● Here are the three changes.",
    "  - Keep the log", "  - Check each item", "  - Record the result", "", "  The same review is in \x1b[34mnotes.md\x1b[0m.",
    "", ...Array(9).fill("  This paragraph explains how the items are scored."), "", "  ## Results", "",
    "  #: 1", "  **Gap:** first item", "  ────────────", "  #: 2", "  *Next item*", "",
    "  Read `$LOG` once per item.", "", `  The file is ${report}.`, "",
    "  [Report](weekly--report.html) and ![Preview](review%20image.svg). Missing: absent.png.", "",
    "  ```js", "  const sample = 'absent.png';", "  ```", "", "  ```mermaid", "  graph LR", "  A --> B", "  ```", ...grid, ...grid, "  The final paragraph stays with the reply.", "", "● Next message.", ""].join("\n"));
  const pane = tmux("new-window", "-d", "-P", "-F", "#{pane_id}", "-n", "claude", "-c", work, `cat '${file}'; exec sleep 120`);
  try {
    await page.click(`#sessions .item[data-id$=":${pane}"]`);
    for (const width of [size.width, 390]) {
      await page.setViewportSize({ width, height: width === 390 ? 844 : size.height });
      const read = () => page.evaluate(() => {
        const hosts = [...document.querySelectorAll("#term .ln.wg-host")];
        const host = hosts.find(el => el.textContent.includes("Here are the three changes."));
        const doc = host?.shadowRoot?.querySelector(".body.markdown");
        return { hosts: hosts.length, intro: doc?.firstElementChild?.textContent, heading: doc?.querySelector("h2")?.textContent,
          tables: [...(doc?.querySelectorAll("table") ?? [])].map(t => t.tBodies[0].rows.length), list: doc?.querySelectorAll("li").length,
          end: doc?.lastElementChild?.textContent, next: [...document.querySelectorAll("#term .ln:not(.wg-hid)")].some(el => el.textContent.includes("Next message.")) };
      });
      const fields = page.locator("#term .body.markdown p").filter({ hasText: "#: 1" });
      check(`AC-31 live at ${width}px: labels and divider occupy separate lines, with bold and italic text`,
        await until(() => fields.evaluateAll(([p]) =>
          p?.innerText === "#: 1\nGap: first item\n────────────\n#: 2\nNext item"
          && p.querySelector("strong")?.textContent === "Gap:" && p.querySelector("em")?.textContent === "Next item")));
      const ok = r => r.hosts === 1 && r.intro === "Here are the three changes." && r.heading === "Results"
        && r.list === 3 && r.tables.join() === "1,1" && r.end === "The final paragraph stays with the reply." && r.next;
      check(`AC-31 live at ${width}px: one reply from the colored introduction through adjacent grids and closing prose`,
        await until(async () => ok(await read())), JSON.stringify(await read()));
      if (shots) await page.locator("#term .body.markdown").screenshot({
        path: path.join(shots, `markdown-${page.context().browser().browserType().name()}-${width}.png`)
      });
    }
    const body = page.locator("#term .body.markdown");
    const bare = body.getByRole("link", { name: report, exact: true });
    const preview = body.getByRole("link", { name: /Preview/ });
    await bare.waitFor({ timeout: 8000 });
    await body.locator("img.diagram").waitFor();
    check("AC-31 live: a report path, file link and image label are links, missing paths and fenced code stay literal",
      await preview.count() === 1 && await body.getByRole("link", { name: "Report", exact: true }).count() === 1
      && await body.getByRole("link", { name: "absent.png" }).count() === 0 && await body.locator("pre a").count() === 0
      && await body.locator("pre .tok-keyword").count() > 0 && await body.locator("img:not(.diagram)").count() === 0);
    check("AC-31 live: the Markdown headings stay compact and prose is one point larger than its menu size", await body.evaluate(el =>
      parseFloat(getComputedStyle(el.querySelector("h2")).fontSize) <= 1.15 * parseFloat(getComputedStyle(el).fontSize)
      && Math.abs(parseFloat(getComputedStyle(el).fontSize) - parseFloat(getComputedStyle(el).getPropertyValue("--md-size")) - 96 / 72) < .01));
    const viewer = page.frameLocator("#file");
    await bare.click();
    await viewer.locator(".tab.active .tname", { hasText: "weekly--report.html" }).waitFor();
    check("AC-31 live: the printed report opens in the inline HTML viewer",
      await until(() => viewer.locator("iframe.html-doc").count()));
    await page.click('button[data-view="term"]');
    await preview.click();
    const picture = viewer.locator(".imgview img");
    await picture.waitFor();
    check("AC-31 live: the embedded image label opens the named picture inline",
      await until(() => picture.evaluate(el => el.naturalWidth === 32)));
    await page.click('button[data-view="term"]');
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
    for (const f of [file, image, report]) fs.rmSync(f, { force: true });
    await page.click(`#sessions .item[data-id$=":${previous}"]`);
  }
}
