// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// terminum-dispatcher.md AC-305 against a fake terminumd (fake.mjs): the session list leaves out the sessions
// Dispatcher runs tasks in unless Settings' "Show task sessions" is on; one opened from its task's card stands in the
// list while the page shows it; the list's menus count and close only what it lists; the board's list the same, its
// cards keeping their sessions' rows.
import { check, runningIn, until } from "./check.mjs";
import { drawn, fakeBoard, group, item, ORIGIN, openPage, pause, SIZES, THEME, WIDE } from "./fake.mjs";

const ID = (n) => `tmux:local:terminum:%${n}`;
// %1 the user's; %2 a task's run, %3 its agent's subagent in its window; %4 another task's run; %5 the user's
const layout = (...left) => [group("main", [
  item(ID(1), "mine"),
  item(ID(2), "run of API-1", { index: "2", window: "@2", agent: "claude", taskRun: ID(2) }),
  item(ID(3), "its subagent", { index: "2", window: "@2", pane: 2, taskRun: ID(2) }),
  item(ID(4), "run of API-2", { index: "3", window: "@3", agent: "claude", taskRun: ID(4) })].filter((it) => !left.includes(it.id))),
group("notes", [item(ID(5), "notes", { window: "@5" })])];
const PROJECT = { id: "api", name: "API", color: 0, host: null, dir: "/Users/alex/api", members: [ID(1), ID(4)] };

const rows = (page) => page.evaluate(() => [...document.querySelectorAll("#sessions .item")].map((r) => r.dataset.id.split(":").pop()).join());
const open = (page, id) => page.evaluate((id) => { location.hash = `#/${encodeURIComponent(id).replaceAll("%3A", ":")}/`; }, id);   // as a card's session row leads (tasklink.js)

export async function webTaskSessions(browser, name) {
  for (const [size, device] of SIZES) {
    const at = `(${name} ${size})`;
    runningIn(`${name} ${size}`);
    const f = await openPage(browser, { device, layout: layout() });
    const { page, sent } = f;
    await drawn(page);
    const shown = () => sent.filter((m) => m.t === "sub").pop()?.id;
    const off = { rows: await rows(page), on: await page.evaluate(() => document.getElementById("tasksessions").checked),
      count: await page.evaluate(() => document.querySelector('#sessions section[data-wid="local/main"] .count')?.textContent) };
    check(`AC-305 ${at} by default the list has only the user's sessions, the switch off, the group counting what it lists`,
      off.rows === "%1,%5" && off.on === false && off.count === "1 session", JSON.stringify(off));

    // a group's and a project's menus act on what the list has
    if (device === WIDE) {
      const closeBy = async (sel) => {
        const before = sent.filter((m) => m.t === "kill").length;
        await page.click(sel, { button: "right" });
        await page.click('#rowmenu button[data-action="close"]');
        await page.waitForSelector("#confirmbox[open]", { timeout: 3000 }).catch(() => {});
        const asks = await page.evaluate(() => document.getElementById("confirmtitle").textContent);
        await page.click("#confirmok");
        await until(() => sent.filter((m) => m.t === "kill").length > before, 3000);
        return { asks, killed: sent.filter((m) => m.t === "kill").slice(before).map((m) => m.id.split(":").pop()).join() };
      };
      const g = await closeBy('#sessions section[data-wid="local/main"] h2 .label');
      check(`AC-305 ${at} Close Group counts and closes only the sessions the list has`, g.asks === "Close the group main and its session?" && g.killed === "%1", JSON.stringify(g));
      f.say({ t: "projects", items: [PROJECT], order: [] });
      await pause(page, 150);
      const p = await closeBy('#sessions section[data-pid="api"] h2 .label');
      check(`AC-305 ${at} Close Project too`, p.asks === "Close the project API and its session?" && p.killed === "%1", JSON.stringify(p));
      f.say({ t: "projects", items: [], order: [] });
      await pause(page, 150);
    }

    // the shown session closes: the next one shown is one the list has, never a task's
    const was = shown();
    f.say({ t: "layout", groups: layout(ID(1)) });
    await pause(page, 200);
    check(`AC-305 ${at} when the shown session closes, the page shows a listed one, not a task's`, was === ID(1) && shown() === ID(5) && await rows(page) === "%5", JSON.stringify({ was, now: shown(), rows: await rows(page) }));
    f.say({ t: "layout", groups: layout() });
    await pause(page, 150);

    // opened from its task's card: shown, and in the list with its window's panes while shown
    await open(page, ID(2));
    await until(() => shown() === ID(2), 3000);
    await pause(page, 150);
    const opened = { shown: shown(), rows: await rows(page), on: await page.evaluate(() => document.querySelector("#sessions .item.on")?.dataset.id.split(":").pop()) };
    check(`AC-305 ${at} a task's session opened by its address is shown, its row and its subagent's in the list while it is, no other task's`,
      opened.shown === ID(2) && opened.rows === "%1,%2,%3,%5" && opened.on === "%2", JSON.stringify(opened));
    await page.evaluate((id) => document.querySelector(`#sessions .item[data-id="${id}"]`).click(), ID(5));
    await until(() => shown() === ID(5), 3000);
    await pause(page, 150);
    check(`AC-305 ${at} its row leaves the list when another session is shown`, await rows(page) === "%1,%5", await rows(page));

    // the switch: terminumd is told, and its word shows or leaves them out on every page
    await page.evaluate(() => document.getElementById("tasksessions").click());
    await until(() => sent.some((m) => m.t === "tasksessions"), 3000);
    const told = sent.filter((m) => m.t === "tasksessions").pop();
    f.say({ t: "settings", page: { taskSessions: true } });
    await pause(page, 200);
    const on = { rows: await rows(page), on: await page.evaluate(() => document.getElementById("tasksessions").checked) };
    check(`AC-305 ${at} the switch tells terminumd; with page.taskSessions on the list has every session`,
      JSON.stringify(told) === JSON.stringify({ t: "tasksessions", on: true }) && on.rows === "%1,%2,%3,%4,%5" && on.on, JSON.stringify({ told, on }));
    f.say({ t: "settings", page: { taskSessions: false } });
    await pause(page, 200);
    const back = { rows: await rows(page), on: await page.evaluate(() => document.getElementById("tasksessions").checked) };
    check(`AC-305 ${at} off again, they leave the list and the switch says so`, back.rows === "%1,%5" && back.on === false, JSON.stringify(back));
    check(`no page error ${at}`, f.errors.length === 0, f.errors.join("; "));
    await f.close();
  }

  // the board: its list the same; a task's card keeps its session's row, which leads to the session
  const at = `(${name} Kanban)`;
  runningIn(`${name} Kanban`);
  const f = await openPage(browser, { device: WIDE, layout: layout(), url: "/kanban/" });
  const { page } = f;
  const task = (id, status, n) => ({ id, title: `task ${id}`, project: "api", status, severity: "P2", owner: "human", owner_name: "Alex", updated_at: 1_800_000_000, parent: null,
    session: { key: ID(n), closed: false } });
  const cards = { "IN PROGRESS": [task("API-1", "IN PROGRESS", 2)], FAILED: [task("API-2", "FAILED", 4)] };
  await fakeBoard(page, { meta: () => ({ projects: [{ id: "api", name: "API", color: 0 }], users: [], sessions: [], hosts: [], theme: THEME, agents: [] }),
    tasks: (status) => cards[status] ?? [], counts: { "IN PROGRESS": 1, FAILED: 1 } });
  await page.goto(`${ORIGIN}/kanban/`);
  await until(() => page.evaluate(() => document.querySelectorAll(".card .csession .item").length === 2), 5000);
  const board = await page.evaluate(() => ({ list: [...document.querySelectorAll("#sessions .item")].map((r) => r.dataset.id.split(":").pop()).join(),
    cards: [...document.querySelectorAll(".card")].map((c) => `${c.dataset.id}:${c.querySelector(".csession .item")?.dataset.id.split(":").pop()}`).sort().join() }));
  check(`AC-305 ${at} the board's list leaves the tasks' sessions out; their cards, IN PROGRESS and FAILED, keep their sessions' rows`,
    board.list === "%1,%5" && board.cards === "API-1:%2,API-2:%4", JSON.stringify(board));
  f.say({ t: "settings", page: { taskSessions: true } });
  check(`AC-305 ${at} with the setting on the board's list has them too`, await until(() => rows(page).then((r) => r === "%1,%2,%3,%4,%5"), 3000), await rows(page));
  f.say({ t: "settings", page: { taskSessions: false } });
  await until(() => rows(page).then((r) => r === "%1,%5"), 3000);
  await page.click('.card[data-id="API-1"] .csession .item');
  const led = await until(() => page.evaluate(() => location.pathname + decodeURIComponent(location.hash)).then((u) => u === `/sessions/#/${ID(2)}/`), 5000);
  check(`AC-305 ${at} a press on a card's session row leads to that session's page`, led, await page.evaluate(() => location.href));
  check(`no page error ${at}`, f.errors.length === 0, f.errors.join("; "));
  await f.close();
}
