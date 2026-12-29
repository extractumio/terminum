// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// AC-61 checks for e2e_panel.mjs: many panels at once each load, because events come over a
// WebSocket (a browser keeps 6 HTTP connections per host), and terminumd refuses a socket from
// another origin or without the sign-in (its subprotocols ["tm", secret]).

import fs from "node:fs";
import http from "node:http";
import { check, panelUrl, PORT, within } from "./e2e_harness.mjs";

const PANELS = 12;

/** The status terminumd answers a WebSocket upgrade of the panel's socket with. */
const upgrade = (headers) => new Promise((resolve) => {
  const req = http.get({ host: "127.0.0.1", port: PORT, path: "/fb/api/ws", headers: {
    Connection: "Upgrade", Upgrade: "websocket", "Sec-WebSocket-Version": "13", "Sec-WebSocket-Key": "dGhlIHNhbXBsZSBub25jZQ==", ...headers,
  } });
  req.on("upgrade", (res, socket) => { socket.destroy(); resolve(res.statusCode); });
  req.on("response", (res) => { res.resume(); resolve(res.statusCode); });
  req.on("error", () => resolve(0));
});

/** How often this container refused a process or ended one for memory so far (its root control group's
 *  counters, `max` and `oom_kill`); none to read (a Mac, a plain host): "". A browser short of either
 *  crashes its pages, or never starts them. */
const refusals = () => [["pids", /^max \d+/m], ["memory", /^oom_kill \d+/m]].map(([of, count]) => {
  try { return fs.readFileSync(`/sys/fs/cgroup/${of}.events`, "utf8").match(count)?.[0] ?? ""; } catch { return ""; }
}).join(" ");

/** What a panel shows, for the log of a red run. */
const shows = (p) => Promise.race([
  p.evaluate(() => {
    const tree = document.getElementById("tree"), text = (id) => document.getElementById(id)?.textContent;
    return JSON.stringify({ at: location.pathname, notice: text("notice"), toast: text("toast"), scroll: tree?.scrollTop, height: tree?.clientHeight, tree: tree?.textContent.slice(0, 200) });
  }).catch((e) => e.message.split("\n")[0]),
  new Promise((r) => setTimeout(r, 2000, "no answer from its page")),
]);

export async function manyPanels(browser, row, secret) {
  const origin = `http://127.0.0.1:${PORT}`, signed = { "Sec-WebSocket-Protocol": `tm, ${secret}` };
  check("AC-61 the panel's origin with the sign-in opens the socket", await upgrade({ Origin: origin, ...signed }) === 101);
  check("AC-61 another origin is refused", await upgrade({ Origin: "http://evil.example", ...signed }) === 403);
  check("AC-61 no origin is refused", await upgrade(signed) === 403);
  check("AC-61 no sign-in is refused", await upgrade({ Origin: origin }) === 401);
  check("AC-61 a wrong sign-in is refused", await upgrade({ Origin: origin, "Sec-WebSocket-Protocol": `tm, ${"0".repeat(64)}` }) === 401);

  const ctx = await browser.newContext({ viewport: { width: 400, height: 500 } });
  await ctx.addInitScript((s) => localStorage.setItem("tm.session", s), secret);
  const pages = await Promise.all(Array.from({ length: PANELS }, () => ctx.newPage()));
  const sockets = [], before = refusals();
  let crashed = 0;
  for (const p of pages) {
    p.on("websocket", (ws) => sockets.push(ws.url()));
    p.on("crash", () => crashed++);
  }
  // a pane each, never shown before: a pane's kept scroll and open folders can leave a row undrawn
  await within(`AC-61 ${PANELS} panels at once all load their tree`, async (ms) => {
    const loads = await Promise.allSettled(pages.map(async (p, i) => {
      await p.goto(panelUrl(`many-${i}`), { timeout: ms });
      await p.waitForSelector(row("src"), { timeout: ms });
    }));
    const bad = loads.findIndex((l) => l.status === "rejected");
    if (bad >= 0) {
      const red = loads.filter((l) => l.status === "rejected").length;
      throw new Error(`${loads[bad].reason.message.split("\n")[0]} (${red} of ${PANELS}, ${crashed} crashed; refused by the machine: ${before} before, ${refusals()} after); panel ${bad} shows ${await shows(pages[bad])}`);
    }
  }, 15000);
  check(`AC-61 … each over its own event socket, no secret in its URL`, sockets.filter((u) => u.endsWith("/fb/api/ws")).length === PANELS && sockets.every((u) => !u.includes("t=")), sockets.join(" "));
  await ctx.close();
}
