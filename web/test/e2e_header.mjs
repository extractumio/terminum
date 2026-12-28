// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// The header's second line (AC-01, header.js) against a fake terminumd (fake.mjs), at both sizes:
// the folder with its Copy, tmux's session:window, then what runs there; Copy copies the full path;
// the folder its coding agent works in when it moved (a worktree), and Files' root, unless the menu's
// "Follow the agent's folder" is off (AC-51); so does its row in the list.
import { check, runningIn } from "./check.mjs";
import { drawn, group, item, openPage, pause, SIZES, spyCopies, TABLET } from "./fake.mjs";

const SID = "tmux:local:terminum:%1";
const LAYOUT = [group("main", [item(SID, "api", { sub: ["claude", "~/work/api", "Fixing the tests"], index: "3", dir: "/Users/alex/work/api", profile: "local" })])];

/** Before the title: the list's bar beside both its lines, never a dot; its folder's color, its project's once it is in one, as its row's. */
async function headerBar(f) {
  const { page } = f;
  const bar = () => page.evaluate(() => {
    const d = document.querySelector("#curbar .pbar"), r = d.getBoundingClientRect(), cs = getComputedStyle(d), box = (q) => document.querySelector(q).getBoundingClientRect();
    return { box: `${r.width} ${cs.borderRadius}`, top: Math.round(r.top - box("#current").top), title: Math.round(box("#current .t").top - r.top), under: Math.round(r.bottom - box("#cursub").bottom),
      before: r.right < box("#current .t").left, fill: cs.backgroundColor, row: getComputedStyle(document.querySelector("#sessions .item .pbar")).backgroundColor };
  });
  // from the title block's top, at or above the title, to the folder line's end
  const fits = (b) => b.box === "4 2px" && b.top >= 0 && b.title >= 0 && Math.abs(b.under) <= 1 && b.before && b.fill === b.row;
  const alone = await bar();
  f.say({ t: "projects", items: [{ id: "p1", name: "Api", color: 2, host: null, dir: "", members: [SID] }] });
  await pause(page, 300);
  const inProject = await bar();
  check("AC-01 before the header's title: the list's bar (4 px wide) beside the title and the folder line, no dot; in the folder's color, as its row's, and in its project's once it is in one",
    fits(alone) && fits(inProject) && inProject.fill !== alone.fill, JSON.stringify({ alone, inProject }));
  f.say({ t: "projects", items: [] });
  await pause(page, 200);
}

export async function webHeader(browser, name) {
  for (const [size, device] of SIZES) {
    runningIn(`${name} ${size}`);
    const f = await openPage(browser, { device, layout: LAYOUT });
    const { page } = f;
    await drawn(page);
    await pause(page, 200);
    const line = await page.evaluate(() => {
      const parts = [...document.getElementById("cursub").children].filter((e) => !e.matches(".sep"));
      const inline = parts.filter((e) => getComputedStyle(e).position !== "absolute");   // a phone's Copy stands in a column of its own
      const boxes = inline.map((e) => e.getBoundingClientRect()), overlap = boxes.some((b, i) => i && b.left < boxes[i - 1].right - 0.5);
      return { parts: parts.map((e) => e.className + ":" + e.textContent), overlap };
    });
    check("AC-01 the header's second line: the folder and its Copy, then session:window, then what runs there; no part over another",
      JSON.stringify(line.parts) === JSON.stringify(["dir:~/work/api", "copydir:", "where:main:3", "set:claude·local·Fixing the tests"]) && !line.overlap, JSON.stringify(line));
    await headerBar(f);
    const apart = await page.evaluate(() => Math.round(document.getElementById("cursub").getBoundingClientRect().top - document.querySelector("#current .t").getBoundingClientRect().bottom));
    check(`AC-01 the folder line ${size.startsWith("390") ? "2" : "7"} px under the title's text`, apart === (size.startsWith("390") ? 2 : 7), String(apart));
    if (!size.startsWith("390")) {
      const underButton = async () => {
        await page.click("#menubtn");
        await pause(page, 500);
        const got = await page.evaluate(() => { const m = document.getElementById("menu").getBoundingClientRect(), b = document.getElementById("menubtn").getBoundingClientRect();
          return { gap: Math.round(m.top - b.bottom), overlaps: m.left < b.right && m.right > b.left, inside: m.left >= 0 && m.right <= innerWidth && m.bottom <= innerHeight + 1,
            cog: document.querySelectorAll("#menubtn svg path").length === 12 && document.querySelectorAll("#menubtn svg circle").length === 2 }; });
        await page.keyboard.press("Escape");
        await pause(page, 300);
        return got;
      };
      const at = await underButton();
      check("AC-07 the settings button is a cog, its menu opens right under it, inside the window", at.cog && at.gap === 6 && at.overlaps && at.inside, JSON.stringify(at));
      // AC-07: 420 px wide (Kanban left the menu for the sections' switcher, AC-167)
      await page.click("#menubtn");
      await pause(page, 500);
      const width = await page.evaluate(() => Math.round(document.getElementById("menu").getBoundingClientRect().width));
      check("AC-07 the settings menu is 420 px wide", width === 420, String(width));
      f.say({ t: "settings", page: { agentExitDays: 5 } });
      await pause(page, 200);
      const shown = await page.inputValue("#agentexit");
      await page.fill("#agentexit", "-3");
      await page.dispatchEvent("#agentexit", "change");
      await page.fill("#agentexit", "2");
      await page.dispatchEvent("#agentexit", "change");
      await pause(page, 200);
      const said = f.sent.filter((m) => m.t === "agentexit").map((m) => m.days);
      check("AC-153 the menu shows settings.json's days and sends the ones typed (terminumd keeps under 1 as 0, off)", shown === "5" && JSON.stringify(said) === "[-3,2]", JSON.stringify({ shown, said }));
      await page.keyboard.press("Escape");
      await pause(page, 300);
      await page.click('#views [data-view="files"]');
      await pause(page, 400);
      const docked = await underButton();
      check("AC-07 with Files open too its menu stands under the button, wherever that is", docked.gap === 6 && docked.overlaps && docked.inside, JSON.stringify(docked));
      await page.click('#views [data-view="files"]');
      await pause(page, 300);
      const level = await page.evaluate(() => {        // the middles and heights of the title's line, ✎, the header's keys, the list's and docked Files' heads
        const box = (s) => { const r = document.querySelector(s)?.getBoundingClientRect(); return r && r.height ? { mid: (r.top + r.bottom) / 2, h: Math.round(r.height) } : null; };
        const keys = ["#current .tline", "#rename", '#views [data-view="files"]', "#menubtn", ".nav-head", "#sideclose"].map((s) => [s, box(s)]);
        return { keys, menu: box("#menubtn") };
      });
      check("AC-01 a computer: the title's line, ✎ and the header's keys share their middle with ⋯, the list's head and docked Files' ×; ✎ as tall as ⋯",
        level.keys.every(([, b]) => b && Math.abs(b.mid - level.menu.mid) <= 1) && level.keys[1][1].h === level.menu.h && level.keys[0][1].h === level.menu.h, JSON.stringify(level));
      const edge = await page.evaluate(() => {        // the header's mark and folder, the terminal's text, the list's first block (the Sessions: the Inbox is the board's, AC-267)
        const text = document.querySelector("#screen .ln span")?.firstChild, r = new Range(); r.setStart(text, 0); r.setEnd(text, 1);
        const box = (s) => document.querySelector(s)?.getBoundingClientRect();
        return { text: Math.round(r.getBoundingClientRect().left), mark: Math.round(box("#curagent").left), folder: Math.round(box("#cursub > .dir").left),
          bar: Math.round(box("#curbar").right), group: Math.round(box("#sessions").top), term: Math.round(box("#term").top) };
      });
      check("AC-01 a computer: the header's mark and folder start 7 px right of the terminal's text, the session's bar before the text; the list's first block, the Sessions, level with the terminal's top",
        edge.mark === edge.text + 7 && edge.folder === edge.text + 7 && edge.bar < edge.text && edge.group === edge.term, JSON.stringify(edge));
    }
    const target = await page.evaluate(() => {      // the Copy's finger target (its ::after), the title's text, the header
      document.querySelector("#current .t").textContent = "A long session title that runs past the phone's width and ends in an ellipsis";
      const b = document.querySelector("#cursub .copydir"), r = b.getBoundingClientRect(), a = getComputedStyle(b, "::after");
      const t = document.querySelector("#current .t").getBoundingClientRect(), bar = document.getElementById("bar").getBoundingClientRect();
      const box = { top: r.top + parseFloat(a.top), bottom: r.bottom - parseFloat(a.bottom), left: r.left + parseFloat(a.left), right: r.right - parseFloat(a.right) };
      const mid = document.elementFromPoint(t.left + t.width / 2, t.top + t.height / 2);
      return { w: Math.round(box.right - box.left), h: Math.round(box.bottom - box.top),
        overTitle: box.left < t.right && box.right > t.left && box.top < t.bottom && box.bottom > t.top || !!mid?.closest(".copydir"),
        inBar: box.top >= bar.top && box.bottom <= bar.bottom && box.left >= bar.left && box.right <= bar.right,
        clear: [document.getElementById("rename"), document.getElementById("menubtn"), getComputedStyle(b).position === "absolute" && document.querySelector("#cursub .dir")].filter(Boolean).every((e) => {   // ✎, ⋯ and, in a column of its own, the folder
          const o = e.getBoundingClientRect(); return !o.width || o.right <= box.left + 0.5 || o.left >= box.right - 0.5; }) };
    });
    check("AC-01 the folder's Copy: its target never over the title's text (a tap on a long title's middle is the title's), inside the header, clear of ✎ and ⋯ (and the folder on a phone), a finger's 44 × 44 on a phone",
      !target.overTitle && target.inBar && target.clear && (!size.startsWith("390") || (target.w >= 44 && target.h >= 44)), JSON.stringify(target));
    await spyCopies(page);
    const drawer = await page.evaluate(() => document.getElementById("app").className);
    await page.click("#cursub .copydir");
    await pause(page, 200);
    const got = await page.evaluate(() => ({ copied: window.copied.at(-1) ?? null, app: document.getElementById("app").className }));
    check("AC-01 the header's Copy copies the folder's full path and opens nothing else",
      got.copied === "/Users/alex/work/api" && got.app === drawer, JSON.stringify({ ...got, drawer }));
    const tap = async (sel, top) => {               // a tap at an element's top centre (1 px in) or its centre; what it did
      const [x, y] = await page.evaluate(([s, top]) => { const r = document.querySelector(s).getBoundingClientRect(); return [r.left + r.width / 2, top ? r.top + 1 : r.top + r.height / 2]; }, [sel, top]);
      const n = await page.evaluate(() => window.copied.length);
      await page.mouse.click(x, y);
      await pause(page, 300);
      return page.evaluate((n) => ({ copied: window.copied.length > n, files: document.querySelector('#views [data-view="files"]').ariaSelected, app: document.getElementById("app").className }), n);
    };
    if (size.startsWith("390")) {
      const files = await tap('#views [data-view="files"]', true);
      check("AC-01 a phone: a tap at the Files tab's top centre opens Files, not the folder's Copy", files.files === "true" && !files.copied, JSON.stringify(files));
      // the terminal behind Files gets no frames from terminumd; shown again, all anew (AC-02)
      const screens = () => f.sent.filter((m) => m.t === "screens").map((m) => m.on);
      const off = screens();
      await page.click('#views [data-view="term"]');
      await pause(page, 200);
      const on = screens();
      await page.click('#views [data-view="files"]');
      await pause(page, 200);
      check("AC-02 a phone: Files hides the terminal and the page says so once; the Terminal tab says it is shown",
        JSON.stringify(off) === "[false]" && JSON.stringify(on) === "[false,true]" && JSON.stringify(screens()) === "[false,true,false]", JSON.stringify({ off, on }));
      const before = await page.evaluate(() => document.getElementById("app").className);
      const look = () => page.evaluate(() => {
        const r = (id) => document.getElementById(id).getBoundingClientRect(), full = document.getElementById("curfull");
        const shown = (id) => { const e = document.getElementById(id), s = getComputedStyle(e), b = e.getBoundingClientRect(); return +s.opacity > 0.5 && b.right > 0 && b.left < innerWidth; };
        return { peek: document.getElementById("bar").classList.contains("peek"), full: getComputedStyle(full).visibility === "visible" ? full.innerText : null,
          tools: shown("views") && shown("menubtn"), nav: shown("navbtn"), bar: Math.round(r("bar").height), term: Math.round(r("term").top) };
      });
      const still = await look();
      const title = await tap("#current .t", false);
      await pause(page, 400);                        // the motion's end (none with reduced motion)
      const peeked = await look();
      await pause(page, 3000);
      const back = await look();
      check("AC-01 a phone: a tap on a long title's middle slides the header's buttons aside and shows the full name and path for 3 s, the header's height kept; not the Copy, not the list",
        !title.copied && title.app === before && peeked.peek && !peeked.tools && !peeked.nav && peeked.full === "api\n/Users/alex/work/api"
        && peeked.bar === still.bar && peeked.term === still.term && !back.peek && back.tools && back.nav && back.full === null, JSON.stringify({ title, still, peeked, back }));
      // the list changes meanwhile (an agent works, a title changes): still shown, the new name in it
      await tap("#current .t", false);
      f.say({ t: "layout", groups: [{ ...LAYOUT[0], items: [{ ...LAYOUT[0].items[0], title: "api renamed" }] }] });
      await pause(page, 300);
      const kept = await look();
      check("AC-01 a phone: the list drawn again during those 3 s keeps the full name and path up, the name as it is now",
        kept.peek && kept.full === "api renamed\n/Users/alex/work/api", JSON.stringify(kept));
      await pause(page, 3000);
      await tap("#current .t", false);
      const again = await look();
      await page.click("#curfull");
      const closed = await look();
      await page.click("#navbtn");
      await pause(page, 300);
      const list = await page.evaluate(() => document.getElementById("app").classList.contains("nav-open"));
      check("AC-01 a phone: a tap on the full name and path slides the buttons back at once; ☰ opens the list", again.peek && !closed.peek && closed.tools && list, JSON.stringify({ again: again.peek, closed, list }));
    }
    check("AC-01 no page errors (header)", !f.errors.length, f.errors.join(" | "));
    await f.close();

    // its Claude Code works in a worktree below the pane's folder (its hooks said so)
    const AGENT = "/Users/alex/work/api/worktrees/fix";
    const moved = [group("main", [item(SID, "api", { sub: ["claude", "~/work/api"], index: "3", dir: "/Users/alex/work/api", agentDir: AGENT, agentFolder: "~/work/api/worktrees/fix" })])];
    const g = await openPage(browser, { device, layout: moved, hook: (m, say) => {
      if (m.t === "files") say({ t: "files", sid: SID, key: SID, cwd: "/Users/alex/work/api", home: "/Users/alex", host: null, agent: AGENT });
    } });
    await drawn(g.page);
    await pause(g.page, 300);
    const wide = !size.startsWith("390");
    const seen = () => g.page.evaluate(() => ({ dir: document.querySelector("#cursub .dir")?.textContent, copy: document.querySelector("#cursub .copydir")?.title,
      row: document.querySelector("#sessions .item .s .last")?.textContent, bar: document.querySelector("#sessions .item .pbar")?.title,
      root: window.__told ?? new URLSearchParams(new URL(document.getElementById("files").getAttribute("src") ?? "", location.href).search).get("cwd") }));
    // the loaded frame keeps its address: a folder after the first is told to it (views.js tellCwd)
    await g.page.evaluate(() => document.getElementById("files").contentWindow?.addEventListener("message", (e) => { if (e.data?.type === "fb-cwd") window.__told = e.data.path; }));
    const on = await seen();
    const filter = (q) => g.page.evaluate((q) => { const f = document.getElementById("filter"); f.value = q; f.dispatchEvent(new Event("input")); }, q);
    await filter("worktrees");
    await pause(g.page, 200);
    const found = await g.page.evaluate(() => document.querySelectorAll("#sessions .item").length);
    await filter("");
    await pause(g.page, 200);
    await g.page.evaluate(() => { const b = document.getElementById("followagent"); b.checked = false; b.dispatchEvent(new Event("change")); });
    await pause(g.page, 300);
    const off = await seen();
    check("AC-51 following the agent (the default): the header's folder and Files' root are where the agent works; off in the menu, the pane's",
      on.dir === "~/work/api/worktrees/fix" && on.copy === `Copy ${AGENT}` && (!wide || on.root === AGENT)
        && off.dir === "~/work/api" && off.copy === "Copy /Users/alex/work/api" && (!wide || off.root === "/Users/alex/work/api"), JSON.stringify({ on, off }));
    check("AC-01 following the agent: the row names the agent's folder, its bar that folder's, the filter finds it by it; off, the pane's",
      on.row === "~/work/api/worktrees/fix" && on.bar === "Folder ~/work/api/worktrees/fix" && found === 1
        && off.row === "~/work/api" && off.bar === "Folder ~/work/api", JSON.stringify({ on, off, found }));
    check("AC-51 no page errors (following the agent)", !g.errors.length, g.errors.join(" | "));
    await g.close();
  }
  // a tablet's header has a height of its own (layout.css)
  runningIn(`${name} 1180×820 touch`);
  const tablet = await openPage(browser, { device: TABLET, layout: LAYOUT });
  await drawn(tablet.page);
  await headerBar(tablet);
  await tablet.close();
  runningIn(name);
}
