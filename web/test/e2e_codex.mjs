// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// Codex in a pane (AC-40) against a fake terminumd (fake.mjs), at a wide and a phone size: its
// own full screen (the alternate screen) stays in Lines mode, its input (the "›" row on a
// background of its own, or between two rules) is a box drawn between two lines as Claude Code's,
// where Enter tells what it sends (AC-90), and on a phone its
// footer waits behind ⓘ, also while it is typed into or works. Backspace over a selection in its
// input deletes exactly it (AC-40).

import { check, runningIn } from "./check.mjs";
import { drawn, group, item, line, openPage, pause, SIZES } from "./fake.mjs";

const SID = "tmux:local:terminum:%5";
const LAYOUT = [group("main", [item(SID, "Codex", { agent: "codex", shell: false, sub: ["node", "~/p"] })])];
const BG = "#1e1e1e";
const blank = { r: [], e: true };
/** Codex's screen: output, its input (typed, else its dim placeholder), its footer (a state word). */
const codex = (typed, state = "Ready") => [line("• Done: 56 tests pass."), blank, blank,
  { r: [["›", null, BG, 1], [" ", null, BG, 0], ...(typed ? [[typed, null, BG, 0], [" ", null, BG, 256]]
    : [["A", null, BG, 2 | 256], ["sk Codex to do anything", null, BG, 2]])], e: true },
  blank, line(`  GPT-6.1 high · ~/p · main · ${state} · Context 61% left`), line("  ← for agents · ? for shortcuts")];

export async function webCodex(browser, name) {
  for (const [size, device] of SIZES) {
    runningIn(`${name} ${size}`);
    const phone = size.startsWith("390");
    const f = await openPage(browser, { device, layout: LAYOUT, onSub: (m) => m.id === "second" });
    const { page } = f;
    await drawn(page);
    const frame = (rows) => f.say({ t: "screen", sid: SID, full: true, n: rows.length, cols: 60, rows: rows.length, alt: true, ch: rows.map((r, i) => [i, r]) });
    const shownText = (t) => page.waitForFunction((t) => document.getElementById("screen").textContent.includes(t), t, { timeout: 3000 }).catch(() => {});
    frame(codex(""));                                            // idle: its status lines are learnt
    await shownText("Ask Codex");
    await pause(page, 200);
    const look = () => page.evaluate(() => {
      const t = document.getElementById("term"), box = document.querySelector("#screen .blk.inbox"), vis = (e) => getComputedStyle(e).display !== "none";
      const edges = [...document.querySelectorAll("#screen .ln.boxedge")];
      return { screenmode: t.classList.contains("screenmode"), box: !!box?.textContent.includes("›"), edges: edges.length,
        lines: edges.every((e) => getComputedStyle(e).backgroundImage.includes("gradient")),
        edgesShown: edges.some((e) => vis(e) && e.getBoundingClientRect().width > 200 && e.getBoundingClientRect().height >= 10),
        foot: [...document.querySelectorAll("#screen .blk.foot .ln")].map(vis), fab: vis(document.getElementById("footfab")),
        mark: document.getElementById("curscreen").getBoundingClientRect().width };
    });
    const idle = await look();
    frame(codex("fix the tests", "Working"));                    // typed into while it works: its state word changed
    await shownText("Working");
    await pause(page, 200);
    const busy = await look();
    check("Codex: its own full screen stays in Lines mode, no full-screen mark (AC-05); its input is a box between two lines, as Claude Code's",
      !idle.screenmode && !idle.mark && idle.box && idle.edges === 2 && idle.lines && (phone ? !idle.edgesShown : idle.edgesShown), JSON.stringify(idle));
    if (phone) check("Codex: on a phone its footer waits behind ⓘ, also while it is typed into and works",
      idle.foot.join() === "false,false" && busy.foot.join() === "false,false" && idle.fab && busy.fab, JSON.stringify({ idle, busy }));
    else check("Codex: on a computer its footer stays in sight", idle.foot.join() === "true,true" && busy.foot.join() === "true,true", JSON.stringify({ idle, busy }));
    if (!phone) {
      await page.mouse.move(400, 300);
      await page.mouse.wheel(0, -400);
      await pause(page, 200);
      const note = await page.evaluate(() => !document.getElementById("toast").hidden && document.getElementById("toast").textContent);
      check("Codex: scrolling up on its alternate screen (no scrollback) says why and how", typeof note === "string" && note.includes("codex -c tui.alternate_screen=never"), String(note));
      // a selection in its input (an emoji in it) and Backspace: ← to its end, a backspace a character
      const typed = "fix the 😀 parser bug", G = (t) => [...new Intl.Segmenter().segment(t)].map((x) => x.segment);
      frame(codex(typed));
      await shownText("parser");
      const from = f.sent.length;
      const selected = await page.evaluate(() => {
        const walk = document.createTreeWalker(document.getElementById("screen"), NodeFilter.SHOW_TEXT);
        let t = walk.nextNode();
        while (t && !t.data.includes("😀")) t = walk.nextNode();
        if (!t || !t.data.includes("bug")) return false;
        const r = document.createRange(); r.setStart(t, t.data.indexOf("😀")); r.setEnd(t, t.data.indexOf("bug"));
        document.activeElement?.blur(); getSelection().removeAllRanges(); getSelection().addRange(r);
        return true;
      });
      await page.keyboard.press("Backspace");
      await pause(page, 200);
      const keys = f.sent.slice(from).filter((m) => m.t === "in" && m.data).map((m) => m.data);
      const g = G(typed), a = G(typed.slice(0, typed.indexOf("😀"))).length, b = G(typed.slice(0, typed.indexOf("bug"))).length;
      check("Codex: Backspace over a selection in its input (an emoji in it) deletes exactly it",
        selected && keys.length === 1 && keys[0] === "\x1b[D".repeat(g.length - b) + "\x7f".repeat(b - a), JSON.stringify({ selected, keys }));
      // measured (codex 0.177): a line ended with Ctrl+J, the cursor on its empty next row, which tmux gives blank
      const two = codex("fix the line now");
      two[3].r.pop();
      two.splice(4, 0, { r: [["  ", null, null, 0], [" ", null, null, 256]], e: true });
      frame(two);
      await shownText("line now");
      await pause(page, 1700);                                   // past the wait for the cut above to show (boxnav.js ARRIVE)
      const at = f.sent.length;
      const picked = await page.evaluate(() => {
        const walk = document.createTreeWalker(document.getElementById("screen"), NodeFilter.SHOW_TEXT);
        let t = walk.nextNode();
        while (t && !t.data.includes("line now")) t = walk.nextNode();
        if (!t) return false;
        const r = document.createRange(); r.setStart(t, t.data.indexOf("line")); r.setEnd(t, t.data.indexOf("now"));
        document.activeElement?.blur(); getSelection().removeAllRanges(); getSelection().addRange(r);
        return !!document.querySelector("#screen .blk.inbox .cur");
      });
      await page.keyboard.press("Delete");
      await pause(page, 200);
      const sent = f.sent.slice(at).filter((m) => m.t === "in" && m.data).map((m) => m.data);
      check("Codex: Delete over a selection deletes it with the cursor on an empty line of the input (AC-40)",
        picked && sent.length === 1 && sent[0] === "\x1b[D".repeat(4) + "\x7f".repeat(5), JSON.stringify({ picked, sent }));
    }
    // codex 0.178 (measured in tmux): its input between two rules, no background, as Claude Code's
    const rule = line("─".repeat(60));
    const ruled = [line("• Done: 56 tests pass."), blank, rule, { r: [["›", null, null, 1], [" explain the retry", null, null, 0], [" ", null, null, 256]], e: true }, rule,
      line("  GPT-6.1 high · ~/p · main · Ready · Context 61% left"), line("  ← for agents · ? for shortcuts")];
    f.say({ t: "screen", sid: SID, full: true, n: ruled.length, cols: 60, rows: ruled.length, alt: false, ch: ruled.map((r, i) => [i, r]) });
    await shownText("explain the retry");
    await pause(page, 200);
    const boxed = await look(), k = f.sent.length;
    await page.focus("#kbd");
    await page.keyboard.press("Enter");
    await pause(page, 150);
    const after = f.sent.slice(k), told = after.find((m) => m.t === "sent");
    check("Codex: its input between two rules is its box too, and Enter there tells its text and the line it began on, before the key (AC-90)",
      boxed.box && boxed.edges === 0 && told?.text === "explain the retry" && told.agent === "codex" && Number.isInteger(told.line)
      && after.findIndex((m) => m.t === "sent") < after.findIndex((m) => m.t === "in"), JSON.stringify({ boxed, after }));
    await setupNotices(f, frame, phone);
    check("Codex: no page errors", !f.errors.length, f.errors.join(" | "));
    await f.close();
  }
  runningIn(name);
}

// AC-208. Codex 0.178 in tmux, including lines wrapped at 45 columns.
async function setupNotices(f, frame, phone) {
  const { page, sent } = f, start = sent.length;
  const notice = page.locator("#codexnotice");
  const show = async (...lines) => {
    frame(lines.map((s) => line(s)));
    await page.waitForFunction((s) => document.querySelector("#screen").textContent === s, lines.join(""), { timeout: 3000 });
    return notice.isVisible();
  };
  const review = ["  Hooks need review", "  11 hooks are new or changed.", "› 1. Review hooks", "  2. Trust all and continue"];
  const opened = await show(...review);
  const fits = await notice.evaluate((b) => {
    const r = b.getBoundingClientRect(), x = b.querySelector("button")?.getBoundingClientRect();
    return r.top >= document.querySelector("#bar").getBoundingClientRect().bottom && r.bottom <= document.querySelector("#term").getBoundingClientRect().top + 1
      && r.right <= innerWidth && b.scrollWidth <= b.clientWidth && x && (!matchMedia("(pointer: coarse)").matches || Math.min(x.width, x.height) >= 44);
  });
  const advice = await notice.textContent();
  check("AC-208: hook review above the terminal, reachable close, hook and MCP instructions", opened && fits && advice.includes("/hooks") && advice.includes("/mcp"));
  if (opened) await notice.locator("button").click();
  check("AC-208: dismissal survives a redraw", !(await show(...review, "  enter confirm · esc skip")));
  check("AC-208: the event list warns against blanket trust", await show("  ⚠ 11 hooks need review before they can", "  run.", "  t trust all · enter review · esc close")
    && (await notice.textContent()).includes("Enter"));
  check("AC-208: returning to a dismissed prompt replaces event-list instructions", await show(...review) && (await notice.textContent()) === advice);
  check("AC-208: individual hook, no command echoed", await show("  1 hook needs review before it can run.", "  Command   sample-command", "  t trust · esc back")
    && !(await notice.textContent()).includes("sample-command"));
  check("AC-208: input and unrelated warnings clear the hint", !(await show("› Hooks need review", "  ⚠ 1 warning · f2 to view", "  MCP client for `other` failed to start")));
  check("AC-208: a wrapped startup failure and a timeout point to /mcp", await show("  MCP client for `terminum` failed to", "  start: example")
    && (await notice.textContent()).includes("/mcp") && await show("⚠ MCP client for `terminum` timed out after 10 seconds."));
  const failed = "  • terminum: failed (0 tools)";
  check("AC-208: latest /mcp result wins", await show(failed) && !(await show(failed, "  • terminum: connected (4 tools)")));
  const layout = (agent) => f.say({ t: "layout", groups: [group("main", [item(SID, "first", { agent }), item("second", "second", { agent: "codex" })])] });
  await show(...review);
  layout(null);
  await notice.waitFor({ state: "hidden", timeout: 3000 });
  layout("codex");
  await notice.waitFor({ state: "visible", timeout: 3000 });
  check("AC-208: advice follows the foreground agent and never types into the pane", !sent.slice(start).some((m) => ["in", "paste"].includes(m.t)));
  if (!phone) {
    await page.click("#sessions .item[data-id='second']");
    check("AC-208: switching panes clears the hint before the next screen", !await notice.isVisible() && (await page.locator("#screen").textContent()).includes("Hooks need review"));
  }
}
