// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// AC-31 a Markdown document a real program prints in parts, on a real terminumd and tmux
// (e2e_live.mjs): taller than the screen, a pause after each part; once drawn, no frame shows its
// rows as text, nor an empty widget, nor its diagram as source, also as the pane gets taller and tmux
// takes rows back from its history (e2e_widgetgrow.mjs on the fake).
import fs from "node:fs";
import path from "node:path";
import { check, shownPane, slack, until } from "./check.mjs";
import { checkDoc, docState, reply, watchDoc } from "./e2e_widgetgrow.mjs";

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
    // read in the pane: the page draws its last line inside the document's widget
    check("AC-31 live: the script printing a document in parts ran", await until(() => tmux("capture-pane", "-p", "-t", pane).includes("done-grow"), 60000));
    if (!await until(async () => (await docState(page)).last === "Step 29")) throw new Error("AC-31 live: the page did not draw the document to its last part");
    const s = await docState(page);
    checkDoc("AC-31 live:", "a real program's Markdown", s);
    if (page.viewportSize().width > 1000) await tallerPane(page, { tmux, pane, script, doc: path.join(doc, "whole"), lines });
  } finally {
    try { await page.click(`#sessions .item[data-id$=":${shown}"]`); }
    finally {
      tmux("kill-pane", "-t", pane);
      fs.rmSync(doc, { recursive: true, force: true });
      fs.rmSync(script, { force: true });
    }
  }
}

/** The document's first lines, as many as the pane shows, as the window gets shorter and taller again: its head goes
 *  into the history and comes back (a phone's keyboard keeps the pane's rows: the wide size only). */
async function tallerPane(page, { tmux, pane, script, doc, lines }) {
  const at = "AC-31 live:", { width, height } = page.viewportSize();
  const [rows, history] = ["#{pane_height}", "#{history_size}"].map((f) => () => Number.parseInt(tmux("display", "-p", "-t", pane, f), 10));   // no answer is no 0
  const full = rows(), some = lines.slice(0, full - 1);
  fs.writeFileSync(doc, some.join("\n") + "\n");
  // the history goes by ESC[3J: macOS's `clear` does not send it, and `tmux clear-history` takes tmux's current window, not this pane
  fs.writeFileSync(script, `printf '\\033[H\\033[2J\\033[3J'; cat ${doc}; sleep 60\n`);
  tmux("send-keys", "-t", pane, `sh ${script}`, "Enter");
  const last = some.findLast((l) => l.startsWith("## ")).slice(3);
  if (!await until(async () => (await docState(page)).last === last && history() === 0))
    throw new Error(`AC-31 live: expected the document to "${last}" and an empty history, got "${(await docState(page)).last}" and ${history()} rows of history`);
  await page.evaluate(watchDoc, some.slice(2));
  if (!await until(async () => (await docState(page)).diagram)) throw new Error("AC-31 live: the document in the pane made taller was not drawn");
  const seen = [];
  try {
    for (let i = 0; i < 4; i++) {
      for (const h of [height - 40, height]) {
        await page.setViewportSize({ width, height: h });
        if (!await until(() => (h === height ? rows() === full : rows() < full))) throw new Error(`AC-31 live: the pane did not follow the window (${rows()} rows of ${full})`);
        seen.push(history());
        const want = [history(), rows()];          // on the page too, not only in tmux
        if (!await until(() => page.evaluate((w) => ["#hist", "#screen"].every((id, i) => document.querySelectorAll(`${id} .ln`).length === w[i]), want)))
          throw new Error(`AC-31 live: the page did not take the pane's new height (${want.join(" and ")} rows)`);
        await page.waitForTimeout(400);            // past the 250 ms a document once lost took to be drawn again
      }
    }
  } finally { await page.setViewportSize({ width, height }); }
  check(`${at} the pane made taller took rows back from its history`, seen.every((n, i) => i % 2 === 0 || n < seen[i - 1]), seen.join(" "));
  checkDoc(at, "a real program's Markdown in a pane getting taller", await docState(page));
}
