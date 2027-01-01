// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// A task's family and its end on the board, against a real private terminumd (e2e_live.mjs;
// terminum-kanban.md AC-112, AC-118): subtasks made in a window and shown on demand; DONE for 2 days leaves
// by itself; a project's own Archived, with Find and Return.
import { boardKit, cardInSight, intoStore, nap, pressCard, startOf } from "./boardkit.mjs";
import { check, until } from "./check.mjs";
import { liveTaskClose } from "./e2e_liveclose.mjs";

const card = (id) => `.card[data-id="${id}"]`;

/** Sets when a task's moves happened, from outside, as a store two days old has them. */
function ageMoves(app, id, seconds) {
  intoStore(app, `UPDATE events SET at = at - ${seconds} WHERE task = (SELECT id FROM tasks WHERE slug = '${id}')`);
}

export async function liveBoardTasks(page, opts) {
  const { base, app } = opts;
  const { j } = boardKit(page, opts);
  const project = (await j("/api/task-projects", "POST", { name: "Family" })).id;
  await page.goto(`${base}/kanban/?project=${project}`);
  await page.waitForSelector("#newtask");

  // AC-112: New subtask in its parent's window
  const parent = (await j("/api/tasks", "POST", { title: "the parent", project })).id;
  await cardInSight(page, parent, 8000);
  await pressCard(page, parent);
  await page.waitForSelector("#taskbox[open]");
  await page.click('#taskbody .subtasks button[aria-label="New subtask"]');
  await page.waitForSelector("#newbox[open]");
  check("AC-112 the new-task window says whose subtask it makes", await page.textContent("#newhead") === `New subtask of ${parent}`);
  check("AC-112 its project is its parent's, fixed", await page.inputValue("#newproj") === project && await page.isDisabled("#newproj"));
  await page.fill("#newtitle", "the first subtask");
  await page.click("#newcreate");
  check("AC-112 the parent's window lists it and counts it", await until(async () => /the first subtask/.test(await page.textContent("#taskbody .subtasks")) && /Subtasks 0\/1/.test(await page.textContent("#taskbody .subtasks"))));
  await page.click("#taskclose");
  await page.waitForFunction(() => /^\/kanban\/$/.test(location.pathname));
  const kid = (await j(`/api/tasks/${parent}`)).children?.[0]?.id;
  check("AC-112 a subtask stands in its parent's project", (await j(`/api/tasks/${kid}`)).project === project);
  check("AC-112 its parent's card shows 0/1", await until(async () => (await page.textContent(`${card(parent)} .csubs`)) === "0/1"));
  check("AC-112 off, a subtask in TODO is no card of its own", !(await page.$(card(kid))));
  await page.click("#fsubtasks");
  check("AC-112 TODO subtasks makes it a card, saying whose", await until(async () => /in [A-Z][A-Z0-9]*-\d+/.test(await page.textContent(`${card(kid)} .cparent`).catch(() => ""))));
  check("AC-112 TODO subtasks stands in the address", new URL(page.url()).searchParams.get("subtasks") === "1");
  // by rank a P2 task of its own stands between the parent (P2) and its subtask (P3): [parent, loner | kid]
  await j(`/api/tasks/${kid}`, "PATCH", { severity: "P3" });
  const loner = (await j("/api/tasks", "POST", { title: "a task of its own", project })).id;
  await j(`/api/tasks/${loner}`, "PATCH", { order_end: true });
  const todo = () => page.$$eval('.col[data-status="TODO"] .card', (l) => l.map((c) => [c.dataset.id, Math.round(c.getBoundingClientRect().left)]));
  const placed = await until(async () => { const ids = (await todo()).map((c) => c[0]); return ids.indexOf(kid) === ids.indexOf(parent) + 1 && ids.includes(loner); });
  check("AC-112 a subtask stands right under its parent, whatever its severity", placed, JSON.stringify(await todo()));
  const left = Object.fromEntries(await todo());
  check("AC-112 a subtask stands shifted right; a task of its own does not", left[kid] > left[parent] && left[loner] === left[parent], JSON.stringify(left));
  // a drop between the parent and its subtask lands after the group, not where the subtask is ranked (P3)
  const dropper = (await j("/api/tasks", "POST", { title: "dropped into the group", project })).id;
  await until(async () => (await todo()).some((c) => c[0] === dropper));
  await page.dragAndDrop(card(dropper), card(kid), { targetPosition: { x: 20, y: 3 } });
  const after = [dropper, loner, parent, kid].join();
  check("AC-112 a drop into a parent's group keeps the fixed sort and grouping", await until(async () => (await todo()).map((c) => c[0]).join() === after), JSON.stringify(await todo()));
  // its parent in another column: it keeps its place there, unshifted
  await j(`/api/tasks/${kid}`, "PATCH", { status: "FAILED" });
  check("AC-112 a subtask away from its parent's column is not shifted", await until(async () => (await page.$eval(card(kid), (c) => !c.classList.contains("sub") && c.closest(".col").dataset.status === "FAILED").catch(() => false))));
  await j(`/api/tasks/${kid}`, "PATCH", { status: "TODO" });
  await until(async () => (await todo()).some((c) => c[0] === kid));
  await pressCard(page, kid);
  await page.waitForSelector("#taskbox[open]");
  check("AC-112 a subtask's window says its parent and offers no New subtask", await until(() => page.isVisible("#taskbody .subtasks h3 .linklike")) && !(await page.$('#taskbody .subtasks button[aria-label="New subtask"]')));
  // the subtask's window reading itself again, its answer held until its parent has opened: it draws nothing over the parent
  let release;
  const held = new Promise((r) => { release = r; }), mine = (r) => r.method() === "GET" && r.url().endsWith(`/api/tasks/${kid}`);
  await page.route(`**/api/tasks/${kid}`, async (r) => { if (mine(r.request())) await held; await r.continue(); });
  const asked = page.waitForRequest(mine);
  await j(`/api/tasks/${kid}`, "PATCH", { text: "read again" });
  await asked;
  await page.click("#taskbody .subtasks h3 .linklike");
  const opened = await until(async () => (await page.textContent("#tasktitle")).startsWith(parent)), answered = page.waitForResponse((r) => mine(r.request()));
  release();
  await answered;
  await nap(100);
  await page.unroute(`**/api/tasks/${kid}`);
  check("AC-112 its parent opens from there", opened && (await page.textContent("#tasktitle")).startsWith(parent), await page.textContent("#tasktitle"));
  await page.click("#taskclose");
  await page.click("#fsubtasks");
  // the key off: a subtask is a card of its own in every column but TODO, counted there, under its parent when both stand in one
  const inColumn = (id, status) => page.$eval(card(id), (c, st) => c.closest(".col").dataset.status === st && [c.classList.contains("sub"), c.querySelector(".cparent")?.textContent], status).catch(() => false);
  await until(async () => !(await page.$(card(kid))));
  const before = (await j(`/api/tasks?project=${project}&counts=1&limit=1`)).counts;
  const waiting = () => page.$eval(".taskneed.waiting", (e) => Number(e.textContent)).catch(() => 0), waited = await waiting();
  await j(`/api/tasks/${kid}`, "PATCH", { status: "WAIT FOR HUMAN" });
  const own = await until(async () => { const c = await inColumn(kid, "WAIT FOR HUMAN"); return c && !c[0] && c[1] === `in ${parent}`; });
  check("AC-112 a subtask outside TODO is a card of its own with the key off, saying whose", own, JSON.stringify(await inColumn(kid, "WAIT FOR HUMAN")));
  const counted = (await j(`/api/tasks?project=${project}&counts=1&limit=1`)).counts;
  check("AC-112 its column's head counts it, TODO's does not", counted["WAIT FOR HUMAN"] === before["WAIT FOR HUMAN"] + 1 && counted.TODO === before.TODO, JSON.stringify([before, counted]));
  check("AC-117 the Kanban tab counts it as a card", await until(async () => await waiting() === waited + 1), await waiting());
  await j(`/api/tasks/${parent}`, "PATCH", { status: "WAIT FOR HUMAN" });
  const grouped = await until(async () => (await inColumn(parent, "TODO")) && await page.isVisible(`${card(parent)}.compact .cneeds .stbox:text("WAIT FOR HUMAN")`));
  check("AC-112 a main task waiting with a subtask open stands in TODO, folded, saying its own status", grouped, JSON.stringify(await inColumn(parent, "WAIT FOR HUMAN")));
  if (opts.shots) await page.locator(card(parent)).screenshot({ path: `${opts.shots}/ac112-grouped-parent.png` });
  check("AC-112 its waiting subtask stays a card of its own, unshifted", await until(async () => { const c = await inColumn(kid, "WAIT FOR HUMAN"); return c && !c[0]; }));
  check("AC-117 only the subtask counts as a waiting card", await until(async () => await waiting() === waited + 1) && (await j(`/api/tasks?project=${project}&counts=1&limit=1`)).counts["WAIT FOR HUMAN"] === before["WAIT FOR HUMAN"] + 1, await waiting());
  // AC-285, AC-294: the same manual check, once marked and once left as a plain question on an older board.
  const checks = [];
  for (const marked of [true, false]) {
    const id = (await j("/api/tasks", "POST", { title: "Check first Play on a phone", project })).id;
    checks.push(id);
    const data = JSON.stringify({ questions: true, question: { closes: marked } });
    intoStore(app, `INSERT INTO users (id, kind, name, role) VALUES ('agent:${id}', 'agent', 'Player tester', 'agent');
      INSERT INTO events (id, task, at, author, kind, text, data) VALUES ('q${id}', (SELECT id FROM tasks WHERE slug = '${id}'),
        unixepoch(), 'agent:${id}', 'comment', 'Tap Play in a fresh browser. The first note should sound immediately.', '${data}')`);
    await j(`/api/tasks/${id}`, "PATCH", { status: "WAIT FOR HUMAN" });
    ageMoves(app, id, 7 * 86400);
  }
  // AC-294: unanswered for a day, each fails by Dispatcher at a walk, with why
  ageMoves(app, kid, 25 * 3600);
  check("AC-294 a task a day in WAIT FOR HUMAN is FAILED", await until(async () => (await j(`/api/tasks/${kid}`)).status === "FAILED", 45000));
  check("AC-294 its history says who and why", (await j(`/api/tasks/${kid}`)).history.some((e) => /^No answer in 24 hours\./.test(e.text)));
  check("AC-294 one that waited less stays", (await j(`/api/tasks/${parent}`)).status === "WAIT FOR HUMAN");
  check("AC-294 its card stands in FAILED, a card of its own", await until(async () => { const c = await inColumn(kid, "FAILED"); return c && !c[0]; }));
  const [marked, oldCheck] = checks;
  check("AC-294 a week later the check stands, the unmarked question times out",
    await until(async () => (await j(`/api/tasks/${oldCheck}`)).status === "FAILED", 45000)
    && (await j(`/api/tasks/${marked}`)).status === "WAIT FOR HUMAN");
  const box = page.locator("#taskbox"), action = (name) => box.getByRole("button", { name, exact: true });
  for (const id of checks) {
    await cardInSight(page, id, 8000);
    await pressCard(page, id);
    if (id === oldCheck) {
      await action("Keep as reminder").click();
      await page.click("#confirmok");
    }
    await action("Accept and close").waitFor();
    check("AC-285 real check leads with the steps and no Run", await box.locator(".leads").getByText(/Tap Play/).isVisible()
      && !await action("Run").count() && !await action("Run from scratch").count() && !await action("Answer").count());
    if (opts.shots) await box.screenshot({ path: `${opts.shots}/check-${id}.png` });
    await action("Accept and close").click();
    await page.click("#confirmok");
    check("AC-285 the check closes as DONE without an agent", await until(async () => (await j(`/api/tasks/${id}`)).status === "DONE") && !startOf(app, id));
    await box.waitFor({ state: "hidden" });
  }
  // in its parent's column, outside TODO, a subtask stands right under it, shifted
  for (const id of [kid, parent]) await j(`/api/tasks/${id}`, "PATCH", { status: "DONE" });
  const under = await until(async () => { const c = await inColumn(kid, "DONE"); return c && c[0] && (await page.$$eval('.col[data-status="DONE"] .card', (l) => l.map((x) => x.dataset.id))).join().includes(`${parent},${kid}`); });
  check("AC-112 in its parent's column it stands right under it, shifted", under);
  for (const id of [kid, parent]) await j(`/api/tasks/${id}`, "PATCH", { status: "TODO" });
  await until(async () => !(await page.$(card(kid))) && (await inColumn(parent, "TODO")));
  const refused = await page.evaluate(async (up) => (await fetch("/api/tasks", { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ title: "second level", parent: up }) })).status, kid);
  check("AC-112 a second level is refused", refused >= 400, refused);

  // AC-118: DONE for 2 days leaves by itself, at a walk; its history says who
  const old = (await j("/api/tasks", "POST", { title: "done long ago", project })).id;
  const young = (await j("/api/tasks", "POST", { title: "done just now", project })).id;
  for (const id of [old, young]) await j(`/api/tasks/${id}`, "PATCH", { status: "DONE" });
  ageMoves(app, old, 3 * 24 * 3600);
  check("AC-118 DONE for 2 days archives itself", await until(async () => (await j(`/api/tasks/${old}`)).archived_at, 45000));
  // a board still loading has no cards at all: old gone counts only with young drawn beside it
  check("AC-118 it leaves the board", await until(async () => !(await page.$(card(old))) && !!(await page.$(card(young)))));
  check("AC-118 its history says Dispatcher did", (await j(`/api/tasks/${old}`)).history.some((e) => e.text === "Archived by Dispatcher"));
  check("AC-118 it keeps its status", (await j(`/api/tasks/${old}`)).status === "DONE");
  const kept = await j(`/api/tasks/${young}`), drawn = !!(await page.$(card(young)));
  check("AC-118 one DONE just now stays", !kept.archived_at && drawn, `archived_at ${kept.archived_at ?? "none"}, card ${drawn}`);

  // AC-118: a project's own Archived
  await j(`/api/tasks/${young}/archive`, "POST", { on: true });
  await page.click(`#fproject summary`);
  await page.click('#fproject button[aria-label="Edit Family"]');
  await page.waitForSelector("#projectbox[open]");
  await page.click("#projectarchived");
  await page.waitForSelector("#archivedpanel:not([hidden])");
  check("AC-118 the project's window shows its Archived in a tab", (await page.textContent("#projecthead")) === "Family" && await page.getAttribute("#projectarchived", "aria-selected") === "true");
  const rows = () => page.$$eval("#archivedlist li .linklike", (l) => l.map((b) => b.textContent));
  check("AC-118 newest first", await until(async () => (await rows()).length === 2 && (await rows())[0].startsWith(young), 4000), JSON.stringify(await rows()));
  await page.fill("#archivedfind", "long ago");
  check("AC-118 Find narrows it", await until(async () => (await rows()).length === 1 && (await rows())[0].startsWith(old), 4000));
  await page.click('#archivedlist li button:has-text("Return")');
  check("AC-118 Return takes it off the list", await until(async () => !(await rows()).length, 4000));
  check("AC-118 and it stands where it stood", await until(async () => { const t = await j(`/api/tasks/${old}`); return !t.archived_at && t.status === "DONE"; }));
  await page.fill("#archivedfind", "nothing like this");
  check("AC-118 an empty list says so", await until(() => page.isVisible("#archivednone"), 4000));
  await page.click('#projectbox button[value="cancel"]');
  await liveTaskClose(page, opts);
}
