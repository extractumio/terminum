// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// A coding agent's context compactions (terminum-agents.md AC-293, compacts.js) against a fake
// terminumd (fake.mjs), at both sizes, dark and light: one dot each in the terminal's left gutter,
// from its bottom corner up, readable but quiet; at most 24, its title saying how many; none for a
// pane that never compacted, or another pane shown.
import { check, runningIn } from "./check.mjs";
import { drawn, group, item, openPage, pause, shot, SIZES, THEME } from "./fake.mjs";

const SID = "tmux:local:terminum:%1", OTHER = "tmux:local:terminum:%2";
const layout = (n) => [group("main", [item(SID, "api", { sub: ["claude", "~/work/api"], agent: "claude", shell: false, compactions: n }),
  item(OTHER, "web", { sub: ["zsh", "~/work/web"] })])];
const LIGHT = { ...THEME, bg: "#ffffff", fg: "#1f2328", dark: false };

/** sRGB channel 0…1 → linear, for WCAG luminance. */
const lin = (v) => (v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);
const lum = ([r, g, b]) => 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b);
/** A computed color ("rgb(…)" or "color(srgb …)") as [r, g, b], each 0…1. */
function channels(css) {
  const srgb = /color\(srgb ([\d.]+) ([\d.]+) ([\d.]+)/.exec(css);
  if (srgb) return srgb.slice(1, 4).map(Number);
  return (/rgba?\((\d+), (\d+), (\d+)/.exec(css) ?? [0, 0, 0, 0]).slice(1, 4).map((v) => v / 255);
}
const ratio = (a, b) => { const [x, y] = [lum(channels(a)), lum(channels(b))]; return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05); };

const look = (page) => page.evaluate(() => {
  const box = document.getElementById("compacts"), dots = [...box.querySelectorAll("i")].map((d) => d.getBoundingClientRect());
  const term = document.getElementById("term").getBoundingClientRect(), text = document.querySelector("#screen .ln span")?.firstChild;
  const r = new Range();
  if (text) { r.setStart(text, 0); r.setEnd(text, 1); }
  return { shown: !box.hidden && getComputedStyle(box).display !== "none", n: dots.length, title: box.title, label: box.ariaLabel,
    size: dots.length ? [Math.round(dots[0].width), Math.round(dots[0].height)] : null,
    upward: dots.every((d, i) => !i || d.bottom < dots[i - 1].top),
    gutter: dots.every((d) => d.left >= term.left && d.right <= r.getBoundingClientRect().left),
    corner: dots.length ? Math.round(term.bottom - dots[0].bottom) : null,
    inside: dots.every((d) => d.top >= term.top && d.bottom <= term.bottom),
    dot: dots.length ? getComputedStyle(box.querySelector("i")).backgroundColor : null, bg: getComputedStyle(document.getElementById("term")).backgroundColor };
});

export async function webCompacts(browser, name) {
  for (const [size, device] of SIZES) {
    for (const [tone, theme] of [["dark", THEME], ["light", LIGHT]]) {
      runningIn(`${name} ${size} ${tone}`);
      const f = await openPage(browser, { device, layout: layout(3), hook: (m, say) => { if (m.t === "sub") say({ t: "theme", sid: m.id, theme }); } });
      const { page } = f;
      await drawn(page);
      await pause(page, 300);
      const three = await look(page);
      await shot(page, `compacts-${size}-${tone}`);
      check(`AC-293 ${size} ${tone}: three compactions, three 4 px dots up from the terminal's bottom left, in its gutter left of the text`,
        three.shown && three.n === 3 && JSON.stringify(three.size) === "[4,4]" && three.upward && three.gutter && three.inside && three.corner < 80
          && three.title === "Context compacted 3 times" && three.label === three.title, JSON.stringify(three));
      const contrast = ratio(three.dot, three.bg);
      check(`AC-293 ${size} ${tone}: the dots read (≥ 3:1) without the text's weight (< 4.5:1)`, contrast >= 3 && contrast < 4.5, `${contrast.toFixed(2)} ${three.dot} on ${three.bg}`);
      if (tone === "dark") {
        f.say({ t: "layout", groups: layout(30) });
        await pause(page, 300);
        const many = await look(page);
        check(`AC-293 ${size}: 30 compactions draw 24 dots, inside the terminal; the title says 30`,
          many.shown && many.n === 24 && many.inside && many.title === "Context compacted 30 times", JSON.stringify(many));
        f.say({ t: "layout", groups: layout(1) });
        await pause(page, 300);
        const one = await look(page);
        check(`AC-293 ${size}: one compaction, one dot`, one.shown && one.n === 1 && one.title === "Context compacted once", JSON.stringify(one));
        f.say({ t: "layout", groups: layout(undefined) });
        await pause(page, 300);
        const none = await look(page);
        check(`AC-293 ${size}: a pane that never compacted shows none`, !none.shown, JSON.stringify(none));
      }
      await f.close();
    }
  }
}
