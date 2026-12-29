// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// Dispatcher against the real Claude Code and Codex, only when asked (e2e_live.mjs, TM_TEST_REAL_AGENTS=1): what the
// fake agent of e2e_livedispatcher.mjs stands in for, their own screens and hooks.
import { boardKit, cardInSight, nap } from "./boardkit.mjs";
import { check, until } from "./check.mjs";
import { taskKit } from "./e2e_livedispatcher.mjs";

/** The real programs, when asked (TM_TEST_REAL_AGENTS=1, TM_TEST_CLOCK_SCALE=1): the user's Claude Code
 *  and Codex logins, a few short model calls; outside every gate. Their own screens and hooks hold the
 *  whole way: box, gate, prompt, hook, finish_task, the exit, the resume. */
export async function liveDispatcherReal(page, opts) {
  const { work } = opts;
  const { j, card } = boardKit(page, opts);
  const project = (await j("/api/task-projects", "POST", { name: "RealRuns", dir: work })).id;
  const add = async (name, kind, command) => (await j("/api/task-agents", "POST", { project, name, kind, command })).id;
  const { status, history, paneOf, hasStatus } = taskKit(j);
  const claude = await add("Real Claude", "claude", "claude --allowedTools mcp__plugin_terminum_terminum__execute_tool");
  const t = (await j("/api/tasks", "POST", { title: "Reply with the word ok, then call finish_task with the result in its sections, Outcome: ok", project })).id;
  const ran = await j(`/api/tasks/${t}/run`, "POST", { agent: claude });
  check("AC-121 real Claude Code: RUN starts", !!ran.run, JSON.stringify(ran));
  // a folder it does not know: Dispatcher waits for the human's answer, which leaves that folder's trust entry in ~/.claude.json
  await until(async () => {
    const pane = await paneOf(t), screen = pane ? opts.tmux("capture-pane", "-p", "-t", pane) : "";
    if (/trust this folder/.test(screen) && /❯ No/.test(screen)) opts.tmux("send-keys", "-t", pane, "Down", "Enter");
    return /[❯>] *$/m.test(screen) || ["IN PROGRESS", "DONE"].includes(await status(t));
  }, 30000);
  check("AC-121 real Claude Code: the gate reads its box, the hook says it took the prompt", await until(async () => ["IN PROGRESS", "DONE"].includes(await status(t)), 90000), await history(t));
  check("AC-123 real Claude Code: finish_task is DONE", await hasStatus(t, "DONE", 180000), await history(t));
  await page.goto(`${opts.base}/kanban/?project=${project}`);
  await cardInSight(page, t);
  check("AC-128 real Claude Code: the card shows CPU, memory and running time", await until(async () => /CPU \d+% · [\d.]+ GiB · \d+ min/.test(await page.textContent(`${card(t)} .cusage`).catch(() => "")), 60000), await page.textContent(card(t)));
  // the installed `terminum hook` is what a real agent runs: this holds once this build is installed
  if (process.env.TM_TEST_REAL_TOKENS) check("AC-129 real Claude Code: and the tokens of its transcript", await until(async () => /[\d,]+ tokens/.test(await page.textContent(`${card(t)} .cusage`).catch(() => "")), 60000), await page.textContent(card(t)));
  if (process.env.TM_TEST_REAL_TOKENS) {
    let spent;
    check("AC-129 real Claude Code: its finished task is priced by each answer's model", await until(async () => (spent = (await j(`/api/tasks?id=${t}`)).tasks?.[0]?.spent)?.usd > 0, 30000), JSON.stringify(spent));
  }
  // its own /exit: the exit code; then RUN goes on by the resume, in the same pane
  const pane = await paneOf(t);
  opts.tmux("send-keys", "-t", pane, "-l", "/exit");
  opts.tmux("send-keys", "-t", pane, "Enter");
  check("AC-123 real Claude Code: /exit records its exit code", await until(() => opts.tmux("display", "-p", "-t", pane, "#{@terminum-exit}").trim() === "0", 30000), opts.tmux("display", "-p", "-t", pane, "#{@terminum-exit}"));
  await nap(2000);
  const again = await j(`/api/tasks/${t}/run`, "POST", { comment: "Reply with the word ok again, then call finish_task with the result in its sections, Outcome: ok again" });
  check("AC-122 real Claude Code: the resume starts in its pane", !!again.run, JSON.stringify(again));
  check("AC-122 real Claude Code: the conversation goes on: the agent took it again", await until(async () => (await history(t)).split("The agent took it.").length === 3, 90000), await history(t));
  check("AC-122 real Claude Code: and it ends", await hasStatus(t, "DONE", 180000), await history(t));
  console.log("REAL claude history:", (await history(t)).slice(0, 900));
  // two tasks in one press: they go by number, the agent reads each by get_task and finishes each (AC-138)
  const pool = await add("Real pool", "claude", "claude --allowedTools mcp__plugin_terminum_terminum__execute_tool");
  const makes = async (title, text) => (await j("/api/tasks", "POST", { title, text, project })).id;
  const [first, second] = [await makes("First of two", "Finish this task with the result one."), await makes("Second of two", "Finish this task with the result two.")];
  const both = await j(`/api/tasks/${first}/run`, "POST", { agent: pool, also: [second], comment: "Do both, briefly." });
  check("AC-138 real Claude Code: one press runs two tasks", !!both.run, JSON.stringify(both));
  const third = await makes("A third", "");
  check("AC-158 real Claude Code: at its agent's limit a third waits", /at its limit of 1/.test((await j(`/api/tasks/${third}/run`, "POST", { agent: pool, queue: true })).waits ?? ""));
  await j(`/api/tasks/${third}/give-up`, "POST");
  check("AC-138 real Claude Code: both end DONE, from one session", await hasStatus(first, "DONE", 240000) && await hasStatus(second, "DONE", 120000) && await paneOf(first) === await paneOf(second), `${await history(first)} || ${await history(second)}`);
  check("AC-138 real Claude Code: and each result is its own", /\bone\b/.test(await history(first)) && /\btwo\b/.test(await history(second)), `${await history(first)} || ${await history(second)}`);
  check("AC-138 real Claude Code: its session idles, the cards stay on it", await until(async () => (await j("/api/tasks?counts=1")).slots.agents[pool]?.every((s) => s.idle), 90000) && (await j(`/api/tasks/${first}`)).agent?.name === "Real pool");
  if (!process.env.TM_TEST_REAL_CODEX) return;
  const codex = await add("Real Codex", "codex", "codex");
  const x = (await j("/api/tasks", "POST", { title: "Reply with the word ok", project })).id;
  const xr = await j(`/api/tasks/${x}/run`, "POST", { agent: codex });
  check("AC-121 real Codex: RUN starts", !!xr.run, JSON.stringify(xr));
  const seen = await until(async () => ["WAIT FOR HUMAN", "IN PROGRESS", "FAILED"].includes(await status(x)), 60000);
  console.log("REAL codex first:", await status(x), (await history(x)).slice(0, 700));
  if (seen && await status(x) === "WAIT FOR HUMAN") opts.tmux("send-keys", "-t", await paneOf(x), "Escape");
  await until(async () => ["DONE", "FAILED"].includes(await status(x)) || /stopped/.test(await history(x)), 90000);
  console.log("REAL codex then:", await status(x), (await history(x)).slice(0, 900));
  console.log("REAL codex screen:", opts.tmux("capture-pane", "-p", "-t", await paneOf(x)).slice(-600));
  check("AC-121 real Codex: its box is read and the prompt goes in", /Reply with the word ok/.test(opts.tmux("capture-pane", "-p", "-S", "-60", "-t", await paneOf(x))), await history(x));
}
