// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// A routine whose agent's program ends at its start, against a real private terminumd (terminum-schedules.md AC-162):
// what its card, its firing and the board say, and a repaired agent's run: `node web/test/e2e_live.mjs chromium liveNoStart`.
import { check, until } from "./check.mjs";
import { boardKit, intoStore } from "./boardkit.mjs";

const FAKE = new URL("../../scripts/fake_agent.py", import.meta.url).pathname;
const WHY = "Session did not start: the program ended with exit 7";

export async function liveNoStart(page, live) {
  const { j, open, cli, card } = boardKit(page, live);
  const works = `python3 -I ${FAKE} ${cli} --kind claude`;
  const project = (await j("/api/task-projects", "POST", { name: "Broken start", dir: live.work })).id;
  const agent = { project, name: "Quitter", kind: "claude", command: `${works} --start fast`, at_once: 2 };
  const a = (await j("/api/task-agents", "POST", agent)).id;
  const routine = await j("/api/schedules", "POST", { title: "Nightly check", body: "FINISHES the check.", project, severity: "P2", agent: a, cron: "0 0 1 1 *", budget_minutes: 20 });
  check("AC-162 the routine is kept", routine.code === 200, JSON.stringify(routine));
  await open(`?project=${project}`);
  if (await page.getAttribute("#railsched", "aria-expanded") === "false") await page.click("#railsched");
  const mine = async () => (await j("/api/schedules")).schedules.find((s) => s.id === routine.id);
  const said = () => page.textContent("#schedgrid .schedfailed").catch(() => "");
  const failed = async () => (await j(`/api/tasks?project=${project}&status=FAILED`)).tasks.map((t) => t.id);

  // due: the window opens, so the press goes through; the program ends then
  intoStore(live.app, `UPDATE schedules SET cron = '*/1 * * * *', last_due = last_due - 3600 WHERE id = '${routine.id}'`);
  let first;
  check("AC-162 a firing whose program ends at its start fails its task", await until(async () => {
    first = (await mine()).last;
    return first?.status === "FAILED";
  }, 20000), JSON.stringify(first));
  intoStore(live.app, `UPDATE schedules SET cron = '0 0 1 1 *' WHERE id = '${routine.id}'`);
  check("AC-162 AC-163 the routine's card says why, unasked", await until(async () => await said() === WHY), await said());
  const fire = async () => (await j(`/api/schedule-fires?schedule=${routine.key}`)).fires[0];
  let f = await fire();
  check("AC-162 its firing did not start, and keeps what went in", f.state === "failed" && f.why === WHY && f.prompt.includes("FINISHES the check."), JSON.stringify(f));

  // again with nothing repaired: one card, the last
  const second = (await j(`/api/schedules/${routine.id}/run`, "POST")).task;
  check("AC-162 a second start that fails leaves one card", await until(async () => (await mine()).last?.status === "FAILED" && JSON.stringify(await failed()) === JSON.stringify([second]), 20000),
    JSON.stringify({ first: first.task, second, failed: await failed() }));
  check("AC-162 the one before is archived, not gone", Boolean((await j(`/api/tasks/${first.task}`)).archived_at));

  // the agent repaired, the human runs that task: it ran, whatever its firing says
  await j(`/api/task-agents/${a}`, "PATCH", { ...agent, command: works });
  await page.goto(`${live.base}/kanban/${second}`);
  await page.waitForSelector("#taskbox[open] .evrecover");
  await page.click('#taskacts button[data-key="Enter"]');
  check("AC-162 a human's RUN of it on the repaired agent finishes it", await until(async () => (await j(`/api/tasks/${second}`)).status === "DONE", 30000), (await j(`/api/tasks/${second}`)).status);
  await open(`?project=${project}`);
  check("AC-162 and the routine's card has nothing more to say", await until(async () => await page.isVisible("#schedgrid .schedcard") && !(await page.$("#schedgrid .schedfailed"))), await said());
  f = await fire();
  check("AC-164 the Scheduled page keeps that its firing did not start", f.task === second && f.state === "failed" && f.status === "DONE", JSON.stringify(f));
  await page.goto(`${live.base}/scheduled/?schedule=${routine.key}`);
  const lines = () => page.locator("#fires .fstate.failed").allTextContents();
  check("AC-164 in words, on both firings' lines", await until(async () => { const l = await lines(); return l.length === 2 && l.every((w) => w.startsWith("did not start")); }), JSON.stringify(await lines()));
  await j(`/api/schedules/${routine.id}`, "DELETE");
}
