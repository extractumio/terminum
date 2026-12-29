// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// A task's window's layout (terminum-kanban.md AC-149) against a fake terminumd (fake.mjs), on the session page,
// which opens the same window as the board (AC-150): the task's part on one grid (its lines on one left edge, 12 px
// apart, its fields alike, three to a line, two on a phone), its status whole on a line, the three parts a section
// break apart, a screen quoted in a line of history as it stood, nothing past the window's edge; its comments a
// conversation with a bar per kind, what the human reacts to first when the task waits for it; a failed task's
// reason, whether it can be run again and how, as terminumd says them, first in the danger color (AC-296).

import fs from "node:fs";
import path from "node:path";
import { check, coversWindow, runningIn } from "./check.mjs";
import { drawn, openPage, serveRenderers, shot, PHONE, SIZES, THEME } from "./fake.mjs";
import { MEASURE } from "./e2e_planslook.mjs";

const AT = 1794435120, FILE = "0123456789abcdef0123456789abcdef";
const SCREEN = ` ▐▛███▜▌   Claude Code\n${"─".repeat(200)}\n❯ [Pasted text #1 +23 lines]`;
const TASK = {
  id: "API-12", uid: "abfed14f", title: "Count what the agents used", status: "WAIT FOR HUMAN", archived_at: null,
  agent: { name: "Claude Opus", color: 0, conversation: "1fcaa51f-bc32-4238-a077-9c45c2044cf1" }, severity: "P2", owner: "alex", owner_name: "alex", runs_on: null,
  project: "default", session: { key: "k1", closed: false }, budget_seconds: 3600, text_rev: 1, text: "Count it after each run, then once an hour.",
  files: [{ id: FILE, name: "a screenshot with a long name 2026-11-11 at 22.11.27.png", bytes: 35000 }], run_holds: null, waits: null,
  schedule: { key: "SCH-1", title: "Nightly sweep" }, parent: null, children: [], subtasks: 0, subtasks_done: 0, created_at: AT - 60, updated_at: AT,
  history: [
    { id: "e1", kind: "event", author_kind: "system", author_name: "Dispatcher", at: AT, text: `Session did not start: no Enter\n\n\`\`\`\n${SCREEN}\n\`\`\`` },
    { id: "e3", kind: "event", author_kind: "human", author_name: "alex", at: AT + 30, text: "alex changed its title\n\n```\nnot a screen\n``` and more" },
    { id: "e2", kind: "comment", author_kind: "human", author_name: "alex", at: AT + 60, text: "Both windows.", told: "told" },
  ],
};
// a task that waits with its agent's questions: every kind of comment before them
const said = (id, author_kind, author_name, at, text, more = {}) => ({ id, kind: "comment", author_kind, author_name, at, text, ...more });
const ASKED = { ...TASK, id: "API-14", files: [], history: [
  { id: "a1", kind: "event", author_kind: "human", author_name: "alex", at: AT - 86400 * 400, text: "alex made it" },
  said("a2", "human", "alex", AT - 40, "Start with v1.", { told: "not" }),
  said("a3", "agent", "Claude Opus", AT - 30, "On it.", { told: "waiting" }),
  said("a4", "system", "Dispatcher", AT - 20, "Session started."),
  said("a5", "agent", "Claude Opus", AT - 10, "v1 or v2?", { questions: true }),
] };
// a finished task with a report it made (terminum-reports.md AC-273): no report waits on a task any more
const REPORTED = { ...TASK, id: "API-16", status: "DONE", files: [], reports: ["R_API-20"], history: [
  said("r1", "system", "Dispatcher", AT - 20, "Session started."),
  said("r2", "agent", "Claude Opus", AT - 10, "Outcome: ok"),
] };
// a failed task (AC-296): terminumd says why, whoever commented last; its agent's old question is not its reason
const WHY = "Session did not start: the program ended with exit 1\n\n```\nzsh: command not found: claude\n```";
const STEPS = "Remove the cause named above, then press Run: it starts on Claude Opus. SCH-1 starts Claude Opus the same way at each firing until the cause is removed.";
const LINE = `codex --config ${"model_reasoning_effort=high,".repeat(9)} --effort high`;
const FAILED = { ...TASK, id: "API-18", status: "FAILED", files: [], history: [
  said("f1", "agent", "Claude Opus", AT - 90, "v1 or v2?", { questions: true }),
  { id: "f2", kind: "move", author_kind: "system", author_name: "Dispatcher", at: AT - 10, text: "Dispatcher moved it from IN PROGRESS to FAILED" },
  { id: "f3", kind: "why", author_kind: "system", author_name: "Dispatcher", at: AT - 10, text: WHY },
], failure: { why: WHY, by: "Dispatcher", at: AT - 10, cause: "not_started", recoverable: true, recover: STEPS, start: { agent: "Claude Opus", agent_id: "a1", command: LINE } } };
const HOPELESS = { ...FAILED, id: "API-19", failure: { why: "The API it needs was shut down.", by: "Claude Opus", at: AT - 10, cause: "agent_said", recoverable: false,
  recover: `Its agent found that it cannot be done as it is written, so running it again as it is would end the same. ${"Change its text or split it, then press Run; or close it. ".repeat(4)}` } };
const UNKNOWN = { ...FAILED, id: "API-20", failure: { why: "Codex moved it from IN PROGRESS to FAILED", by: "Codex", at: AT - 10, cause: "unknown", recoverable: null, recover: "Its cause was not recorded.", start: { agent: "Old one", agent_id: null, command: "claude" } } };
// a task its session held for days (AC-149): turn ends over and over, a line between two runs of them, many tasks made
const told = (id, at, text, marks) => ({ id, kind: "told", author_kind: "system", author_name: "Dispatcher", at, text, ...marks });
const ends = (from, n) => Array.from({ length: n }, (_, i) => told(`t${from + i}`, AT - 86400 * 3 + (from + i) * 60,
  i % 2 ? "The agent stopped with this task open" : "The agent's turn ended while its background work runs with this task open", { turn_end: true }));
const IDS = Array.from({ length: 121 }, (_, i) => `API-${100 + i}`), MADE = `Tasks made in its session: ${IDS.join(", ")}.`;
const LONG = { ...TASK, id: "API-21", status: "FAILED", files: [], failure: FAILED.failure, history: [
  { id: "l1", kind: "event", author_kind: "human", author_name: "alex", at: AT - 86400 * 4, text: "alex made it" },
  ...ends(0, 48), told("l2", AT - 86400 * 2, "The agent stopped: rate_limit"), ...ends(4000, 2),
  told("l3", AT, MADE, { brief: `Tasks made in its session: ${IDS.slice(0, 10).join(", ")}`, more: 111 }),
] };
// a finished task: its result, first in the window, stood between two ends and three; read as a conversation (IN PROGRESS) too
const PARTED = { ...TASK, id: "API-22", status: "DONE", files: [], history: [...ends(0, 2), said("p1", "agent", "Claude Opus", AT - 86400 * 3 + 200, "Outcome: ok"), ...ends(5, 3)] };
const META = { projects: [{ id: "default", name: "Default" }], users: [{ id: "alex", name: "alex" }], sessions: [{ key: "k1", title: "api" }], agents: [{ id: "a1", project: "default", name: "Claude Opus", color: 0 }], hosts: [], most_bytes: 1e7 };

/** Opens the window on TASK and measures it: every box as [left, top, right, bottom], rounded. */
const measure = (page) => page.evaluate(async (meta) => {
  const { taskWindow } = await import("/kanbanwin.js");
  window.taskwin = taskWindow({ getMeta: () => meta, runs: { open: async () => false }, openTask() {}, newSubtask() {}, openSchedule() {}, openAgent: (id) => { window.agentOpened = id; } });
  await window.taskwin.open("API-12");
  const box = (e) => { const r = e.getBoundingClientRect(); return [r.left, r.top, r.right, r.bottom].map(Math.round); };
  const body = document.getElementById("taskbody"), own = body.querySelector(".taskown"), q = (s) => own.querySelector(s);
  const frame = own.getBoundingClientRect(), pad = getComputedStyle(own), pre = body.querySelector(".evscreen");
  return {
    fields: [...own.querySelectorAll(":scope > .fieldgrid > .fieldrow")].map((f) => ({ name: f.firstChild.textContent.trim(), row: box(f), field: box(f.querySelector(".field")) })),
    lines: [...own.children].map((e) => ({ cls: e.className, box: box(e) })),
    inner: [frame.left + parseFloat(pad.paddingLeft), frame.right - parseFloat(pad.paddingRight)].map(Math.round),
    status: { box: box(q(".stbox")), agent: box(q(".cagent")), conv: q(".cconv").getClientRects().length, value: box(q(".fieldvalue")), words: q(".stbox").textContent },
    keys: box(q(".tasktext .seckeys")), parts: [...body.children].map(box),
    // el() asks for a symbol's text form (U+FE0E): not part of what the screen showed
    plain: { words: body.querySelector(".ev-event.by-human .evtext").textContent, screens: body.querySelectorAll(".evscreen").length },
    said: { words: body.querySelector(".by-system .evtext").textContent, screen: pre?.textContent.replaceAll("\uFE0E", ""), tag: pre?.tagName, wide: !!pre && pre.scrollWidth > pre.clientWidth },
    over: body.scrollWidth - body.clientWidth,
    // its keys at the window's foot, outside what scrolls (terminum.md AC-173)
    acts: (() => { body.scrollTop = 0; const a = document.getElementById("taskacts"), r = a.getBoundingClientRect(), d = document.getElementById("taskbox").getBoundingClientRect();
      return { keys: [...a.children].map((b) => b.textContent).join(), bar: [...document.querySelectorAll("#taskbox .barkeys > button")].map((b) => b.textContent).join(), inBody: body.contains(a), shown: r.top >= body.getBoundingClientRect().bottom - 1 && r.bottom <= d.bottom + 1, scrolls: body.scrollHeight > body.clientHeight }; })(),
  };
}, META);

/** The window on ASKED, then on TASK as it changes under its reader: the order of its parts and of what was said. */
const conversation = (page) => page.evaluate(async () => {
  const body = document.getElementById("taskbody"), parts = () => [...body.children].map((e) => e.className.split(" ").at(-1));
  const lines = () => [...body.querySelectorAll(".activity .history > li")].map((li) => li.querySelector(".markdown, .evtext").textContent.trim());
  const bar = (cls) => getComputedStyle(body.querySelector(`.ev-comment${cls}`), "::before").backgroundColor;
  await window.taskwin.tryClose();
  await window.taskwin.open("API-14");
  const pad = parseFloat(getComputedStyle(body).paddingRight), edge = body.getBoundingClientRect();
  const asked = { parts: parts(), lead: [...body.querySelectorAll(".leads .history > li")].map((li) => li.className), heading: body.querySelector(".leads h3").textContent, rest: lines(),
    bars: [".by-human", ".by-agent:not(.ev-questions)", ".by-system", ".ev-questions"].map(bar), field: body.querySelector(".newcomment textarea").placeholder,
    times: [...body.querySelectorAll(".activity time")].map((t) => [t.textContent, t.title]), named: body.querySelectorAll(".activity .ev-event strong").length,
    // what became of each comment's notice to its session (terminum-dispatcher.md AC-209), in its head
    told: [...body.querySelectorAll(".activity .ev-comment")].map((li) => li.querySelector(".evhead .evtold")?.textContent ?? ""),
    toldColors: [".evtold.waiting", ".evtold.not"].map((s) => getComputedStyle(body.querySelector(s)).color),
    // the scrollbar's room: nothing that scrolls reaches into it, at either side
    room: pad >= 12 && [...body.children].every((e) => { const r = e.getBoundingClientRect(); return r.left >= edge.left + pad - 1 && r.right <= edge.right - pad + 1; }) };
  await window.taskwin.tryClose();
  await window.taskwin.open("API-12");
  const read = { parts: parts(), first: lines()[0], told: body.querySelector(".ev-comment .evtold")?.textContent };
  window.agentAsked = true;                            // its agent asks while the window is open
  await window.taskwin.refresh();
  return { asked, read, stays: { parts: parts(), last: lines().at(-1) } };
});

/** The session page's own window on FAILED, from its Tasks pane, its text being edited: a press on the agent's name asks
 *  before it leaves for the board (AC-296); what stood after Cancel, and where Discard led. */
async function leaves(page) {
  const json = (r, data) => r.fulfill({ contentType: "application/json", body: JSON.stringify(data) });
  await page.route("**/api/tasks/meta", (r) => json(r, META));
  await page.route("**/api/tasks?made_in=*", (r) => json(r, { tasks: [FAILED] }));
  await page.route("**/kanban/?agent=*", (r) => r.fulfill({ contentType: "text/html", body: "<title>Board</title>" }));
  await page.reload();
  await page.click("#tasksfab");
  await page.click("#tplist .tpitem");
  await page.click('#taskbody .tasktext button[aria-label="Edit"]');
  await page.fill("#taskbody .tasktext textarea", "Half a thought");
  const press = async (key) => { await page.click("#taskbody .evstart button"); await page.click(`#confirmbox[open] ${key}`); };
  await press('button:has-text("Cancel")');
  const kept = await page.inputValue("#taskbody .tasktext textarea");
  await press("#confirmok");
  await page.waitForURL("**/kanban/?agent=*");
  return { kept, to: new URL(page.url()).search };
}

/** The window on REPORTED, its Done pressed, then on ASKED: what leads, the field's words, the keys at its foot. */
const reported = (page) => page.evaluate(async () => {
  const body = document.getElementById("taskbody"), FOOT = "#taskacts > button, #taskbox .barkeys > button";
  const keys = (s) => [...document.querySelectorAll(s)].map((b) => b.textContent).join();
  await window.taskwin.tryClose();
  await window.taskwin.open("API-16");
  const shown = { heading: body.querySelector(".leads h3")?.textContent, lead: body.querySelector(".leads .history > li")?.querySelector(".markdown, .evtext")?.textContent.trim(),
    field: body.querySelector(".newcomment textarea").placeholder, keys: keys("#taskacts > button"), bar: keys("#taskbox .barkeys > button"),
    reports: [...body.querySelectorAll(".taskfrom")].map((e) => e.textContent).join() };
  [...document.querySelectorAll(FOOT)].find((b) => b.textContent === "Done")?.click();
  await new Promise((go) => setTimeout(go, 300));
  await window.taskwin.tryClose();
  await window.taskwin.open("API-14");
  return { ...shown, askedDone: keys(FOOT).split(",").includes("Done") };
});

/** The window on each failed task: what leads, its parts, the card's colors and whether anything reaches past it. */
const failed = (page) => page.evaluate(async () => {
  const body = document.getElementById("taskbody"), shown = {};
  for (const id of ["API-18", "API-19", "API-20"]) {
    await window.taskwin.tryClose();
    await window.taskwin.open(id);
    window.agentOpened = null;
    const lead = body.querySelector(".leads .history > li"), ran = lead?.querySelector(".evstart"), who = ran?.querySelector("button"), way = lead?.querySelector(".evrecover"), box = way?.querySelector(".stbox");
    for (let n = 0; n < 60 && !lead?.querySelector(".markdown > *"); n++) await new Promise((go) => setTimeout(go, 50));   // its Markdown is drawn once its renderer is loaded
    shown[id] = { heading: body.querySelector(".leads h3")?.textContent, cls: lead?.className, parts: [...body.children].map((e) => e.className.split(" ").at(-1)).join(),
      who: lead?.querySelector(".evhead strong")?.textContent, when: lead?.querySelectorAll(".evhead time").length,
      why: lead?.querySelector(".markdown")?.textContent.trim(), screen: lead?.querySelector(".markdown pre")?.textContent.trim(),
      label: box?.textContent, labelFill: box && getComputedStyle(box).backgroundColor, steps: way?.querySelector("p")?.textContent,
      bar: lead && getComputedStyle(lead, "::before").backgroundColor, fill: lead && getComputedStyle(lead).backgroundColor,
      plain: getComputedStyle(body.querySelector(".activity .ev-comment")).backgroundColor,
      rest: [...body.querySelectorAll(".activity .history > li")].map((li) => li.querySelector(".markdown, .evtext").textContent.trim().split("\n")[0]),
      ran: ran?.textContent, code: ran?.querySelector("code")?.textContent, tall: who && Math.round(who.getBoundingClientRect().height), named: who?.title,
      before: !!ran && !!(ran.compareDocumentPosition(way) & Node.DOCUMENT_POSITION_FOLLOWING), opened: (who?.click(), window.agentOpened),
      over: body.scrollWidth - body.clientWidth, inside: !way || way.getBoundingClientRect().right <= lead.getBoundingClientRect().right + 1 };
  }
  return shown;
});

/** The window on LONG: its history as it opens, a fold and the many tasks opened, a redraw, then opened anew; the
 *  headings of windows with comments. */
const folds = (page) => page.evaluate(async () => {
  const body = document.getElementById("taskbody"), q = (s) => body.querySelector(`.activity ${s}`);
  const heading = () => q("h3").textContent, open = async (id) => { await window.taskwin.tryClose(); await window.taskwin.open(id); };
  const rows = () => [...body.querySelectorAll(".activity .sechead + .history > li")].map((li) => li.querySelector(":scope > .linklike, :scope > .evtext, :scope > .markdown").textContent.trim());
  const state = () => ({ rows: rows(), inside: [...body.querySelectorAll(".ev-fold .evtext")].map((e) => e.textContent), expanded: q(".ev-fold > .linklike").getAttribute("aria-expanded"), over: body.scrollWidth - body.clientWidth });
  const heads = {}, parted = {};
  for (const id of ["API-14", "API-18"]) { await open(id); heads[id] = heading(); }
  for (const status of ["DONE", "IN PROGRESS"]) {
    window.partedStatus = status;
    await open("API-22");
    q(".ev-fold > .linklike")?.click();
    parted[status] = { heading: heading(), ...state() };
  }
  await open("API-21");
  heads["API-21"] = heading();
  const shut = { ...state(), times: [...q(".ev-fold").querySelectorAll("time")].map((e) => Date.parse(e.dateTime) / 1000), tall: [".ev-fold > .linklike", ".evtext .linklike"].map((s) => q(s).getBoundingClientRect().height) };
  q(".ev-fold > .linklike").click();
  q(".evtext .linklike").click();
  const opened = { ...state(), keys: document.activeElement.textContent };
  q(".ev-fold > .linklike").focus();
  window.longer = true;                                // another turn ends while it is open
  await window.taskwin.refresh();
  const redrawn = { ...state(), keys: document.activeElement === q(".ev-fold > .linklike") };
  q(".ev-fold > .linklike").click();
  const folded = state();
  q(".ev-fold > .linklike").click();                   // left open: the window opened again has it folded
  await open("API-21");
  return { heads, parted, shut, opened, redrawn, folded, anew: state() };
});

/** How the failure card's words read on it (WCAG's ratio, the least of them) on a dark and a light theme: the mover's
 *  name, the reason, what was run, the steps, each label's word on its box; a screenshot of each with TM_TEST_SHOTS. */
async function failureReads(page, tag) {
  const reads = {};
  await page.evaluate(MEASURE);
  for (const [theme, colors] of [["light", { ...THEME, bg: "#ffffff", fg: "#1f2328", cursor: "#222222", dark: false }], ["dark", THEME]]) {
    for (const id of ["API-18", "API-19", "API-20"]) {
      reads[`${theme} ${id}`] = await page.evaluate(async ({ id, colors }) => {
        (await import("/contrast.js")).pageColors(colors);
        await window.taskwin.tryClose();
        await window.taskwin.open(id);
        const card = document.querySelector("#taskbody .ev-failure"), box = card.querySelector(".stbox"), word = box.appendChild(document.createElement("span"));
        const ratios = [...[".evhead strong", ".markdown", ".evrecover p", ".evstart", ".evstart button", ".evstart code"].map((s) => card.querySelector(s)).filter(Boolean).map((e) => window.__ratio(e)), window.__ratio(word, getComputedStyle(box).color)];
        word.remove();                               // an empty span in the box: what stands under the label's word
        return Math.min(...ratios);
      }, { id, colors });
      await shot(page, `taskwin-failure-${id}-${theme}-${tag}`);
    }
  }
  return reads;
}

/** AC-133: a read of the shown task that began while another task was opening, and answers after it, draws nothing
 *  over it (a task opened from a window's list right after a change was heard). Each answer waits for its gate. */
async function staleRead(page) {
  const gates = {}, held = (id) => new Promise((go) => { gates[id] = go; });
  await page.evaluate(async () => { window.agentAsked = false; await window.taskwin.tryClose(); await window.taskwin.open("API-12"); });
  const late = { "API-12": held("API-12"), "API-14": held("API-14") };
  for (const id of Object.keys(late)) {
    await page.unroute(`**/api/tasks/${id}`);
    await page.route(`**/api/tasks/${id}`, async (r) => { await late[id]; r.fulfill({ contentType: "application/json", body: JSON.stringify(id === "API-12" ? TASK : ASKED) }); });
  }
  await page.evaluate(() => { window.opening = window.taskwin.open("API-14"); });
  await page.evaluate(() => { window.reading = window.taskwin.refresh(); });   // the shown API-12 read again meanwhile
  gates["API-14"]();
  await page.evaluate(() => window.opening);
  gates["API-12"]();
  const shown = await page.evaluate(async () => { await window.reading; return window.taskwin.shownId(); });
  check("AC-133 a read of the task shown before, answering after another task opened, draws nothing over it", shown === "API-14", String(shown));
}

export async function webTaskWin(browser, name) {
  for (const [size, device] of SIZES) {
    runningIn(`${name} ${size}`);
    const phone = device === PHONE, per = phone ? 2 : 3;
    const f = await openPage(browser, { device });
    await f.page.route("**/api/tasks/API-12", async (r) => r.fulfill({ contentType: "application/json", body: JSON.stringify(await f.page.evaluate(() => window.agentAsked) ? { ...TASK, history: [...TASK.history, ASKED.history.at(-1)] } : TASK) }));
    await f.page.route("**/api/tasks/API-14", (r) => r.fulfill({ contentType: "application/json", body: JSON.stringify(ASKED) }));
    let read = null;
    await f.page.route("**/api/tasks/API-16", (r) => r.fulfill({ contentType: "application/json", body: JSON.stringify(REPORTED) }));
    await f.page.route("**/api/tasks/API-16/read", (r) => { read = `${r.request().method()} ${new URL(r.request().url()).pathname}`; r.fulfill({ contentType: "application/json", body: "{\"ok\":true}" }); });
    await serveRenderers(f.page);                 // a failure's reason is Markdown: the screen it quotes
    for (const t of [FAILED, HOPELESS, UNKNOWN]) await f.page.route(`**/api/tasks/${t.id}`, (r) => r.fulfill({ contentType: "application/json", body: JSON.stringify(t) }));
    await f.page.route("**/api/tasks/API-21", async (r) => { const more = await f.page.evaluate(() => window.longer) ? [...LONG.history.slice(0, 49), ...ends(48, 1), ...LONG.history.slice(49)] : LONG.history;
      r.fulfill({ contentType: "application/json", body: JSON.stringify({ ...LONG, history: more }) }); });
    await f.page.route("**/api/tasks/API-22", async (r) => r.fulfill({ contentType: "application/json", body: JSON.stringify({ ...PARTED, status: await f.page.evaluate(() => window.partedStatus) }) }));
    await drawn(f.page);
    const m = await measure(f.page), said = JSON.stringify({ fields: m.fields, lines: m.lines, inner: m.inner, status: m.status, keys: m.keys });
    check("AC-149 its fields in the new-task window's order: Project, Severity, Agent, Owner, Session, Budget", m.fields.map((x) => x.name).join() === "Project,Severity,Agent,Owner,Session,Budget, minutes", said);
    const lefts = [...new Set(m.fields.map((x) => x.field[0]))], tops = [...new Set(m.fields.map((x) => x.field[1]))];
    const spread = (at) => { const all = m.fields.map(at); return Math.max(...all) - Math.min(...all); };   // boxes are rounded: a pixel apart is alike
    check(`AC-149 its fields on one grid: ${per} to a line, alike in width and height, a label 4 px over each`,
      lefts.length === per && tops.length === 6 / per && spread((x) => x.field[2] - x.field[0]) <= 1 && spread((x) => x.field[3] - x.field[1]) <= 1 && m.fields.every((x, i) => x.field[0] === lefts[i % per] && x.field[0] === x.row[0]), said);
    check("AC-149 the task's lines stand on one left edge, its fields and Text's keys on one right edge",
      m.lines.every((l) => l.box[0] === m.inner[0]) && m.fields.filter((_, i) => i % per === per - 1).every((x) => x.field[2] === m.inner[1]) && m.keys[2] === m.inner[1], said);
    const gaps = m.lines.slice(1).map((l, i) => [l.cls, l.box[1] - m.lines[i].box[3]]);
    check("AC-149 its groups stand 12 px apart, folded Details last (AC-199)", gaps.length === 5 && m.lines.at(-1).cls.includes("taskattrs") && gaps.every(([, gap]) => gap === 12), JSON.stringify(gaps));
    const mid = (b) => (b[1] + b[3]) / 2;
    check("AC-149 its status is whole on a line with its agent, its conversation's ID unbroken where it fits",
      m.status.words === "WAIT FOR HUMAN" && m.status.box[3] - m.status.box[1] <= 24 && Math.abs(mid(m.status.box) - mid(m.status.agent)) <= 1 && (phone || m.status.conv === 1), said);
    check("AC-149 the task, its subtasks, its comments and history, the comment field: a section break (24 px) apart", m.parts.slice(1).every((b, i) => b[1] - m.parts[i][3] === 24), JSON.stringify(m.parts));
    check("AC-149 a screen quoted in a line of history stands as it was drawn, scrolling sideways in its own box",
      m.said.tag === "PRE" && m.said.screen === SCREEN && m.said.words === "Session did not start: no Enter" && m.said.wide, JSON.stringify(m.said));
    check("AC-149 a line of history that only holds ``` lines stays as it was written", m.plain.screens === 1 && m.plain.words === TASK.history[1].text, JSON.stringify(m.plain));
    check("AC-149 nothing reaches past the window's edge", m.over <= 0, String(m.over));
    // a phone's window (e2e_phonewin.mjs): Save and Run in its bar, Close in the row under the task
    check("AC-173 its keys stand at the window's foot (a phone: its ways on in its bar), in sight while the task scrolls above them",
      (phone ? m.acts.keys === "Close" && m.acts.bar === "Save,Run" : m.acts.keys === "Close,Save,Run" && !m.acts.bar) && !m.acts.inBody && m.acts.shown, JSON.stringify(m.acts));
    // the text being edited: its head (the word, Write and Preview) 12 px under the fields, the word 4 px over its field
    await f.page.click('#taskbody .tasktext button[aria-label="Edit"]');
    const edit = await f.page.evaluate(() => { const top = (s) => document.querySelector(`#taskbody ${s}`).getBoundingClientRect();
      const head = top(".tasktext .edithead"), word = top(".tasktext .edithead span"), grid = top(".taskown .fieldgrid"), area = top(".tasktext textarea");
      const keys = [...document.querySelectorAll("#taskbody .tasktext .actions button")], purge = keys[0], save = keys.at(-1);
      return { over: Math.round(head.top - grid.bottom), under: Math.round(area.top - word.bottom), keys: document.querySelectorAll("#taskbody .tasktext .seckeys").length,
        acts: keys.map((b) => b.textContent).join(), left: Math.round(purge.getBoundingClientRect().left - area.left), right: Math.round(area.right - save.getBoundingClientRect().right),
        red: getComputedStyle(purge).color !== getComputedStyle(keys[1]).color }; });
    check("AC-149 a text being edited keeps its head 12 px under the fields, Text 4 px over its field, its keys gone", edit.over === 12 && edit.under === 4 && edit.keys === 0, JSON.stringify(edit));
    check("AC-109 Purge text stands only by a text being edited: at the left in the danger color, Cancel and Save at the right",
      edit.acts === "Purge text,Cancel,Save" && edit.left === 0 && edit.right === 0 && edit.red, JSON.stringify(edit));
    // its boxes to read or type in, each with its key to the whole window (terminum.md AC-184)
    const keyed = await f.page.evaluate(() => [".tasktext", ".newcomment", ".history"].map((s) => !!document.querySelector(`#taskbody ${s} .xbox:has(> :is(textarea, .evscreen)) > .xkey`)));
    await f.page.click("#taskbody .xbox:has(> .evscreen) > .xkey");
    const screen = await coversWindow(f.page, ".xbox.full:has(> .evscreen)");
    // a board update while it covers the window redraws nothing under it
    const held = await f.page.evaluate(async () => { const pre = document.querySelector("#taskbody .evscreen");
      await window.taskwin.refresh();
      return pre.isConnected && pre.closest(".xbox").classList.contains("full"); });
    await f.page.keyboard.press("Escape");
    const back = await f.page.evaluate(() => ({ full: !!document.querySelector(".xbox.full"), open: document.getElementById("taskbox").open }));
    check("AC-184 its text being edited, the comment field and a quoted screen have their key; the screen's covers the window, Esc gives it back",
      keyed.every(Boolean) && held && screen.covers && !back.full && back.open, JSON.stringify({ keyed, held, screen, back }));
    await f.page.evaluate(() => window.taskwin.refresh(document.querySelector("#taskbody .tasktext")));   // its text editor closed
    const c = await conversation(f.page), told = JSON.stringify(c);
    check("AC-149 a task that waits with questions shows them first, the comment field under them, then the task, the rest, its subtasks",
      c.asked.parts.join() === "leads,newcomment,taskown,activity,subtasks" && c.asked.lead.length === 1 && /ev-questions/.test(c.asked.lead[0]) && c.asked.heading === "Asks you" && /^Your answer/.test(c.asked.field), told);
    check("AC-149 and the rest of what was said newest first, without the questions", c.asked.rest.join("|") === "Session started.|On it.|Start with v1.|alex made it", told);
    check("AC-149 each kind of comment has its own bar: a human's cornflower blue, an agent's, Dispatcher's, the questions'",
      new Set(c.asked.bars).size === 4 && c.asked.bars[0] === "rgb(100, 149, 237)", told);
    check("AC-149 a time is no longer than its whole date and time, which its title holds; a line of history names its author once",
      c.asked.times.every(([short, whole]) => short.length <= whole.length && /\d{4}/.test(whole)) && c.asked.named === 0, told);
    check("AC-149 with nothing to react to, the task, its subtasks and what was said oldest first, the comment field last",
      c.read.parts.join() === "taskown,subtasks,activity,newcomment" && c.read.first === "Session did not start: no Enter", told);
    check("AC-149 questions asked while the window is open turn nothing round: they stand last, over the comment field",
      c.stays.parts.join() === "taskown,subtasks,activity,newcomment" && c.stays.last === "v1 or v2?", told);
    check("AC-173 what scrolls keeps clear of the scrollbar's room at the window's edge", c.asked.room, told);
    check("AC-209 each comment's head says whether its session was told of it: told, waiting, not told in the danger color; none with no mark",
      c.asked.told.join("|") === "|waiting to tell the session|not told the session" && c.read.told === "told the session"
      && c.asked.toldColors[0] !== c.asked.toldColors[1], told);
    const rep = await reported(f.page), repSaid = JSON.stringify({ ...rep, read });
    check("AC-273 a finished task's window leads with its result and lists its reports",
      rep.heading === "Result" && rep.lead === "Outcome: ok" && rep.reports.endsWith("Reports: R_API-20") && /^Comment/.test(rep.field), repSaid);
    check("AC-265 no Done reads a report on a task's window, nor on one with questions: a report is no task",
      (phone ? rep.bar === "Save,Run" : rep.keys === "Close,Save,Run") && read === null && !rep.askedDone, repSaid);
    const fl = await failed(f.page), flSaid = JSON.stringify(fl), one = fl["API-18"];
    check("AC-296 a failed task's window leads with why it failed as terminumd says it: who failed it and when, its reason with the screen it quotes",
      one.heading === "Why it failed" && /ev-failure/.test(one.cls) && one.parts === "leads,newcomment,taskown,activity,subtasks" && one.who === "Dispatcher" && one.when === 1
      && one.why.startsWith("Session did not start: the program ended with exit 1") && one.screen === "zsh: command not found: claude", flSaid);
    check("AC-296 under its reason: whether it can be run again, and what to do",
      one.label === "Recoverable" && one.steps === STEPS && fl["API-19"].label === "Not recoverable" && fl["API-19"].steps.startsWith("Its agent found that it cannot be done")
      && fl["API-20"].label === "Cause unknown" && new Set([one.labelFill, fl["API-19"].labelFill, fl["API-20"].labelFill]).size === 3, flSaid);
    const gone = fl["API-20"];
    check("AC-296 a session that did not start: its agent and the command line it ran, over what to do; its name opens its window",
      one.ran === `Claude Opus ran ${LINE}` && one.code === LINE && one.before && one.opened === "a1" && one.named === "Open its window" && (!phone || one.tall >= 44), flSaid);
    check("AC-296 an agent no longer in the pool is a name alone; any other failure names no command", gone.ran === "Old one ran claude" && gone.opened === null && fl["API-19"].ran === undefined, flSaid);
    check("AC-296 the card is in the danger color, its bar and its tint, and no comment stands for its reason: its agent's question reads with the rest",
      one.bar === "rgb(255, 107, 94)" && one.fill !== one.plain && one.rest.join("|") === "Session did not start: the program ended with exit 1|Dispatcher moved it from IN PROGRESS to FAILED|v1 or v2?", flSaid);
    check("AC-296 long steps wrap inside the card; nothing reaches past the window's edge", Object.values(fl).every((x) => x.over <= 0 && x.inside), flSaid);
    const fo = await folds(f.page), foSaid = JSON.stringify(fo), brief = `${LONG.history.at(-1).brief} and 111 more`, two = ends(4000, 2).map((e) => e.text).reverse();
    check("AC-149 its heading counts its comments in words, and with none says no number",
      fo.heads["API-14"] === "Earlier · 3 comments · newest first" && fo.heads["API-18"] === "Earlier · 1 comment · newest first" && fo.heads["API-21"] === "Earlier · newest first", foSaid);
    check("AC-149 many turn ends in a row read as one line, two as they are, another line parting them; of many tasks made the first 10",
      fo.shut.rows.join("|") === [brief, ...two, "The agent stopped: rate_limit", "The agent's turns ended with this task open: 48 lines", "alex made it"].join("|")
      && fo.shut.times.join() === [ends(0, 1)[0].at, ends(47, 1)[0].at].join() && fo.shut.expanded === "false" && !fo.shut.inside.length, foSaid);
    const line = "The agent's turns ended with this task open: 3 lines", three = ends(5, 3).map((e) => e.text), before = ends(0, 2).map((e) => e.text);
    check("AC-149 three in a row fold; the result that stands first in the window parts them from the two before it",
      fo.parted.DONE.rows.join("|") === [line, ...[...before].reverse()].join("|") && fo.parted.DONE.inside.join("|") === [...three].reverse().join("|"), foSaid);
    check("AC-149 read as a conversation, oldest first, inside a fold too",
      fo.parted["IN PROGRESS"].heading === "Conversation · 1 comment" && fo.parted["IN PROGRESS"].rows.join("|") === [...before, "Outcome: ok", line].join("|") && fo.parted["IN PROGRESS"].inside.join("|") === three.join("|"), foSaid);
    check("AC-149 a press shows what is folded, in the order around it; a redraw keeps it open and its line the keys; another press folds it",
      fo.opened.expanded === "true" && fo.opened.inside.join("|") === ends(0, 48).map((e) => e.text).reverse().join("|") && fo.opened.rows[0] === MADE && fo.opened.keys === MADE
      && fo.redrawn.expanded === "true" && fo.redrawn.keys && fo.redrawn.inside.length === 49 && fo.redrawn.rows[0] === MADE && fo.folded.expanded === "false" && !fo.folded.inside.length, foSaid);
    check("AC-149 the window opened again folds them all; nothing reaches past its edge",
      fo.anew.expanded === "false" && !fo.anew.inside.length && fo.anew.rows[0] === brief && [fo.shut, fo.opened].every((x) => x.over <= 0) && (!phone || fo.shut.tall.every((h) => h >= 40)), foSaid);
    const reads = await failureReads(f.page, `${name}-${size}`);
    check("AC-296 the card's words read on it, each label's on its box, on a dark and a light theme (4.5:1)", Object.values(reads).every((ratio) => ratio >= 4.5), JSON.stringify(reads));
    await f.page.evaluate(async () => { await window.taskwin.tryClose(); await window.taskwin.open("API-12"); });
    await f.page.click("#taskbody .tasktext .markdown");
    const ring = await f.page.$eval("#taskbody .tasktext .markdown", (text) => [document.activeElement === text, getComputedStyle(text).outlineStyle]);
    check("AC-149 a text pressed to read takes the keys and shows no focus ring", ring[0] && ring[1] === "none", String(ring));
    await staleRead(f.page);
    if (process.env.TM_TEST_SHOTS) {
      fs.mkdirSync(process.env.TM_TEST_SHOTS, { recursive: true });
      for (const [id, what] of [["API-12", "read"], ["API-14", "asked"], ["API-21", "folds"]]) {
        await f.page.evaluate(async (task) => { window.agentAsked = false; await window.taskwin.tryClose(); await window.taskwin.open(task);
          if (task === "API-21") { document.querySelector("#taskbody .ev-fold > .linklike").click(); document.querySelector("#taskbody .activity").scrollIntoView(); } }, id);
        await f.page.screenshot({ path: path.join(process.env.TM_TEST_SHOTS, `taskwin-${what}-${name}-${size}.png`) });
      }
    }
    const left = phone ? null : await leaves(f.page).catch((e) => ({ why: e.message }));   // a phone's page opens on its list
    if (left) check("AC-296 from the session page its agent's name leads to the board's window of it, an edit not saved asked about first", left.kept === "Half a thought" && left.to === "?agent=a1", JSON.stringify(left));
    check("no page errors", !f.errors.length, f.errors.join(" | "));
    await f.close();
  }
}
