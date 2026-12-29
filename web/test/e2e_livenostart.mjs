// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// A routine whose agent's program ends at its start, against a real private terminumd (terminum-schedules.md AC-162):
// what its card, its firing and the board say; what the task's window says was run and what to change (terminum-kanban.md
// AC-296), the way from it to the agent's window, and the repaired agent's run: `node web/test/e2e_live.mjs chromium liveNoStart`.
import { check, until } from "./check.mjs";
import { boardKit, scheduleDue } from "./boardkit.mjs";

const FAKE = new URL("../../scripts/fake_agent.py", import.meta.url).pathname;
const WHY = "Session did not start: the program ended with exit 7";

export async function liveNoStart(page, live) {
  const { j, open, cli } = boardKit(page, live);
  const works = `python3 -I ${FAKE} ${cli} --kind claude`;
  const project = (await j("/api/task-projects", "POST", { name: "Broken start", dir: live.work })).id;
  const agent = { project, name: "Quitter", kind: "claude", command: `${works} --start fast`, at_once: 2 };
  const a = (await j("/api/task-agents", "POST", agent)).id;
  const routine = await j("/api/schedules", "POST", { title: "Nightly check", body: "FINISHES the check.", project, severity: "P2", agent: a, cron: "0 0 1 1 *", budget_minutes: 20 });
  check("AC-162 the routine is kept", routine.code === 200, JSON.stringify(routine));
  await open(`?project=${project}`);
  if (await page.getAttribute("#railsched", "aria-expanded") === "false") await page.click("#railsched");
  const mine = async () => (await j("/api/schedules")).schedules.find((s) => s.id === routine.id);
  const said = async () => (await page.locator("#schedgrid .schedfailed").allTextContents()).join("|");
  const failed = async () => (await j(`/api/tasks?project=${project}&status=FAILED`)).tasks.map((t) => t.id);

  // due: the window opens, so the press goes through; the program ends then
  scheduleDue(live.app, routine.id);
  let first;
  check("AC-162 a firing whose program ends at its start fails its task", await until(async () => {
    first = (await mine()).last;
    return first?.status === "FAILED";
  }, 20000), JSON.stringify(first));
  scheduleDue(live.app, routine.id, false);
  check("AC-162 AC-163 the routine's card says why, unasked", await until(async () => await said() === WHY), await said());
  const fire = async () => (await j(`/api/schedule-fires?schedule=${routine.key}`)).fires[0];
  let f = await fire();
  check("AC-162 its firing did not start, and keeps what went in", f.state === "failed" && f.why === WHY && f.prompt.includes("FINISHES the check."), JSON.stringify(f));

  // again with nothing repaired: one card, the last
  const second = (await j(`/api/schedules/${routine.id}/run`, "POST")).task;
  check("AC-162 a second start that fails leaves one card", await until(async () => (await mine()).last?.status === "FAILED" && JSON.stringify(await failed()) === JSON.stringify([second]), 20000),
    JSON.stringify({ first: first.task, second, failed: await failed() }));
  check("AC-162 the one before is archived, not gone", Boolean((await j(`/api/tasks/${first.task}`)).archived_at));

  // the human reads that task on the board they have open: what was run, on which agent, what to change; and changes it
  await page.click("#schedgrid .schedlast button");
  await page.waitForSelector("#taskbox[open] .evrecover");
  const words = (at) => page.textContent(`#taskbox ${at}`);
  check("AC-296 its window says the command line that was run, and on which agent", (await words(".evstart")).startsWith(`Quitter ran ${agent.command}`), await words(".evstart"));
  check("AC-296 and what to do, its routine's next firings starting the same way until then",
    await words(".evrecover p") === `Remove the cause named above, then press Run: it starts on Quitter. ${routine.key} starts Quitter the same way at each firing until the cause is removed.`, await words(".evrecover p"));
  const runSays = () => page.getAttribute('#taskacts button[data-key="Enter"]', "title");
  check("AC-122 Run names the agent it starts on", (await runSays()).startsWith("On Quitter: "), await runSays());
  await page.click("#taskbox .evstart button");
  check("AC-296 a press on its name opens that agent's window", await until(async () => await page.isVisible("#agentbox[open]") && await page.inputValue("#agentname") === "Quitter"));
  const keep = async (command) => { await page.fill("#agentcommand", command); await page.click("#agentok"); };
  await keep("env X=1 codex");
  const wrong = "This command starts Codex, and Kind is Claude Code: change one of them.";
  check("AC-137 refused: a command that starts the other kind's program", await until(async () => await page.textContent("#agenterror") === wrong) && await page.isVisible("#agentbox[open]"), await page.textContent("#agenterror"));
  await keep(works);
  check("AC-296 repaired, that agent's window closes on the task's, whose steps say so",
    await until(async () => !(await page.isVisible("#agentbox")) && await words(".evrecover p") === "Quitter has another command line now. Press Run: it starts on Quitter."), await words(".evrecover p"));
  check("AC-296 what was run stays as it was", (await words(".evstart")).startsWith(`Quitter ran ${agent.command}`), await words(".evstart"));

  // the human runs it: it ran, whatever its firing says
  await page.click('#taskacts button[data-key="Enter"]');
  check("AC-162 a human's RUN of it on the repaired agent finishes it", await until(async () => (await j(`/api/tasks/${second}`)).status === "DONE", 30000), (await j(`/api/tasks/${second}`)).status);
  check("AC-162 AC-163 and the routine's card on that page has nothing more to say", await until(async () => await page.$("#schedgrid .schedcard") && !(await page.$("#schedgrid .schedfailed"))), await said());
  f = await fire();
  check("AC-164 the Scheduled page keeps that its firing did not start", f.task === second && f.state === "failed" && f.status === "DONE", JSON.stringify(f));
  await page.goto(`${live.base}/scheduled/?schedule=${routine.key}`);
  const lines = () => page.locator("#fires .fstate.failed").allTextContents();
  check("AC-164 in words, on both firings' lines", await until(async () => { const l = await lines(); return l.length === 2 && l.every((w) => w.startsWith("did not start")); }), JSON.stringify(await lines()));
  // another page asks for the agent's or the routine's window by address
  await page.evaluate((p) => localStorage.setItem("board.project", JSON.stringify(p)), project);
  for (const [asked, box] of [[`agent=${a}`, "#agentbox"], [`routine=${routine.key}`, "#schedbox"]]) {
    await page.goto(`${live.base}/kanban/?${asked}`);
    const [name] = asked.split("=");               // the project last chosen may come back beside it (AC-111)
    check(`AC-150 /kanban/?${name}= opens its window and leaves the address`, await until(async () => await page.isVisible(`${box}[open]`) && !new URL(page.url()).searchParams.has(name)), page.url());
  }
  await j(`/api/schedules/${routine.id}`, "DELETE");
}
