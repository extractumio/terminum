// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// AC-32 against a real private terminumd (e2e_live.mjs): a coding agent's tool output that
// scrolled off whole folds while the next tool's ⏺ is still on the screen (the history's scan
// reads the screen after it), not only once that scrolled off too; a certificate and a listing a
// shell's cat printed stay whole on the screen, read and selected as they are.
import { createHash } from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { check, shownPane, slack, until } from "./check.mjs";

export async function liveFolds(page, { tmux, work }) {
  const pane = await shownPane(page, { tmux, work });
  const rows = Number(tmux("display", "-p", "-t", pane, "#{pane_height}"));
  // a tool's call and output, blank rows, then the next call whose output fills the screen but a few
  // rows (the shell's prompt takes some): the screen's top falls among the blank rows
  const lines = ["⏺ Bash(grep -n x a.rs)", "  ⎿  first: line", ...Array.from({ length: 12 }, (_, i) => `     ${i}: line`), "", "", "", "", "",
    "⏺ Bash(sed -n 1,9p b.rs)", "  ⎿  next", ...Array.from({ length: rows - 7 }, (_, i) => `     more ${i}`)];
  // what a shell printed for its user: 5 rows of base64 between a certificate's lines
  const data = Array.from({ length: 5 }, (_, i) => createHash("sha384").update(String(i)).digest("base64"));
  const cert = path.join(work, "cert.pem"), text = ["-----BEGIN CERTIFICATE-----", ...data, "-----END CERTIFICATE-----"].join("\n");
  fs.writeFileSync(cert, text + "\n");
  // … and a listing: 24 nearly equal lines
  const list = path.join(work, "list.txt"), names = Array.from({ length: 24 }, (_, i) => `src/pkg${i}/file${i}.py`);
  fs.writeFileSync(list, names.join("\n") + "\n");
  const cat = async (file) => {
    await page.click("#term");
    await page.keyboard.type(`clear; cat ${file}`);
    await page.keyboard.press("Enter");
  };
  // the labels of the folds drawn under `sel`
  const labels = (sel) => page.evaluate((sel) => [...document.querySelectorAll(`${sel} .ln.wg-fold`)]
    .map((h) => h.shadowRoot?.querySelector('[data-act="fold"]')?.textContent ?? ""), sel);
  await cat(`${cert} ${list}`);
  const whole = await page.waitForFunction((want) => {
    const rows = [...document.querySelectorAll("#term .ln")].filter((el) => el.getClientRects().length && !el.classList.contains("wg-fold"));
    const at = rows.findIndex((el) => el.textContent.trim() === want[0]);
    return at >= 0 && want.every((t, i) => rows[at + i]?.textContent.trim() === t);
  }, [...text.split("\n"), ...names], { timeout: slack(5000) }).then(() => true, () => false);
  await new Promise((r) => setTimeout(r, slack(1500)));           // a scan of folds comes at most every second
  const folded = (await labels("#term")).filter((t) => /base64|hex|similar/.test(t));
  check("AC-32 a certificate and a listing a shell's cat printed show whole: 5 rows of base64 and 24 nearly equal lines in sight, none folded", whole && !folded.length, JSON.stringify({ whole, folded }));
  for (const f of [cert, list]) fs.rmSync(f, { force: true });
  const file = path.join(work, "agent.txt");
  fs.writeFileSync(file, lines.join("\n") + "\n");
  // the folds of this label already there (another browser's run in the same pane): only a new one counts
  const OUTPUT = "⋯ 10 more lines of output";
  const count = async () => (await labels("#hist")).filter((t) => t === OUTPUT).length;
  const before = await count();
  await cat(file);
  // more 0 is only the start: tmux can capture it before the rest scrolls the first tool off.
  const printed = await until(() => tmux("capture-pane", "-p", "-t", pane).split("\n")
    .some((line) => line.trim() === `more ${rows - 8}`), 5000);
  check("AC-32 the tool fixture printed its final output row", printed);
  const label = (await until(async () => (await count()) > before, 5000)) ? OUTPUT : null;
  const screen = tmux("capture-pane", "-p", "-t", pane);   // current after the fold wait, never an earlier partial screen
  const next = screen.includes("⏺ Bash(sed -n 1,9p b.rs)") && !screen.includes("11: line");
  check("AC-32 a tool's output that scrolled off folds while the next tool's ⏺ is still on the screen", label !== null && next, JSON.stringify({ label, next, rows, top: screen.split("\n").slice(0, 4) }));
  fs.rmSync(file, { force: true });
}
