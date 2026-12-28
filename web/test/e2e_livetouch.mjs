// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// AC-13 on real Claude Code (default TUI): a touch screen types into a window a computer sized.
import { check, until } from "./check.mjs";

/** `page` (a computer's) shows `pane`, where Claude Code printed an answer: its key sizes the window; a
 *  phone's page then opens the pane and types: the window stays as it is and no line of the answer is
 *  printed again or lost; the computer types again: its width stays. */
export async function touchTypes(page, tmux, pane, signIn) {
  const size = () => tmux("display", "-p", "-t", pane, "#{window_width}x#{window_height}");
  // the answer's lines in the history and on the screen: how many, and how many of them differ
  const answer = () => { const got = tmux("capture-pane", "-p", "-J", "-S", "-", "-E", "-", "-t", pane).split("\n").flatMap((l) => l.match(/tall line \d+ of the answer/g) ?? []); return `${got.length}/${new Set(got).size}`; };
  /** A key typed on `p` and taken back; whether Claude Code's input showed it. A resize it caused would be there after. */
  const key = async (p) => {
    await p.evaluate(() => document.getElementById("kbd").focus());
    await p.keyboard.type("y");
    const reached = await until(() => /^\s*❯\s+y\s*$/m.test(tmux("capture-pane", "-p", "-t", pane)), 5000);
    await p.waitForTimeout(1500);
    await p.keyboard.press("Backspace");
    await p.waitForTimeout(1000);
    return reached;
  };
  await key(page);                                               // the computer's grid, whatever the window had
  const before = size(), held = answer();
  const browser = page.context().browser();
  const phone = await browser.newContext({ viewport: { width: 390, height: 844 }, isMobile: browser.browserType().name() === "chromium", hasTouch: true, reducedMotion: "reduce" });
  try {
    const p = await phone.newPage();
    await signIn(p);
    await p.evaluate((sel) => document.querySelector(sel).click(), `#sessions .item[data-id$=":${pane}"]`);
    const shown = await until(() => p.evaluate(() => document.getElementById("term").classList.contains("reflow") && document.querySelectorAll("#screen .ln").length > 3), 8000);
    const typed = await key(p);
    check("AC-13 real claude (default): a touch screen that types into a window a computer sized leaves it as it is, its view re-flowing the pane",
      shown && typed && size() === before && Number(before.split("x")[0]) > 60, JSON.stringify({ shown, typed, before, now: size() }));
    check("AC-13 real claude (default): and no line of the answer is printed again or lost", parseInt(held, 10) > 80 && answer() === held, `${held} -> ${answer()}`);
  } finally { await phone.close(); }
  // its width alone: a notice above the terminal that came or went meanwhile changes the rows the computer's view holds
  await key(page);
  const cols = (grid) => grid.split("x")[0];
  check("AC-13 real claude (default): the computer's next key changes no width either", cols(size()) === cols(before), JSON.stringify({ before, now: size(), held, answer: answer() }));
}
