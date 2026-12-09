// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// Page Up and Page Down (AC-03) against a fake terminumd (fake.mjs): in Claude Code's classic TUI
// they page the page's history and send nothing; with Shift, Option or Ctrl, with the hot keys
// panel's sticky Alt or Ctrl, from that panel, on Claude Code's alternate screen (its fullscreen
// TUI), in Codex's pane and in a shell's (a pager such as git log's less -X on the normal screen
// pages itself) they go to the pane; Home and End always go to the pane.

import { check, runningIn } from "./check.mjs";
import { drawn, group, item, line, openPage, pause, SCREEN, SIZES, THEME } from "./fake.mjs";

const HIST = Array.from({ length: 400 }, (_, i) => line(`history line ${i}`));
const ID = "tmux:local:terminum:%1";

/** The page with one pane (Claude Code's when agent is "claude"), 400 lines of history, the input holding the keys. */
async function opened(browser, device, agent) {
  const screen = (sid, alt) => ({ t: "screen", sid, full: true, n: SCREEN.length, cols: 80, rows: SCREEN.length, alt, ch: SCREEN.map((l, i) => [i, l]) });
  const layout = [group("main", [item(ID, "api", agent ? { agent, shell: false, sub: [agent, "~/work/api"] } : {})])];
  const f = await openPage(browser, { device, layout, onSub: (msg, say) => {
    say({ t: "theme", sid: msg.id, theme: THEME });
    say({ t: "hist", mode: "reset", sid: msg.id, first: 0, oldest: 0, truncated: false, lines: HIST });
    say(screen(msg.id, false));
    return true;
  } });
  const { page, sent } = f;
  await drawn(page);
  await page.evaluate(() => { document.getElementById("kbd").focus(); const t = document.getElementById("term"); t.scrollTop = t.scrollHeight; });
  await pause(page);
  const at = () => page.evaluate(() => {
    const t = document.getElementById("term");
    return { top: t.scrollTop, height: t.clientHeight, line: parseFloat(getComputedStyle(t).lineHeight) || 16 };
  });
  const typed = async (key) => {
    const from = sent.length;
    await page.keyboard.press(key);
    await pause(page);
    return sent.slice(from).filter((m) => m.t === "in").map((m) => m.data).join("");
  };
  const frame = async (alt) => { f.say(screen(ID, alt)); await pause(page); };
  return { f, at, typed, frame, fullScreen: () => frame(true) };
}

export async function webPageKeys(browser, name) {
  for (const [size, device] of SIZES) {
    runningIn(`${name} ${size}`);
    const c = await opened(browser, device, "claude");
    try {
      const end = await c.at();
      const upSent = await c.typed("PageUp"), up = await c.at();
      const want = end.height - end.line;
      check("AC-03 Page Up in Claude Code's classic TUI pages the history up by its height less a row, and sends nothing",
        upSent === "" && Math.abs(end.top - up.top - want) <= 2, JSON.stringify({ upSent, moved: end.top - up.top, want }));
      const downSent = await c.typed("PageDown"), down = await c.at();
      check("AC-03 Page Down pages it down again, and sends nothing",
        downSent === "" && Math.abs(down.top - up.top - want) <= 2, JSON.stringify({ downSent, moved: down.top - up.top }));
      const mods = [await c.typed("Shift+PageUp"), await c.typed("Alt+PageUp"), await c.typed("Control+PageDown")];
      check("AC-03 with Shift, Option or Ctrl they go to Claude Code", mods.join() === "\x1b[5;2~,\x1b[5;3~,\x1b[6;5~", JSON.stringify(mods));
      const homeEnd = [await c.typed("Home"), await c.typed("End")];
      check("AC-03 Home and End go to the pane (the input's start and end)", homeEnd.join() === "\x1b[H,\x1b[F", JSON.stringify(homeEnd));
      // a key just typed keeps the cursor's row in sight for a while: Page Up ends that, so Claude Code's next frame leaves the page where it is
      const typedEnd = await c.at();
      await c.typed("PageUp");
      const paged = await c.at();
      await c.frame(false);
      const framed = await c.at();
      check("AC-03 Page Up right after a key the pane got stays paged when the next frame comes",
        paged.top < typedEnd.top - 100 && Math.abs(framed.top - paged.top) <= 2, JSON.stringify({ typedEnd: typedEnd.top, paged: paged.top, framed: framed.top }));
      const tap = (label) => c.f.page.evaluate((l) => [...document.querySelectorAll("button.key")].find((b) => b.textContent === l).click(), label);
      await tap("Alt");
      const sticky = await c.typed("PageUp");
      await tap("Ctrl");
      const stickyCtrl = await c.typed("PageDown");
      const panel = [];
      for (const label of ["PgUp", "PgDn"]) { const from = c.f.sent.length; await tap(label); await pause(c.f.page); panel.push(c.f.sent.slice(from).filter((m) => m.t === "in").map((m) => m.data).join("")); }
      check("AC-03 with the hot keys panel's sticky Alt or Ctrl, Page Up and Page Down go to Claude Code",
        sticky === "\x1b\x1b[5~" && stickyCtrl === "\x1b[6~", JSON.stringify([sticky, stickyCtrl]));
      check("AC-03 the hot keys panel's PgUp and PgDn go to Claude Code", panel.join() === "\x1b[5~,\x1b[6~", JSON.stringify(panel));
      await c.fullScreen();
      const full = [await c.typed("PageUp"), await c.typed("PageDown")];
      check("AC-03 on Claude Code's alternate screen (its fullscreen TUI) they go to it", full.join() === "\x1b[5~,\x1b[6~", JSON.stringify(full));
      check("AC-03 no page errors (Claude Code)", c.f.errors.length === 0, c.f.errors.join("; "));
    } finally {
      await c.f.close();
    }
    const x = await opened(browser, device, "codex");
    try {
      const codex = [await x.typed("PageUp"), await x.typed("PageDown")];
      check("AC-03 in Codex's pane on the normal screen they go to Codex", codex.join() === "\x1b[5~,\x1b[6~", JSON.stringify(codex));
    } finally {
      await x.f.close();
    }
    const s = await opened(browser, device, null);
    try {
      const before = await s.at(), shell = [await s.typed("PageUp"), await s.typed("PageDown")];
      check("AC-03 in a shell's pane on the normal screen (a pager such as git log's) they go to the pane",
        shell.join() === "\x1b[5~,\x1b[6~" && before.top > 0, JSON.stringify({ shell, before: before.top }));
      check("AC-03 no page errors (shell)", s.f.errors.length === 0, s.f.errors.join("; "));
    } finally {
      await s.f.close();
    }
  }
}
