// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// Dialogs sized by their use (terminum.md AC-173) against a fake terminumd (fake.mjs): a dialog
// to type in takes 80% of its parent's width and height, its parent the dialog under it (RUN over
// a task's window), else the terminal for what is made from it, else the window, each kind held
// between its floor and ceiling; a question stays as tall as its words; a list's buttons stay at its
// foot when it is empty; on a narrow window (601–860 px) a sheet as tall as the screen.

import { check, runningIn } from "./check.mjs";
import { drawn, openPage, PHONE, shot, WIDE } from "./fake.mjs";

const BIG = { viewport: { width: 1920, height: 1080 } };

/** Opens `ids` one after another (each in a moment of its own, as a person does) and measures them. */
const open = (page, ids) => page.evaluate(async (ids) => {
  (await import("/taskboxes.js")).taskBoxes();
  for (const d of document.querySelectorAll("dialog[open]")) d.close();
  for (const id of ids) { document.getElementById(id).showModal(); await new Promise((r) => setTimeout(r, 30)); }
  const box = (el) => { const r = el.getBoundingClientRect(); return { w: Math.round(r.width), h: Math.round(r.height), bottom: Math.round(r.bottom) }; };
  const out = Object.fromEntries(ids.map((id) => [id, box(document.getElementById(id))]));
  out.term = box(document.getElementById("term"));
  out.win = { w: innerWidth, h: innerHeight };
  out.go = { bottom: Math.round(document.getElementById(ids.at(-1)).querySelector(".actions")?.getBoundingClientRect().bottom ?? 0) };
  if (ids.includes("runbox")) out.runmessage = box(document.getElementById("runmessage"));
  return out;
}, ids);

const near = (a, b) => Math.abs(a - b) <= 1;
const clamp = (lo, v, hi) => Math.min(hi, Math.max(lo, v));

// AC-37: read the end of the quote while typing, with all the agent's actions present.
function askLayout(page, lines) {
  return page.evaluate((lines) => {
    const dialog = document.getElementById("askbox"), quote = document.getElementById("asktext");
    quote.textContent = Array.from({ length: lines }, (_, n) => `Line ${n + 1} of the selected terminal output.`).join("\n");
    quote.scrollTop = quote.scrollHeight;
    const field = document.getElementById("askq"), q = field.getBoundingClientRect();
    const box = dialog.getBoundingClientRect(), preview = quote.getBoundingClientRect();
    const buttons = [...dialog.querySelectorAll("button[type=submit]")].map((b) => b.getBoundingClientRect()).filter((r) => r.height);
    const style = getComputedStyle(field);
    const textHeight = field.clientHeight - parseFloat(style.paddingTop) - parseFloat(style.paddingBottom);
    return { height: box.height, field: q.height, fullField: textHeight + 1 >= field.rows * parseFloat(style.lineHeight),
      inside: preview.bottom <= q.top && q.bottom <= box.bottom && buttons.length >= 2 && buttons.every((r) => r.top >= box.top && r.bottom <= box.bottom + 1 && (r.top >= q.bottom || r.bottom <= preview.top)),
      last: quote.scrollTop > 0 && Math.abs(quote.scrollTop + quote.clientHeight - quote.scrollHeight) <= 1,
      noOuterScroll: dialog.scrollHeight <= dialog.clientHeight + 1 };
  }, lines);
}

export async function webDialogSize(browser, name) {
  for (const [size, device] of [["1400×900", WIDE], ["1920×1080", BIG]]) {
    runningIn(`${name} ${size}`);
    const f = await openPage(browser, { device });
    await drawn(f.page);
    const run = await open(f.page, ["taskbox", "runbox"]);
    const task = { w: clamp(560, run.win.w * .8, 920), h: Math.max(420, run.win.h * .8) };
    check(`AC-173 a task's window: 80% of the window, 920 px wide at most (its prose's lines) (${size})`, near(run.taskbox.w, task.w) && near(run.taskbox.h, task.h), JSON.stringify(run));
    check(`AC-173 RUN over a task's window: 80% of that window's width and height, its message taking the rest (${size})`,
      near(run.runbox.w, clamp(520, run.taskbox.w * .8, 960)) && near(run.runbox.h, clamp(480, run.taskbox.h * .8, 880)) && run.runmessage.h > run.runbox.h / 2, JSON.stringify(run));
    const ask = await open(f.page, ["askbox"]);
    const short = await askLayout(f.page, 1), medium = await askLayout(f.page, 8), long = await askLayout(f.page, 200);
    check(`AC-173 Ask grows with the quote up to 560 px, keeping the full question above the buttons (${size})`,
      near(ask.askbox.w, clamp(520, ask.term.w * .8, 960)) && short.height < medium.height && medium.height < long.height && long.height <= 560
      && near(short.field, long.field) && long.fullField && long.inside && long.last && long.noOuterScroll, JSON.stringify({ short, medium, long }));
    await shot(f.page, `ask-long-${name}-${size}`);
    const yes = await open(f.page, ["confirmbox"]);
    check(`AC-173 a question stays as tall as its words, 480 px wide at most (${size})`, yes.confirmbox.w <= 480 && yes.confirmbox.h < 250, JSON.stringify(yes));
    check("no page errors", !f.errors.length, f.errors.join(" | "));
    await f.close();
    const b = await openPage(browser, { device, url: "/kanban.html" });
    const list = await b.page.evaluate(() => { const d = document.getElementById("folderbox"); d.showModal();
      const r = d.getBoundingClientRect(), a = d.querySelector(".actions").getBoundingClientRect();   // the bar holds the padding under its keys
      return { h: Math.round(r.height), win: innerHeight, gap: Math.round(r.bottom - a.bottom) }; });
    check(`AC-173 a list window, empty (a folder's), keeps its keys at its foot, 80% of the window high (${size})`,
      near(list.h, clamp(360, list.win * .8, 760)) && Math.abs(list.gap) <= 1, JSON.stringify(list));
    // a form taller than a short window: its buttons stay at its foot while its fields scroll
    await b.page.setViewportSize({ width: 1400, height: 420 });
    const form = await b.page.evaluate(() => { for (const d of document.querySelectorAll("dialog[open]")) d.close();
      const d = document.getElementById("projectbox"); d.showModal(); d.scrollTop = 0;
      const r = d.getBoundingClientRect(), a = d.querySelector(":scope > form > .actions").getBoundingClientRect();
      return { scrolls: d.scrollHeight > d.clientHeight, gap: Math.round(r.bottom - a.bottom) }; });
    check(`AC-173 a form taller than the window scrolls, its buttons held at its foot (${size})`, form.scrolls && Math.abs(form.gap) <= 1, JSON.stringify(form));
    await b.close();
  }
  runningIn(`${name} 390×844`);
  const phone = await openPage(browser, { device: PHONE });
  await drawn(phone.page);
  await open(phone.page, ["askbox"]);
  for (const height of [844, 300]) {
    // The layout viewport stays tall when the phone keyboard changes the visual viewport.
    await phone.page.evaluate((h) => document.documentElement.style.setProperty("--app-h", h + "px"), height);
    const long = await askLayout(phone.page, 200);
    check(`AC-37 Ask on a phone: the field and actions fit above the keyboard while the quote scrolls (${height}px visible)`,
      near(long.height, height) && long.fullField && long.inside && long.last && long.noOuterScroll, JSON.stringify(long));
    await shot(phone.page, `ask-long-${name}-phone-${height}`);
  }
  await phone.close();
  // a narrow window and a tablet's portrait, 601–860 px: sheets; a phone's own windows: e2e_phonewin.mjs
  runningIn(`${name} 700×844`);
  const p = await openPage(browser, { device: { ...PHONE, viewport: { width: 700, height: 844 } } });
  await drawn(p.page);
  const sheet = await open(p.page, ["runbox"]);
  const yes = await open(p.page, ["confirmbox"]);
  check("AC-173 on a narrow window a dialog to type in is a sheet as wide as the screen less 16 px a side and as tall as what is in sight less 16 px a side, its buttons in sight; a question as tall as its words",
    sheet.runbox.w === sheet.win.w - 32 && near(sheet.runbox.h, sheet.win.h - 32) && sheet.go.bottom <= sheet.runbox.bottom && yes.confirmbox.h < 300, JSON.stringify({ sheet, yes }));
  check("no page errors", !p.errors.length, p.errors.join(" | "));
  await p.close();
}
