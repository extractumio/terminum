// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// Panel checks of files dropped from Finder on the tree (AC-95): the folder under the pointer is
// marked and named while the drag lasts (a file's row: its folder; a folder's row: that folder;
// below the rows: the root), the files are saved there, a name taken asks and Keep Both saves the
// next number, nothing written over. Run by e2e_panel.mjs on its page.
import fs from "node:fs";
import { check, SB, toastLog, toastShown, waitFor } from "./e2e_harness.mjs";

/** Dispatches `type` with files `names` (their text "hello <name>") on `sel`; then the marked rows and the line over the tree.
 *  The row is found and the event sent in one go, again while the panel did not take it: the tree
 *  draws its rows anew as a folder's listing comes, and an event sent to a row it just replaced
 *  reaches nothing (a busy machine makes that likelier). */
async function drag(page, sel, names, type) {
  for (let i = 0; i < 20; i++) {
    const taken = await page.evaluate(([sel, names, type]) => {
      const el = document.querySelector(sel);
      if (!el) return false;
      const dt = new DataTransfer();
      for (const n of names) dt.items.add(new File([`hello ${n}`], n, { type: "text/plain" }));
      const e = new DragEvent(type, { dataTransfer: dt, bubbles: true, cancelable: true });
      el.dispatchEvent(e);
      return e.defaultPrevented;                    // the tree took it (dragover and drop both say so)
    }, [sel, names, type]);
    if (taken) break;
    await page.waitForTimeout(100);
  }
  await page.waitForTimeout(150);
  return page.evaluate(() => {
    const note = document.querySelector(".dropnote");
    return { marked: [...document.querySelectorAll("#tree .row.drop")].map((r) => r.dataset.p), note: note && !note.hidden ? note.textContent : null };
  });
}

export async function panelDrop(page, { row }) {
  await page.click(row("data"));                         // open: its files' rows lie under it
  await page.waitForSelector(row("data/pkg.json"));
  const overFile = await drag(page, row("data/pkg.json"), ["a.txt", "b.txt"], "dragover");
  const overDir = await drag(page, row("docs"), ["a.txt"], "dragover");
  const overRoot = await drag(page, "#tree", ["a.txt"], "dragover");
  check("AC-95 files dragged over the tree: a file's row marks its folder and its rows, a folder's row that folder, below the rows the root; a line says where",
    overFile.marked.includes(`${SB}/data`) && overFile.marked.includes(`${SB}/data/pkg.json`) && !overFile.marked.includes(`${SB}/docs`) && overFile.note === "Upload 2 files to data"
      && JSON.stringify(overDir.marked) === JSON.stringify([`${SB}/docs`]) && overDir.note === "Upload 1 file to docs"
      && overRoot.note?.endsWith("(the root)") && overRoot.marked.includes(`${SB}/docs`), JSON.stringify({ overFile, overDir, overRoot }));

  const reported = (text) => toastShown(page, text, 3000).then(() => true, () => false);
  await toastLog(page);
  await drag(page, row("data/pkg.json"), ["note.txt", "two.txt"], "drop");
  const toast = await reported("Uploaded 2 files to data");
  const saved = fs.existsSync(`${SB}/data/two.txt`);
  const after = await page.evaluate(() => ({ marked: document.querySelectorAll("#tree .row.drop").length, note: !document.querySelector(".dropnote")?.hidden }));
  check("AC-95 dropped, each is saved in that folder with its bytes, the tree shows them, a toast says so; the marks go",
    saved && fs.readFileSync(`${SB}/data/note.txt`, "utf8") === "hello note.txt" && toast && !after.marked && !after.note
      && await page.waitForSelector(row("data/two.txt"), { timeout: 3000 }).then(() => true, () => false), JSON.stringify({ saved, toast, after }));

  fs.writeFileSync(`${SB}/data/note.txt`, "mine");
  await drag(page, row("data"), ["note.txt"], "drop");
  const asked = await page.waitForSelector(".modal .btn.primary", { timeout: 3000 }).then(() => page.$eval(".modal .mtitle", (e) => e.textContent), () => null);
  await toastLog(page);
  await page.click(".modal .btn.primary");
  const both = await reported("Uploaded 1 file to data") && fs.existsSync(`${SB}/data/note 2.txt`);
  check("AC-95 a name taken asks; Keep Both saves it as \"note 2.txt\", the file there kept as it was",
    asked === "“note.txt” is in data already" && both && fs.readFileSync(`${SB}/data/note.txt`, "utf8") === "mine" && fs.readFileSync(`${SB}/data/note 2.txt`, "utf8") === "hello note.txt",
    JSON.stringify({ asked, both }));

  // two drops at once, each a name taken: one question shows, the other waits; one Enter answers one (AC-165)
  fs.writeFileSync(`${SB}/data/two.txt`, "mine too");
  const copies = { "“note.txt” is in data already": "note 3.txt", "“two.txt” is in data already": "two 2.txt" };
  const kept = () => Object.values(copies).filter((f) => fs.existsSync(`${SB}/data/${f}`)).length;
  let refused = 0;
  const taken = (r) => { if (r.url().includes("/api/fs/upload") && !r.ok()) refused++; };
  page.on("response", taken);
  try {
    await drag(page, row("data"), ["note.txt"], "drop");
    await drag(page, row("data"), ["two.txt"], "drop");
    await waitFor(() => refused === 2);                    // both drops' "already there" back
  } finally { page.off("response", taken); }
  await page.waitForSelector(".modal .btn.primary", { timeout: 3000 });
  const shown = await page.$$eval(".modal .mtitle", (t) => t.map((e) => e.textContent));
  const focused = await page.evaluate(() => document.activeElement?.textContent);
  // The upload confirmation can arrive after Esc and replace the skipped message before the next frame.
  await toastLog(page);
  await page.keyboard.press("Enter");
  const first = await waitFor(() => kept() === 1).then(() => true, () => false);
  const next = await page.waitForFunction(() => document.querySelectorAll(".modal").length === 1, null, { timeout: 3000 })
    .then(() => page.$eval(".modal .mtitle", (e) => e.textContent), () => null);
  check("AC-165 two drops' questions at once: one shows, Keep Both in focus; one Enter keeps one file, and the other question shows then",
    shown.length === 1 && focused === "Keep Both" && first && kept() === 1 && !!copies[next] && next !== shown[0], JSON.stringify({ shown, focused, first, kept: kept(), next }));
  await page.keyboard.press("Escape");
  const outcomes = await Promise.all(["Uploaded 1 file to data", "Uploaded 0 files to data; 1 skipped"].map(reported));
  const copy = copies[shown[0]];
  const open = await page.locator(".modal").count();
  check("AC-165 Esc then skips the other alone", outcomes.every(Boolean) && kept() === 1 && !!copy && fs.existsSync(`${SB}/data/${copy}`) && !open,
    JSON.stringify({ copy, kept: kept(), open, toasts: await page.evaluate(() => window.__toasts) }));

  // a question over a context menu has the keys: Esc answers it, the menu stays for the next Esc
  await page.click(row("data"), { button: "right" });
  await page.waitForSelector(".ctx");
  await drag(page, row("data"), ["note.txt"], "drop");
  await page.waitForSelector(".modal .btn.primary", { timeout: 3000 });
  await page.keyboard.press("Escape");
  const menuStays = await page.waitForSelector(".modal", { state: "detached", timeout: 3000 }).then(() => page.$(".ctx")).then((m) => !!m, () => false);
  await page.keyboard.press("Escape");
  const menuGoes = await page.waitForSelector(".ctx", { state: "detached", timeout: 3000 }).then(() => true, () => false);
  check("AC-165 a question over a context menu: Esc answers the question alone, the next Esc closes the menu",
    menuStays && menuGoes && !fs.existsSync(`${SB}/data/note 4.txt`), JSON.stringify({ menuStays, menuGoes }));
  for (const f of ["note.txt", "note 2.txt", "note 3.txt", "note 4.txt", "two.txt", "two 2.txt"]) fs.rmSync(`${SB}/data/${f}`, { force: true });
  await page.click(row("data"));                         // folded again: the rows below stay in sight
}
