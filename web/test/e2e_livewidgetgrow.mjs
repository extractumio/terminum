// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// AC-31 a Markdown document a real program prints in parts, on a real terminumd and tmux
// (e2e_live.mjs): taller than the screen, a pause after each part; once drawn, no frame shows its
// rows as text, nor an empty widget, nor its diagram as source (e2e_widgetgrow.mjs on the fake).
import fs from "node:fs";
import path from "node:path";
import { check, shownPane, slack, until } from "./check.mjs";
import { docState, reply, watchDoc } from "./e2e_widgetgrow.mjs";

export async function liveWidgetGrow(page, { tmux, work }) {
  const shown = await shownPane(page, { tmux, work });
  const pane = tmux("new-window", "-d", "-P", "-F", "#{pane_id}", "-n", "grow", "-c", work);
  const row = `#sessions .item[data-id$=":${pane}"]`;
  const parts = reply(false, 30), doc = path.join(work, "grow-doc"), script = path.join(work, "grow.sh");
  try {
    await page.waitForSelector(row, { timeout: slack(5000) });
    await page.click(row);
    const ready = `grow-ready-${pane}`;
    tmux("send-keys", "-t", pane, `clear; echo ${ready}`, "Enter");
    if (!await until(() => page.locator("#screen").textContent().then((s) => s.includes(ready))))
      throw new Error("AC-31 live: the private pane's first screen did not arrive");
    fs.mkdirSync(doc, { recursive: true });
    parts.forEach((p, i) => fs.writeFileSync(path.join(doc, `${String(i).padStart(3, "0")}.md`), p.join("\n") + "\n"));
    // each part whole, then a pause past 150 ms: drawn after the first, then it grows past the screen
    fs.writeFileSync(script, `clear\nfor f in ${doc}/*.md; do cat "$f"; sleep 0.3; done\necho done-grow\n`);
    const lines = parts.flat();
    await page.evaluate(watchDoc, lines.slice(lines.indexOf("") + 1));
    tmux("send-keys", "-t", pane, `sh ${script}`, "Enter");
    check("AC-31 live: the script printing a document in parts ran",
      await until(() => page.evaluate(() => document.getElementById("term").innerText.includes("done-grow")), 60000));
    await until(async () => (await docState(page)).last === "Step 29");
    const s = await docState(page);
    check("AC-31 live: a real program's Markdown growing past the screen: once drawn, no frame shows its rows as text", s.drawn && s.raw === 0, JSON.stringify(s));
    check("AC-31 live: … nor an empty widget, nor its diagram as source", s.empty === 0 && s.diagram && s.undrawn === 0, JSON.stringify(s));
  } finally {
    try { await page.click(`#sessions .item[data-id$=":${shown}"]`); }
    finally {
      tmux("kill-pane", "-t", pane);
      fs.rmSync(doc, { recursive: true, force: true });
      fs.rmSync(script, { force: true });
    }
  }
}
