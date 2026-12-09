// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// AC-290 against a fake terminumd (fake.mjs): a host whose sessions all stand in one project is a
// line at that project's foot, saying its state there; spread over projects or with none it is one
// line of its own; a row of its own, or a filter, shows it as a group again.

import { check, runningIn } from "./check.mjs";
import { drawn, group, item, openPage, pause, SIZES } from "./fake.mjs";

const H1 = "tmux:devbox:default:%5", H2 = "tmux:devbox:default:%6";
const PLACE = { name: "API", id: "p1", dir: "~/work/api" };
const host = (items, extra = {}) => group("devbox", items, { host: "devbox", session: "terminum", server: "devbox:default", state: "attached", place: PLACE, ...extra });
const rows = () => [item(H1, "host-one", { host: "devbox" }), item(H2, "host-two", { host: "devbox" })];
const project = (id, name, ...members) => ({ id, name, color: 0, host: "devbox", dir: "~/work/api", members });

export async function webHostLine(browser, name) {
  for (const [size, device] of SIZES) {
    runningIn(`${name} ${size}`);
    const { page, say } = await openPage(browser, { device, layout: [host(rows())] });
    await drawn(page);
    const seen = () => page.evaluate(() => {
      const g = document.querySelector('#sessions .hostgrp[data-wid="devbox/terminum"]');
      return g && { in: g.parentElement.closest(".grp.project")?.dataset.pid ?? "", part: g.dataset.part != null, drag: !!g.querySelector("h2[data-drag]"),
        compact: g.classList.contains("compact"), head: g.querySelector("h2 .toggle").textContent.replace(/︎/g, ""),   // the page keeps arrows as text (U+FE0E)
        title: g.querySelector("h2 .where")?.title ?? "", rows: g.querySelectorAll(".item").length, list: !!g.querySelector("ul"), pill: !!g.querySelector(".tsess"),
        state: g.querySelector(".gstate")?.textContent ?? "", reconnect: !!g.querySelector("button.reconnect"), menu: !!g.querySelector("h2 .hostbtn") };
    });
    const shows = async (groups, projects) => { say({ t: "projects", items: projects }); say({ t: "layout", groups }); await pause(page, 150); return seen(); };

    const both = await shows([host(rows())], [project("p1", "API", H1, H2)]);
    check("AC-290 a host whose sessions all stand in its project: a line at that project's foot, its menu kept, not a part of the list's order",
      both?.in === "p1" && both.head === "devboxconnected" && !both.pill && !both.list && !both.part && !both.drag && both.menu, JSON.stringify(both));

    const other = await shows([host(rows())], [project("p2", "Web", H1, H2)]);
    check("AC-290 all in another project: at that one's foot, naming the project its other sessions reach",
      other?.in === "p2" && other.head === "devboxconnected · → API" && /API's tasks as workers/.test(other.title), JSON.stringify(other));

    const down = await shows([host(rows(), { state: "reconnecting", why: "reconnecting (2 s)" })], [project("p1", "API", H1, H2)]);
    check("AC-81 a host that drops stays at its project's foot, saying so under its name", down?.in === "p1" && down.head === "devbox" && down.state === "reconnecting (2 s)", JSON.stringify(down));

    const failed = await shows([{ ...host(rows(), { state: "failed", why: "ssh: connect timed out" }), reconnect: true }], [project("p1", "API", H1, H2)]);
    check("AC-81 a host that stopped trying: at its project's foot, why and Reconnect", failed?.in === "p1" && failed.state === "ssh: connect timed out" && failed.reconnect, JSON.stringify(failed));

    const spread = await shows([host(rows())], [project("p1", "API", H1), project("p2", "Web", H2)]);
    check("AC-290 its sessions spread over projects: one line of its own naming them",
      spread && !spread.in && spread.part && spread.compact && spread.head === "devbox2 sessions in API, Web" && !spread.list, JSON.stringify(spread));

    const none = await shows([host([])], []);
    check("AC-290 a host with no session at all: one line of its own saying so", none && !none.in && none.compact && none.head === "devboxno sessions · → API", JSON.stringify(none));

    const left = await shows([host(rows())], [project("p1", "API", H1)]);
    check("AC-290 a row in no project: the group as it was, its session pill, its row, → API",
      left && !left.in && !left.compact && left.pill && left.rows === 1 && left.head.endsWith("→ API1 session"), JSON.stringify(left));

    await shows([host(rows())], [project("p1", "API", H1, H2)]);
    await page.evaluate(() => { const f = document.getElementById("filter"); f.value = "host-one"; f.dispatchEvent(new Event("input", { bubbles: true })); });   // a phone's list is closed
    await pause(page, 150);
    const filtered = await seen(), matched = await page.locator('#sessions .grp.project[data-pid="p1"] .item').count();
    check("AC-290 a filter shows the project's matching rows, not the host at its foot", (!filtered || !filtered.in) && matched === 1, JSON.stringify({ filtered, matched }));
    await page.context().close();
  }
}
