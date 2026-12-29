// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// terminum-agents.md AC-39 and terminum-kanban.md AC-117 against a fake terminumd (fake.mjs): a waiting line names its
// project, "<name>:" (32 characters at most, then "…") and a round 8 px dot in its color before its mark, no stripe along its
// side; a session in no project and a task in Default have neither; a rename shows in place.
import { check, runningIn, until } from "./check.mjs";
import { drawn, fakeBoard, group, item, openPage, ORIGIN, SIZES, THEME } from "./fake.mjs";

const ID = (n) => `tmux:local:terminum:%${n}`;
const asking = (n, title) => item(ID(n), title, { index: String(n), state: "waiting" });
const LONG = "Customer portal redesign and migration plan";        // 43 characters
const projects = (name) => ({ t: "projects", items: [
  { id: "pa", name: "Terminum", color: 0, host: null, dir: "", members: [ID(4)] },
  { id: "pb", name, color: 3, host: null, dir: "", members: [ID(5)] }], order: [] });
const marks = (lines) => ({ t: "taskmarks", marks: {}, counts: {}, waiting: lines.length, failed: 0, lines });
const tline = (id, project) => ({ id, project, failed: false, words: `${id} waits for you`, key: `1|${id}` });

/** Where the buttons float, the lines are folded into counters (AC-117): the yellow one opens them. */
const reveal = async (page, kind = "waiting") => { if (await page.isVisible(`#askcount [data-kind="${kind}"]`) && !(await page.isVisible("#asks"))) await page.click(`#askcount [data-kind="${kind}"]`); };

/** The lines shown; `hues`: each project's own, by its color's place (listparts.js PROJECT_HUES), read apart from the lines. */
const lines = (page, hues = { pa: 25, pb: 85 }) => page.evaluate((hues) => [...document.querySelectorAll("#asks .ask:not([hidden])")].map((c) => {
  const r = c.getBoundingClientRect(), m = c.querySelector(".state").getBoundingClientRect(), p = c.querySelector(".proj");
  const ink = c.style.getPropertyValue("--proj"), d = getComputedStyle(c, "::before");
  const probe = (v) => { const e = document.createElement("div"); e.style.color = v; document.body.append(e); const x = getComputedStyle(e).color; e.remove(); return x; };   // outside the lines: they are watched
  return { text: c.querySelector(".go").textContent, name: p?.textContent ?? null, title: c.querySelector(".go").title, markAt: Math.round(m.left - r.left),
    // the dot: seen, round, 8 px, its project's color, on the line's middle, inside the line and ending before the mark; no stripe along the side
    dot: `${d.width} ${d.height} ${d.borderRadius} ${d.opacity} ${d.visibility}` === "8px 8px 50% 1 visible" && d.backgroundColor === probe(`oklch(var(--proj-l) var(--proj-c) ${hues[c.dataset.proj]})`)
      && getComputedStyle(c).boxShadow === "none" && parseFloat(d.left) >= 2 && c.clientLeft + parseFloat(d.left) + 8 < m.left - r.left
      && Math.abs(c.clientTop + parseFloat(d.top) + parseFloat(d.marginTop) + 4 - r.height / 2) <= 1,
    plain: d.content === "none",
    ink, nameW: p ? p.getBoundingClientRect().width / r.width : 0, weight: p ? getComputedStyle(p).fontWeight : null, h: Math.round(r.height) };
}), hues);

export async function webBannerProj(browser, name) {
  for (const [size, device] of SIZES) {
    const at = `(${name} ${size})`;
    runningIn(`${name} ${size}`);
    const f = await openPage(browser, { device });
    const { page } = f;
    await drawn(page);
    f.say(projects(LONG));
    f.say({ t: "layout", groups: [group("main", [item(ID(1), "api"), item(ID(7), "critic", { index: "7", state: "waiting", review: true }),
      item(ID(8), "judge", { index: "8", state: "failed", review: true }), asking(4, "build"), asking(5, "portal"), asking(6, "scratch")])] });
    await until(async () => (await page.locator('#askcount [data-kind="waiting"]').isVisible()) || (await lines(page)).length === 3, 6000);
    await reveal(page);
    await until(async () => (await lines(page)).length === 3, 6000);
    let got = await lines(page);
    const every = await page.evaluate(() => [...document.querySelectorAll("#asks .ask")].map((c) => c.textContent));   // hidden ones too
    check(`AC-251 ${at} a design's review that stopped at a question or failed is no line and in no count: no human answers it`,
      got.length === 3 && every.length === 3 && !every.some((words) => /critic|judge|more/.test(words)), JSON.stringify(every));
    const by = (t) => got.find((l) => l.text.includes(t));
    check(`AC-39 ${at} a session of a project: "<name>:" before its words, weight 600, a round dot in its color before its mark, no stripe along its side`,
      by("build")?.text.startsWith("Terminum:build waits") && by("build").name === "Terminum:" && by("build").weight === "600" && by("build").dot, JSON.stringify(got));
    check(`AC-39 ${at} a name over 32 characters: its first 32, then "…:", the key's title the whole name`,
      by("portal")?.name === `${[...LONG].slice(0, 32).join("").trimEnd()}…:` && by("portal").title === `Open portal (${LONG})`, JSON.stringify(by("portal")));
    // lines: every mark where the terminal's text starts, the dot in the gutter; tiles have none, so a project's mark stands after its dot
    const tiles = await page.evaluate(() => matchMedia("(hover: hover) and (min-width: 861px)").matches);
    check(`AC-39 ${at} a session in no project: no dot, no name; ${tiles ? "a project's tiles' marks 12 px further in, after their dots" : "its mark where the others' stand"}`,
      by("scratch")?.name === null && !by("scratch").ink && by("scratch").plain && by("build").markAt === by("portal").markAt && by("build").markAt - by("scratch").markAt === (tiles ? 12 : 0), JSON.stringify(got));
    if (size.startsWith("390")) check(`AC-39 ${at} on a phone the name takes at most 45% of the line, nothing scrolls sideways`,
      by("portal").nameW <= 0.451 && await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), JSON.stringify(by("portal")));
    await page.evaluate(() => { window.__kept = [...document.querySelectorAll("#asks .ask")].find((c) => c.textContent.includes("portal")); });
    f.say(projects("Billing"));
    check(`AC-39 ${at} a rename shows in place, the line not added anew`,
      await until(async () => (await lines(page)).some((l) => l.name === "Billing:")) && await page.evaluate(() => window.__kept?.isConnected && window.__kept.textContent.startsWith("Billing:")), JSON.stringify(await lines(page)));

    f.say({ t: "layout", groups: [group("main", [item(ID(1), "api")])] });
    f.say(marks([tline("T-7", "pa"), tline("T-8", "default")]));
    await until(async () => (await page.evaluate(() => document.querySelectorAll("#asks .taskline").length)) === 2, 6000);
    await reveal(page);
    got = await lines(page);
    check(`AC-117 ${at} a task's line names the project terminumd says, with its dot`,
      by("T-7")?.text.startsWith("Terminum:T-7 waits for you") && by("T-7").dot, JSON.stringify(got));
    check(`AC-117 ${at} a task in Default: no dot, no name`, by("T-8")?.name === null && !by("T-8").ink && by("T-8").plain, JSON.stringify(got));

    // failed ones: a long one (wrapped on a phone), then one of the same project, which as a tile leaves the name out
    const fell = (id, words) => ({ ...tline(id, "pa"), failed: true, words });
    f.say({ ...marks([fell("T-5", "T-5 failed: a long reason that wraps on a phone, where the line shows it whole"), fell("T-6", "T-6 failed")]), waiting: 0, failed: 2 });
    await until(async () => (await page.evaluate(() => document.querySelectorAll("#asks .state.failed").length)) === 2, 6000);
    await reveal(page, "failed");
    got = await lines(page);
    check(`AC-117 ${at} failed tasks of one project: a dot each, on the middle of a wrapped line too`,
      got.length === 2 && got.every((l) => l.dot) && (!size.startsWith("390") || by("T-5").h > by("T-6").h), JSON.stringify(got));
    await page.evaluate(() => { window.__kept = document.querySelector("#asks .taskline"); });
    const renamed = projects(LONG);
    renamed.items[0] = { ...renamed.items[0], name: "Orchard", color: 1 };
    f.say(renamed);
    await until(async () => (await lines(page))[0]?.name === "Orchard:");
    got = await lines(page, { pa: 145, pb: 85 });
    check(`AC-117 ${at} a project renamed and recolored shows on its tasks' lines in place`,
      got.every((l) => l.name === "Orchard:" && l.dot) && await page.evaluate(() => window.__kept.isConnected), JSON.stringify(got));

    // the board, whose list of projects holds Default, and may come after the lines
    const [pa] = projects(LONG).items;
    let known = [{ id: "default", name: "Default", dir: "~" }];
    await fakeBoard(page, { meta: () => ({ projects: known, agents: [], users: [], sessions: [], hosts: [], theme: THEME }), tasks: () => [], counts: {} });
    await page.goto(`${ORIGIN}/kanban/`);
    await until(async () => { f.say(marks([tline("T-7", "pa"), tline("T-8", "default")])); return (await page.evaluate(() => document.querySelectorAll("#asks .taskline").length)) === 2; }, 6000);
    await reveal(page);
    got = await lines(page);
    check(`AC-117 ${at} the board: a task in Default has no dot, no name`, by("T-8")?.name === null && by("T-8").plain, JSON.stringify(got));
    known = [...known, pa];
    f.say(projects(LONG));
    check(`AC-117 ${at} the board: a project that comes after its task's line gives it its dot and name`,
      await until(async () => { got = await lines(page); return by("T-7")?.name === "Terminum:" && by("T-7").dot; }, 6000) && by("T-8").plain, JSON.stringify(got));
    check(`no page error ${at}`, f.errors.length === 0, f.errors.join("; "));
    await f.context.close();
  }
}
