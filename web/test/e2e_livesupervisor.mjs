// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// AC-222, AC-223 and AC-263 through the signed-in page and a private terminumd.
import { boardKit, intoStore } from "./boardkit.mjs";
import { check, until } from "./check.mjs";

const RULE = "flow.failed_no_reason";

export async function liveSupervisor(page, opts) {
  const { j, open } = boardKit(page, opts);

  async function putProject(name) {
    const made = await j("/api/task-projects", "POST", { name });
    if (!made.id) throw new Error(made.error);
    return { id: made.id, path: `/api/task-projects/${made.id}/supervisor` };
  }

  const api = await putProject("Supervisor API"), web = await putProject("Supervisor Web");
  const unsigned = await fetch(`${opts.base}${api.path}/screen`);
  check("AC-223 a signed-out read gets no project evidence", unsigned.status === 401, String(unsigned.status));
  const foreign = await j("/api/task-agents", "POST", { name: "Web agent", project: web.id, kind: "claude", command: "true" });
  const refused = await j(`${api.path}/settings`, "PUT", { revision: 0, settings: { tiers: { small: foreign.id } } });
  check("AC-222 the live settings API names the foreign tier without applying it",
    refused.code === 400 && /^Small:.*project's pool/.test(refused.error), refused.error);
  await j(`/api/task-agents/${foreign.id}`, "DELETE");

  await open(`?project=${api.id}`);
  await page.click("#projectcog");
  await page.click("#projectsupervisor");
  const panel = page.locator("#supervisorpanel");
  await panel.getByLabel("Level", { exact: true }).selectOption("observer");
  await panel.getByText("Project template", { exact: true }).click();
  await panel.getByLabel("Project type").selectOption("commercial_app");
  await panel.getByRole("button", { name: "Fill settings draft" }).click();
  const goal = panel.getByLabel("Release cadence target", { exact: true });
  await goal.fill("Publish a safe update each week.");
  await panel.getByLabel("Never list, one rule per line").fill("Never ship without review");
  await panel.getByLabel("An existing migration file is edited").selectOption("Never ship without review");
  check("AC-263 filling the real settings form leaves the saved pack and switch alone",
    (await j(`${api.path}/settings`)).revision === 0 && !(await j(api.path)).enabled);
  await page.click("#supervisorok");
  check("AC-222, AC-213 the live tab keeps settings, and the never rule tied to a checked fact, in the correct project", await until(async () => {
    const a = await j(`${api.path}/settings`), b = await j(`${web.path}/settings`);
    return a.settings.level === "observer" && a.settings.charter.never[0] === "Never ship without review"
      && a.settings.charter.never_checks?.["arch.migration_edited"] === "Never ship without review"
      && a.settings.charter.indicator_targets.releases === "Publish a safe update each week."
      && a.settings.charter.surfaces.t3.includes("billing/**") && !a.confirmed_probes.length
      && b.settings.level === "operator" && !b.settings.charter.never.length;
  }));

  await liveNever(page, panel, () => j(`${api.path}/settings`));

  await panel.getByText("Detectors and mutes", { exact: true }).click();
  const detector = panel.locator(`details[data-section="${RULE}"]`);
  await panel.getByText(RULE, { exact: true }).click();
  await detector.getByLabel("Threshold", { exact: true }).selectOption("absolute");
  await detector.getByLabel("Limit", { exact: true }).fill("0");
  await page.click("#supervisorok");
  check("AC-222 the live store keeps an explicit threshold", await until(async () =>
    (await j(`${api.path}/settings`)).settings.detectors[RULE]?.threshold.absolute === 0));

  await page.click("#supervisoron");
  check("AC-222 the live switch attaches its project independently",
    await until(async () => (await j(api.path)).enabled && !(await j(web.path)).enabled));
  await until(async () => (await j(api.path)).attachment, 30000);
  await page.click("#supervisorrefresh");
  check("AC-222 a scanned project's tab shows the built-in watchdogs and no error",
    await until(() => panel.getByText("self.collector_dead — Built-in watchdog.", { exact: true }).isVisible())
    && await page.isHidden("#supervisorswitcherror") && await page.isHidden("#supervisorsaveerror"));
  const windows = (await j(`${api.path}/settings`)).detector_defaults;
  check("AC-222 the real settings name no window for a detector of the present state",
    windows["flow.stuck"].window_days === null && windows[RULE].window_days > 0);

  const set = await j(`${web.path}/settings`, "PUT", { revision: 0, settings: { detectors: { [RULE]: { threshold: { absolute: 0 } } } } });
  if (set.code !== 200) throw new Error(set.error);
  await j(web.path, "PUT", { enabled: true });
  for (const project of [api, web]) {
    const task = await j("/api/tasks", "POST", { title: "Fixture failure", project: project.id });
    const moved = await j(`/api/tasks/${task.id}`, "PATCH", { status: "FAILED" });
    if (moved.code !== 200) throw new Error(moved.error);
  }

  let ours, theirs;
  check("AC-223 the real collector publishes the same detector in two projects with different evidence", await until(async () => {
    ours = (await j(`${api.path}/screen`)).signals.find((s) => s.detector === RULE);
    theirs = (await j(`${web.path}/screen`)).signals.find((s) => s.detector === RULE);
    return ours?.evidence.length && theirs?.evidence.length && ours.evidence[0].id !== theirs.evidence[0].id;
  }, 30000));
  if (!ours || !theirs) throw new Error("The fixture did not collect both signals.");

  await panel.getByRole("link", { name: "Open Supervisor screen" }).click();
  await page.getByRole("heading", { name: "Supervisor API · Supervisor" }).waitFor();
  await page.locator("#sv-history > summary").click();
  await page.locator("#sv-signals summary").filter({ hasText: "reasonless_failures" }).click();
  await page.locator("#sv-signals details[open] .sv-evidence").waitFor();
  check("AC-223 the live screen shows the correct signal evidence and seven guarded indicators",
    await page.locator("#sv-score summary").count() === 7
    && await page.getByText(ours.evidence[0].id, { exact: false }).isVisible()
    && !await page.getByText(theirs.evidence[0].id, { exact: false }).count());
  await page.locator("#sv-score summary").filter({ hasText: "Release cadence" }).click();
  check("AC-263 the real scoreboard shows the goal saved from the template",
    await until(() => page.getByText("Target · Publish a safe update each week.", { exact: true }).isVisible()));
  check("AC-223 the live scoreboard says which data is missing",
    await until(() => page.getByText("Not measured yet (Git release tags are unavailable.)", { exact: true }).isVisible()));
  await liveDecided(page, opts, j, web);
  await j(api.path, "PUT", { enabled: false });
  await j(web.path, "PUT", { enabled: false });
  await liveBreaker(page, opts, j, web);
}

/** AC-213: a fact follows its never line as the owner rewrites it, and is untied when the line is removed; both save. */
async function liveNever(page, panel, read) {
  const list = panel.getByLabel("Never list, one rule per line");
  const saves = async (never, tie) => {
    await list.fill(never);
    await page.click("#supervisorok");
    return until(async () => {
      const { charter } = (await read()).settings;
      return charter.never[0] === never && charter.never_checks?.["arch.migration_edited"] === tie;
    });
  };
  check("AC-213 the real save takes a rewritten never line with the fact tied to it",
    await saves("Never release without review", "Never release without review") && await page.isHidden("#supervisorsaveerror"));
  await list.fill("");
  check("AC-213 the real save takes a list the tied line was removed from, and unties its fact",
    await saves("Keep main green", undefined) && await page.isHidden("#supervisorsaveerror"));
}

/** AC-240: a date of the charter that passed asks nobody: it is listed, and its key opens the settings on the board. A
 *  request the store holds as a round left it becomes a task by its key, and nothing waits on the board. */
async function liveDecided(page, opts, j, { id, path }) {
  const { revision, settings } = await j(path + "/settings"), at = Math.floor(Date.now() / 1000);
  const saved = await j(path + "/settings", "PUT", { revision, settings: { ...settings, charter: { ...settings.charter, priority_review_at: at - 86400 } } });
  if (saved.code !== 200) throw new Error(saved.error);
  const count = '{"firings":0,"disabled":false,"measured_cutoffs":0,"unavailable_cutoffs":0,"exact_right":0,"exact_wrong":0}';
  const card = JSON.stringify({ title: "A check lacks something it needs", happened: "An investigation found it.", decided: "No task was made.",
    keys: [{ id: "do", label: "Make it a task", next: "A task goes to TODO.", act: "press" }] });
  intoStore(opts.app, `
    BEGIN;
    INSERT INTO supervisor_config_changes (id,project,detector,class,author,at,generation,revision,proposal,replay,previous,next)
      SELECT 900,project,'${RULE}','engine','live-round',${at},generation,0,'{"detector":"${RULE}","action":{"operation":"engine","requirement":"query"}}',
        '{"at":${at},"first":null,"source":"live fixture","before":${count},"after":${count},"labeled_weeks":[],"proof":"live"}','null','null'
      FROM project_supervisor WHERE project = '${id}';
    INSERT INTO supervisor_taken (project,kind,source,at,card) VALUES ('${id}','change','900',${at},'${card}');
    COMMIT;`);
  const titles = async () => (await j(path + "/screen")).taken.entries.map((e) => e.title);
  check("AC-240 a charter date that passed is listed as decided, and no card waits for it",
    await until(async () => (await titles()).includes("The project's priorities stay as they are"), 30000)
    && (await j(`/api/tasks?project=${id}&status=WAIT%20FOR%20HUMAN`)).tasks.length === 0);
  await page.goto(`${opts.base}/supervisor/?project=${id}`);
  const entry = (title) => page.locator("#sv-decided details").filter({ has: page.locator("summary", { hasText: title }) });
  const lacking = entry("A check lacks something it needs");
  await lacking.locator("summary").click();
  await lacking.getByRole("button", { name: "Make it a task" }).click();
  check("AC-240 the live press makes the task, and its entry says which, without keys",
    await until(() => lacking.getByText("is in TODO", { exact: false }).isVisible()) && await lacking.getByRole("button").count() === 0);
  const charter = entry("The project's priorities stay as they are");
  await charter.locator("summary").click();
  await charter.getByRole("link", { name: "Open the charter" }).click();
  // a whole new page: the board's modules and first reads come before its window, 6 s seen on a loaded machine
  const from = Date.now(), level = page.locator("#supervisorpanel").getByLabel("Level", { exact: true });
  const opened = await until(async () => new URL(page.url()).pathname === "/kanban/" && await level.isVisible(), 30000);
  check("AC-240 the live link opens the project's settings on the Supervisor tab", opened,
    `${Date.now() - from} ms${opened ? "" : `; ${await whatShows(page)}`}`);
}

/** The page's address and what the project window's Supervisor tab shows, for a check that found it not there. */
async function whatShows(page) {
  const shows = await page.evaluate(() => {
    const at = (id) => document.getElementById(id), panel = at("supervisorpanel");
    return {
      window: !!at("projectbox")?.open, tab: panel ? !panel.hidden : null,
      says: [at("toast"), at("supervisorsaveerror"), panel].map((e) => e?.innerText.trim().slice(0, 120)).filter(Boolean),
    };
  }).catch((e) => e.message.split("\n")[0]);
  return `at ${page.url()} shows ${JSON.stringify(shows)}`;
}

async function liveBreaker(page, opts, j, { id, path }) {
  const detector = "flow.failed_repeat", at = Math.floor(Date.now() / 1000);
  const task = await j("/api/tasks", "POST", { title: "Retained replay fixture", project: id });
  if (!/^[a-f0-9]{12}$/.test(id) || !/^[A-Z0-9-]+$/.test(task.id)) throw new Error("Unexpected fixture ID.");
  intoStore(opts.app, `
    BEGIN;
    UPDATE tasks SET created_at = ${at - 56 * 86400} WHERE slug = '${task.id}';
    UPDATE events SET at = ${at - 56 * 86400} WHERE task = (SELECT id FROM tasks WHERE slug = '${task.id}');
    INSERT INTO supervisor_incidents (project,subject_kind,subject_id,opened_at,last_firing_at)
      VALUES ('${id}','project','breaker-browser-fixture',${at},${at});
    INSERT INTO supervisor_incident_events (incident,at,kind,actor,fingerprint,detector,metric,level,value,threshold)
      VALUES (last_insert_rowid(),${at},'signal','system','breaker-browser-fixture','${detector}','failed_runs',3,4,2);
    INSERT INTO supervisor_actions (project,detector,response,kind,source,fingerprint,target,at)
      SELECT '${id}',detector,'R5','alert',id,fingerprint,incident,at FROM supervisor_incident_events WHERE id = last_insert_rowid();
    COMMIT;`);
  await page.goto(`${opts.base}/supervisor/?project=${id}`);
  const wrong = page.getByRole("button", { name: /^This is wrong/ });
  await wrong.click();
  const breaker = page.locator("#sv-breakers details");
  await breaker.getByText(/Breaker open/).click();
  check("AC-247 the signed-in page marks an alert and shows the open rule breaker",
    await page.locator("#sv-incidents").getByText(/^Marked wrong/).isVisible()
    && await page.locator("#sv-outcomes").getByText(/1 wrong/).isVisible());
  const saved = await j(path + "/settings");
  await j(path + "/settings", "PUT", { revision: saved.revision, settings: { ...saved.settings,
    detectors: { ...saved.settings.detectors, [detector]: { threshold: { absolute: 3 } } } } });
  await breaker.getByRole("button", { name: "Review rule change" }).click();
  const restore = breaker.getByRole("button", { name: "Restore autonomy" });
  await restore.waitFor();
  const measured = await breaker.getByText(/0 before · 0 after/).isVisible();
  await restore.click();
  check("AC-247 the live owner key restores the reviewed detector and retains its verdict",
    measured && await until(() => page.getByText("No open breakers.").isVisible())
    && await page.locator("#sv-outcomes").getByText(/1 wrong/).isVisible());
  const acknowledge = page.locator("#sv-incidents").getByRole("button", { name: "Acknowledge", exact: true });
  await acknowledge.click();
  await page.locator(".incident-bar").waitFor({ state: "hidden" });
}
