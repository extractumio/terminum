// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// AC-290 against a fake terminumd (fake.mjs): a healthy host whose sessions all stand in projects is
// one line saying where they are; a row of its own, a failure or a filter shows it as a group again.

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
      return g && { compact: g.classList.contains("compact"), head: g.querySelector("h2 .toggle").textContent.replace(/\uFE0E/g, ""),   // the page keeps arrows as text (U+FE0E)
        title: g.querySelector("h2 .where")?.title ?? "",
        rows: g.querySelectorAll(".item").length, list: !!g.querySelector("ul"), pill: !!g.querySelector(".tsess"), state: g.querySelector(".gstate")?.textContent ?? "" };
    });
    const shows = async (groups, projects) => { say({ t: "projects", items: projects }); say({ t: "layout", groups }); await pause(page, 150); return seen(); };

    const both = await shows([host(rows())], [project("p1", "API", H1, H2)]);
    check("AC-290 a host whose sessions all stand in its project: one line naming them, no session pill, no list",
      both?.compact && both.head === "devbox2 sessions in API" && !both.pill && !both.list && /API's tasks as workers/.test(both.title), JSON.stringify(both));

    const elsewhere = await shows([host(rows())], [project("p2", "Web", H1, H2)]);
    check("AC-290 its sessions in another project: that one named, then the project its other sessions reach",
      elsewhere?.compact && elsewhere.head === "devbox2 sessions in Web · → API", JSON.stringify(elsewhere));

    const none = await shows([host([])], []);
    check("AC-290 a host with no session at all: one line saying so", none?.compact && none.head === "devboxno sessions · → API", JSON.stringify(none));

    const left = await shows([host(rows())], [project("p1", "API", H1)]);
    check("AC-290 a row in no project: the group as it was, its session pill, its row, → API",
      left && !left.compact && left.pill && left.rows === 1 && left.head.endsWith("→ API1 session"), JSON.stringify(left));

    const down = await shows([host([], { state: "reconnecting", why: "reconnecting (2 s)" })], [project("p1", "API", H1, H2)]);
    check("AC-81 a host that drops is a group again, saying so", down && !down.compact && down.state === "reconnecting (2 s)", JSON.stringify(down));

    const failed = await shows([{ ...host([], { state: "failed", why: "ssh: connect timed out" }), reconnect: true }], [project("p1", "API", H1, H2)]);
    check("AC-81 a host that stopped trying is a group again, with its Reconnect", failed && !failed.compact && failed.state === "ssh: connect timed out", JSON.stringify(failed));
    await page.context().close();
  }
}
