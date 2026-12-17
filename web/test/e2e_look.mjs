// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// Layout guards (docs/UI-GUIDELINES.md §6) against a fake terminumd (fake.mjs), at a wide and a
// phone size: controls of one kind look alike, a primary button stands out from Cancel, a
// phone's targets are finger-sized, a long toast stays on the screen, waiting cards never cover
// the banners. They check computed styles and boxes, which behavior checks never look at.

import { check, runningIn } from "./check.mjs";
import { drawn, group, item, LAYOUT, openPage, pause, SIZES, pressFoot } from "./fake.mjs";

const HOST = group("devbox", [item("tmux:devbox:default:%1", "build", { host: "devbox" })],
  { host: "devbox", session: "terminum", state: "attached", others: 2, server: "devbox:default", attach: "ssh -t -- devbox \"tmux attach -t '=terminum'\"" });
const ASKING = group("asks", [item("tmux:local:terminum:%7", "claude", { agent: "claude", shell: false, state: "waiting" })]);
const AGENTS = group("agents", [item("tmux:local:terminum:%8", "Claude Code", { agent: "claude", shell: false }),
  item("tmux:local:terminum:%9", "Codex", { agent: "codex", shell: false, index: "2" }),
  item("tmux:local:terminum:%10", "OpenCode", { sub: ["opencode", "~/p"], shell: false, index: "3" }), item("tmux:local:terminum:%11", "OpenCode", { index: "4" })]);

/** Every visible button under `sel` smaller than `least` px tall: "id-or-class:height" (a closed
 *  dialog in Safari stays laid out, out of sight: motion.css). */
const small = (page, sel, least) => page.evaluate(([sel, least]) => [...document.querySelectorAll(sel)]
  .filter((b) => b.offsetParent && b.getClientRects().length && getComputedStyle(b).visibility === "visible")
  .map((b) => [b.id || b.className || b.textContent.trim().slice(0, 20), Math.round(b.getBoundingClientRect().height)])
  .filter(([, h]) => h < least).map(([n, h]) => `${n}:${h}`), [sel, least]);

export async function webLook(browser, name) {
  for (const [size, device] of SIZES) {
    runningIn(`${name} ${size}`);
    const phone = size.startsWith("390");
    const f = await openPage(browser, { device, layout: [...LAYOUT, HOST, AGENTS] });
    const { page } = f;
    await drawn(page);

    const { dialogs, notice } = await page.evaluate(() => {
      const fill = (b) => getComputedStyle(b).backgroundColor;
      const dialogs = [...document.querySelectorAll("dialog:not(#noticebox)")].filter((d) => d.querySelector(".actions .primary")).map((d) => {
        const primary = d.querySelector(".actions .primary"), other = d.querySelector(".actions button:not(.primary)");
        return [d.id, fill(primary), other && fill(other)];
      });
      // AC-208, AC-306. Restart is hidden until an eligible notice arrives.
      const [close, extra] = document.querySelectorAll("#noticebox .actions button:not([hidden])");
      const notice = close?.matches("#noticeclose.primary") && !extra ? [fill(close), fill(document.querySelector("#newsess .primary"))] : [];
      return { dialogs, notice };
    });
    // what runs in a pane: a coding agent's mark (an image of web/static/agents), else the terminal icon; the header says it too
    await page.waitForFunction(() => [...document.querySelectorAll("#sessions .agmark img")].every((i) => i.complete), null, { timeout: 5000 }).catch(() => {});
    const marks = await page.evaluate(() => Object.fromEntries([...document.querySelectorAll("#sessions .item")].map((b) => {
      const m = b.querySelector(".head .agmark"), img = m?.querySelector("img");
      return [b.dataset.id.split(":").pop(), img ? `${img.getAttribute("src")}:${img.naturalWidth > 0}` : m?.querySelector("svg.lu") ? "terminal" : "-"];
    })));
    const header = await page.evaluate(() => document.querySelector("#curagent svg.lu, #curagent img")?.tagName);
    check("look: a row shows Claude Code's, Codex's or OpenCode's mark (by its program, not a shell's title), else the terminal icon; the header shows the shown pane's",
      marks["%8"] === "agents/claude.svg:true" && marks["%9"] === "agents/codex.svg:true" && marks["%10"] === "agents/opencode.svg:true"
        && marks["%11"] === "terminal" && marks["%1"] === "terminal" && !!header, JSON.stringify({ marks, header }));

    check("look: dialogs with Cancel distinguish it from the primary button", dialogs.length >= 3 && dialogs.every(([, p, c]) => c && p !== c),
      JSON.stringify(dialogs));
    check("look: the agent notice has one filled Close button", notice.length === 2 && notice[0] === notice[1] && notice[0] !== "rgba(0, 0, 0, 0)", JSON.stringify(notice));
    // one kind (UI-GUIDELINES §5): every dialog and foot form has a title and × in its head, its fields
    // one look, Cancel before the primary; the primary in the hue of what opened it
    const kind = await page.evaluate(() => {
      const st = (el) => { const c = getComputedStyle(el); return [c.fontFamily, c.fontSize, c.paddingTop, c.paddingLeft, c.backgroundColor, c.borderRadius].join("|"); };
      const boxes = [...document.querySelectorAll("dialog.dlg, .footform")];
      const shown = boxes.map((b) => { const was = b.hidden; b.hidden = false; return was; });   // a hidden form computes too, but its fields must be laid out
      const out = {
        heads: boxes.filter((b) => !(b.querySelector(".dhead h2") && b.querySelector(".dhead .x"))).map((b) => b.id),
        fields: [...new Set([...document.querySelectorAll(":is(dialog.dlg, .footform) .field:not(.lead)")].map(st))],
        // a phone's window holds its ways on in its head's bar (phonewin.js): the primary is the last there; + Session's
        // agents' window has no primary key: each tile is its choice (terminum-dispatcher.md AC-142)
        order: [...document.querySelectorAll(":is(dialog.dlg:not(#agentpick), .footform) .actions:not(.barkeys)")].filter((a) => (a.closest("dialog, .footform").querySelector(".barkeys") ?? a).lastElementChild?.classList.contains("primary") === false).map((a) => a.parentElement.closest("[id]").id),
        ask: [getComputedStyle(document.querySelector("#askbox .primary")).backgroundColor, getComputedStyle(document.getElementById("askfab")).backgroundColor],
      };
      boxes.forEach((b, i) => { b.hidden = shown[i]; });
      return out;
    });
    check("look: every dialog and foot form has a title and × in its head; its fields look alike; Cancel, then the primary",
      kind.heads.length === 0 && kind.fields.length === 1 && kind.order.length === 0, JSON.stringify(kind));
    check("look: Ask's primary is the Ask button's blue", kind.ask[0] === kind.ask[1], kind.ask.join(" vs "));
    // a field has no line round it (a border, an outline, a hard ring): soft shadows only, at rest and in focus
    const lines = await page.evaluate(() => {
      const d = document.getElementById("convertbox"); d.showModal();
      const f = document.getElementById("converttitle"), at = (e) => { const c = getComputedStyle(e); return [c.borderTopStyle, c.outlineStyle, c.boxShadow]; };
      const rest = at(f); f.focus(); const focus = at(f); d.close();
      return { rest, focus };
    });
    const ring = (s) => /\b0px 0px 0px [1-9]/.test(s);   // a spread with no blur: a line
    check("look: a field is edged by soft shadows only, no line round it at rest or in focus (a glow in focus)",
      [lines.rest, lines.focus].every(([b, o, s]) => b === "none" && o === "none" && !ring(s)) && lines.focus[2] !== lines.rest[2] && /\b8px\b/.test(lines.focus[2]),
      JSON.stringify(lines));
    // contrast.js makes a theme's colors read on its background: a link too dark for a dark one is
    // lightened; a white cursor on a white one (the accent, a primary key's fill under the
    // background's color: New session's Create was white on white) gives way to the text color
    const themed = await page.evaluate(async () => { const { pageColors, contrast } = await import("/contrast.js"); const root = document.documentElement;
      const css = root.style.cssText, cls = root.className, meta = document.querySelector('meta[name="theme-color"]').content;
      const hex = (c) => "#" + c.match(/[\d.]+/g).slice(0, 3).map((v) => Math.round(+v).toString(16).padStart(2, "0")).join("");
      pageColors({ bg: "#322925", fg: "#e2ded9", cursor: "#969486", dark: true, link: "#315f78" });
      const link = root.style.getPropertyValue("--link");
      pageColors({ bg: "#ffffff", fg: "#202020", cursor: "#ffffff", dark: false });
      const s = getComputedStyle(document.querySelector("#newsess .primary")), fill = hex(s.backgroundColor), ink = hex(s.color);
      root.style.cssText = css; root.className = cls; document.querySelector('meta[name="theme-color"]').content = meta;
      return { link: [link, contrast("#322925", link)], create: [fill, ink, contrast(fill, ink)] }; });
    check("look: a link the theme made too dark for a dark background is lightened to read (4.5:1)", themed.link[1] >= 4.5, themed.link.join(" "));
    check("look: a primary key's words read on its fill on a light theme with a white cursor (4.5:1)", themed.create[2] >= 4.5, themed.create.join(" "));
    // one type in every dialog: its text, fields and buttons in the terminal's font at its size (a field of 16 px stood out)
    const type = await f.page.evaluate(() => [...document.querySelectorAll("dialog:not(#rowmenu, #reportmenu)")].map((d) => {
      d.showModal();
      const cs = (e) => `${getComputedStyle(e).fontSize} ${getComputedStyle(e).fontFamily.split(",")[0]}`;
      const want = cs(d), odd = [...d.querySelectorAll("input:not([type=checkbox]), textarea, .actions button")].map((e) => [e.id || e.textContent.trim(), cs(e)]).filter(([, c]) => c !== want);
      d.close();
      return [d.id, want, odd];
    }));
    check("look: every dialog's fields and buttons share its type (the terminal's font, its size)", type.length >= 6 && type.every(([, w, odd]) => /TermFont/.test(w) && !odd.length),
      JSON.stringify(type));

    if (phone) { await page.click("#navbtn"); await pause(page, 300); }
    const head = await page.evaluate(() => [...document.querySelectorAll('#sessions .grp[data-wid="devbox/terminum"] h2 button:not(.toggle)')].map((b) => {
      const s = getComputedStyle(b);
      return [b.className, `${s.width} ${s.height} ${s.borderRadius} ${s.color}`];
    }));
    check("look: a group header's buttons (copy, import, New Window, ⋯) share one size, radius and color",
      head.length === 4 && head[0][0] === "new" && new Set(head.map(([, l]) => l)).size === 1, JSON.stringify(head));
    // AC-01: a host's name in its own saturated color, in its group's header and in its rows; every host hue reads (4.5:1)
    // on the list's own surface (--chrome) on a dark, a white and an off-white theme
    const hostc = await page.evaluate(async () => { const { pageColors, contrast } = await import("/contrast.js"); const { HOST_HUES } = await import("/dircolors.js"); const root = document.documentElement;
      const css = root.style.cssText, cls = root.className, meta = document.querySelector('meta[name="theme-color"]').content;
      const cx = document.createElement("canvas").getContext("2d", { willReadFrequently: true });
      const hex = (c) => { cx.clearRect(0, 0, 1, 1); cx.fillStyle = c; cx.fillRect(0, 0, 1, 1); return "#" + [...cx.getImageData(0, 0, 1, 1).data.slice(0, 3)].map((v) => v.toString(16).padStart(2, "0")).join(""); };
      const label = document.querySelector('#sessions .grp[data-wid="devbox/terminum"] h2 .label'), probe = document.createElement("span");
      label.after(probe);
      const read = () => { const bg = hex(getComputedStyle(root).getPropertyValue("--chrome").trim());
        const worst = Math.min(...HOST_HUES.map((h) => { probe.style.color = `oklch(var(--host-l) var(--host-c) ${h})`; return contrast(bg, hex(getComputedStyle(probe).color)); }));
        return [hex(getComputedStyle(label).color), hex(getComputedStyle(document.querySelector('#sessions .item[data-id="tmux:devbox:default:%1"] .host')).color), +worst.toFixed(2)]; };
      const dark = read();
      pageColors({ bg: "#ffffff", fg: "#202020", cursor: "#202020", dark: false });
      const light = read();
      pageColors({ bg: "#fdf6e3", fg: "#586e75", cursor: "#586e75", dark: false });
      const paper = read();
      probe.remove();
      root.style.cssText = css; root.className = cls; document.querySelector('meta[name="theme-color"]').content = meta;
      return { dark, light, paper }; });
    check("look: a host's name is in its own color in its group's header and rows, not the old violet; every host hue 4.5:1 on the list on a dark, a white and an off-white theme (AC-01)",
      [hostc.dark, hostc.light, hostc.paper].every(([l, r, c]) => l === r && l !== "#a98bff" && c >= 4.5) && hostc.dark[0] !== hostc.light[0], JSON.stringify(hostc));
    const counts = await page.evaluate(() => [...document.querySelectorAll("#sessions .grp h2 .count")].filter((c) => c.offsetParent).map((c) => Math.round(c.getBoundingClientRect().right)));
    check("look: the groups' counts end in one column, a header of four buttons among them", counts.length > 1 && Math.max(...counts) - Math.min(...counts) <= 1, JSON.stringify(counts));
    if (phone) {
      const list = await small(page, "#nav button:not(.item)", 40);
      await pressFoot(page, "#addhostbtn");
      const form = await small(page, "#addhost button", 40);
      await page.click("#addhost .dhead .x");   // a phone's window: × is its Cancel (terminum.md AC-173)
      await page.click("#drawerclose");
      await pause(page, 300);
      const bar = await small(page, "#bar button:not(.seg button)", 40);
      await page.click("#menubtn");
      const menu = await small(page, "#menu .row, #menu button:not(.seg button)", 40);
      const segs = await small(page, ".seg button", 34);
      await page.keyboard.press("Escape");
      check("look: on a phone every button of the list, a form, the header and the menu is at least 40px tall (a segment 34)",
        !list.length && !form.length && !bar.length && !menu.length && !segs.length, JSON.stringify({ list, form, bar, menu, segs }));
      // the header's title row: ☰, the title block, ✎ and ⋯ on one axis, ✎ as large as ☰ and ⋯; 8 px above it, between the rows and under the views
      const row = await page.evaluate(() => {
        document.getElementById("rename").hidden = false;
        const r = (s) => document.querySelector(s).getBoundingClientRect(), mid = (b) => Math.round(b.top + b.height / 2);
        const bar = r("#bar"), nav = r("#navbtn"), cur = r("#current"), ren = r("#rename"), menu = r("#menubtn"), views = r("#views");
        return { mids: [nav, cur, ren, menu].map(mid), sizes: [nav, ren, menu].map((b) => Math.round(b.height)),
          above: Math.round(nav.top - bar.top), between: Math.round(views.top - nav.bottom), under: Math.round(bar.bottom - views.bottom),
          left: Math.round(nav.left - bar.left), aligned: Math.round(nav.left) === Math.round(views.left) && Math.round(menu.right) === Math.round(views.right),
          clear: ren.right <= menu.left - 8 && ren.left >= cur.left };
      });
      check("look: on a phone the header's title row is on one axis, its keys one size, 8 px above, between and under its rows",
        new Set(row.mids).size === 1 && new Set(row.sizes).size === 1 && row.above === 8 && row.between === 8 && row.under === 8 && row.aligned && row.clear,
        JSON.stringify(row));
    }

    const toast = await page.evaluate(() => {
      const t = document.getElementById("toast");
      t.textContent = "A long message from terminumd: ".repeat(5);
      t.hidden = false;
      const r = t.getBoundingClientRect();
      t.hidden = true;
      return { left: Math.round(r.left), right: Math.round(r.right), width: innerWidth };
    });
    check("look: a long toast wraps inside the screen", toast.left >= 0 && toast.right <= toast.width, JSON.stringify(toast));

    if (!phone) {
      await page.click('#sessions .item[data-id="tmux:devbox:default:%1"]');
      await page.waitForSelector("#current .host", { timeout: 3000 }).catch(() => {});
      const shown = await page.evaluate(() => [document.querySelector("#current .host"), document.querySelector('#sessions .item[data-id="tmux:devbox:default:%1"] .host')]
        .map((e) => e && getComputedStyle(e).color));
      check("look: the shown pane's header names its host in the host's own color, as its row (AC-01)", !!shown[0] && shown[0] === shown[1], JSON.stringify(shown));
      f.say({ t: "layout", groups: [...LAYOUT, HOST, ASKING] });
      f.say({ t: "restore", report: { text: "Restored 2 sessions, 4 windows. ".repeat(3), sessions: 2, windows: 4, programs: [], errors: [], notes: [] } });
      await page.waitForSelector("#asks .ask:not([hidden])", { timeout: 6000 }).catch(() => {});
      const boxes = await page.evaluate(() => {
        const r = (id) => document.getElementById(id)?.getBoundingClientRect();
        const ask = document.querySelector("#asks .ask:not([hidden])")?.getBoundingClientRect(), banner = r("restored");
        const meets = (a, b) => !!(a && b && b.width && a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom);
        const term = r("term"), what = document.querySelector("#asks .ask:not([hidden]) .what"), icon = document.querySelector("#asks .ask:not([hidden]) .state svg");
        return { ask: !!ask, banner: meets(ask, banner), fabs: ["findfab", "splitfab", "sentfab", "attachfab", "marksfab", "remindfab"].filter((id) => meets(ask, r(id))),
          across: !!ask && ask.left >= term.left - 1 && ask.left <= term.left + 17 && ask.right <= term.right + 1 && ask.bottom <= term.top + 1 && ask.top >= banner.bottom - 1,
          oneLine: !!what && what.scrollHeight <= what.clientHeight + 1 && getComputedStyle(what).textOverflow === "ellipsis",
          yellow: !!icon && getComputedStyle(icon).color, shadow: ask && getComputedStyle(document.querySelector("#asks .ask:not([hidden])")).boxShadow };
      });
      check("AC-39 look: a waiting session's tile stands at the terminal's top within its width, from where its text starts, under the banners, one line ending in an ellipsis, no card's shadow; it covers neither the banners nor a floating button",
        boxes.ask && !boxes.banner && !boxes.fabs.length && boxes.across && boxes.oneLine && boxes.shadow === "none", JSON.stringify(boxes));
    }
    await f.close();
  }
}
