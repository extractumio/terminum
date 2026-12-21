// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// AC-51 in a page around it: a cd reaches the loaded panel as `fb-cwd` and its tree re-roots in
// place: the frame is not loaded anew, the rows of the folder left stay drawn until the new
// folder's are in (no empty tree, no "reading…" between), the newest of two folders wins, a
// reveal sent with a folder is about that folder's tree, a save crossing the cd is no failure, and
// a folder that is gone says why.
import { base, check, PANE_B, panelUrl, SB, toastLog, within } from "./e2e_harness.mjs";
import { watchTree } from "../../web/test/check.mjs";

const row = (p) => `#tree .row[data-p="${SB}/${p}"]`;

export async function panelCd(context) {
  const ep = await context.newPage();
  await ep.goto(new URL("/custom.css", base).href);   // any same-origin document will do
  await ep.evaluate((src) => {
    document.body.append(Object.assign(document.createElement("iframe"), { src, id: "files", style: "width:500px;height:800px" }));
  }, panelUrl(PANE_B, `${SB}/src`));
  const tell = (type, path) => ep.evaluate(([type, path]) => document.getElementById("files").contentWindow.postMessage({ type, path }, location.origin), [type, path]);
  const frame = await (await ep.$("#files")).contentFrame();
  const crumbs = () => frame.getAttribute("#crumbs", "title");
  await frame.waitForSelector(row("src/main.rs"));
  await watchTree(frame);

  await tell("fb-cwd", `${SB}/docs`);
  await within("AC-51 a cd named by the page: the tree lists that folder", (ms) => frame.waitForSelector(row("docs/guide.md"), { timeout: ms }));
  const moved = await frame.evaluate(() => ({ kept: window.__kept === true, between: window.__between, old: !!document.querySelector('#tree .row[data-p$="/src/main.rs"]') }));
  check("AC-51 … in place: the frame is not loaded anew, and the tree is never drawn empty or reading between the two folders",
    moved.kept && !moved.between.length && !moved.old && (await crumbs()) === `${SB}/docs`, JSON.stringify({ ...moved, crumbs: await crumbs() }));

  await tell("fb-cwd", "docs/../..");                  // not a full path: not a folder terminumd named
  await ep.waitForTimeout(300);
  check("AC-51 a folder that is not a full path is not taken", (await crumbs()) === `${SB}/docs` && !!(await frame.$(row("docs/guide.md"))), await crumbs());

  await tell("fb-cwd", `${SB}/src`);
  await tell("fb-cwd", `${SB}/data`);
  await within("AC-51 two folders in a row: the tree ends on the newest", (ms) => frame.waitForFunction((want) => document.getElementById("crumbs").title === want && !!document.querySelector(`#tree .row[data-p^="${want}/"]`), `${SB}/data`, { timeout: ms }));
  await ep.waitForTimeout(300);
  check("AC-51 … and stays there", (await crumbs()) === `${SB}/data`, await crumbs());

  await tell("fb-cwd", SB);
  await tell("fb-reveal", `${SB}/docs/guide.md`);
  await within("AC-51 a reveal sent with a folder waits for that folder's tree", (ms) => frame.waitForSelector(`${row("docs/guide.md")}.sel`, { timeout: ms }));

  // a save of the tree left (an expanded folder) still on its way when the cd lands: terminumd refuses it as
  // stale, and the newer read already brought its version, so nothing failed and nothing is said
  await toastLog(frame);
  let out, letGo;
  const saving = new Promise((r) => { out = r; }), rooted = new Promise((r) => { letGo = r; });
  const held = async (route) => { if (route.request().method() === "PUT") { out(); await rooted; } await route.continue(); };
  await ep.route("**/fb/api/workspace**", held);
  await frame.click(`${row("src")} .chev`);
  await frame.waitForSelector(row("src/main.rs"));
  await saving;                                        // its debounced save is out, and held
  await tell("fb-cwd", `${SB}/data`);
  await frame.waitForFunction((want) => document.getElementById("crumbs").title === want, `${SB}/data`);
  const refused = ep.waitForResponse((r) => r.request().method() === "PUT" && r.url().includes("/fb/api/workspace"));
  letGo();
  const status = (await refused).status();
  await ep.waitForTimeout(200);                        // what the panel makes of the refusal
  await ep.unroute("**/fb/api/workspace**", held);
  const said = await frame.evaluate(() => window.__toasts);
  check("AC-51 a save of the folder left that crosses the cd is not called a failure", status === 409 && !said.some((t) => t.includes("not saved")) && (await crumbs()) === `${SB}/data`, JSON.stringify({ status, said }));

  await tell("fb-cwd", `${SB}/no-such-folder`);
  await within("AC-51 a folder that is gone says why in the tree", (ms) => frame.waitForFunction(() => document.getElementById("tree").textContent.includes("No such file"), null, { timeout: ms }));
  check("AC-51 … still the same frame", await frame.evaluate(() => window.__kept === true));
  await tell("fb-cwd", `${SB}/src`);
  await frame.waitForSelector(row("src/main.rs"));
  await ep.close();
}
