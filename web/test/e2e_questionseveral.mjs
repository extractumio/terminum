// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// AC-230 and AC-285: a question of several, a row of keys for each; a press only picks, a line counts the picks, and
// the answer goes once each question has one, by Send choices or Continue with Recommended.
import path from "node:path";
import { check, runningIn, until } from "./check.mjs";
import { drawn, openPage, SIZES } from "./fake.mjs";

const ASK = "Why you are needed: three choices are yours.\n\nRecommended:\n1. Keep v1 a month.\n2. Ship on Friday.\n3. Tell the clients.\n\nDetails: the task moves the clients to one API.";
const DECISIONS = [
  { options: [{ id: "keep", label: "Keep v1" }, { id: "drop", label: "Drop v1" }], recommended: "keep" },
  { options: [{ id: "fri", label: "Friday" }, { id: "mon", label: "Monday" }], recommended: "fri" },
  { options: [{ id: "mail", label: "Mail them" }, { id: "no", label: "Do not" }], recommended: "mail" },
];
const task = (id) => ({
  id, uid: `u${id}`, title: "Move the clients", project: "default", severity: "P2", status: "WAIT FOR HUMAN",
  text: "Move the clients to one API.", text_rev: 1, files: [], children: [], parent: null, lists: {}, created_at: 1, updated_at: 2,
  agent: { name: "Agent", conversation: "test-conversation", color: 0 }, active_question: `q-${id}`, asked: `q-${id}`,
  history: [{ id: `q-${id}`, kind: "comment", author_kind: "agent", author_name: "Agent", at: 1, text: ASK, questions: true,
    question: { kind: "operational", decisions: DECISIONS } }],
});

export async function webQuestionSeveral(browser, name) {
  for (const [size, device] of SIZES) {
    runningIn(`${name} ${size}`);
    const f = await openPage(browser, { device });
    const { page } = f;
    const tasks = { "API-20": task("API-20"), "API-21": task("API-21") }, posts = [];
    const json = (r, data) => r.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify(data) });
    try {
      await drawn(page);
      await page.route(/\/api\/tasks\/API-2\d$/, (r) => json(r, tasks[r.request().url().split("/").pop()]));
      await page.route(/\/api\/tasks\/API-2\d\/answer$/, async (r) => {
        const body = r.request().postDataJSON();
        posts.push(body);
        return json(r, { run: true, comment: `Go ahead with options: ${body.options.map((o, i) => `${i + 1}. ${o}`).join("; ")}.` });
      });
      await page.evaluate(async () => {
        const { taskWindow } = await import("/kanbanwin.js");
        window.opened = [];
        window.taskwin = taskWindow({ getMeta: () => ({ projects: [{ id: "default", name: "Default" }], agents: [], users: [], sessions: [] }),
          runs: { open: async (list, how) => { window.opened.push(how); return true; } }, openTask() {}, newSubtask() {}, openSchedule() {} });
      });
      const open = (id) => page.evaluate((id) => window.taskwin.open(id), id);
      const key = (label) => page.getByRole("button", { name: label, exact: true });
      const press = (label) => device.hasTouch ? key(label).tap() : key(label).click();
      const tally = page.locator(".question-tally"), send = key("Send choices");
      await open("API-20");
      check("AC-230 each of the three questions has its own numbered row of keys",
        JSON.stringify(await page.locator(".question-several .question-choices").evaluateAll((rows) => rows.map((r) => r.innerText.replace(/\s+/g, " ").trim()))) ===
        JSON.stringify(["1. Keep v1 (Recommended) Drop v1", "2. Friday (Recommended) Monday", "3. Mail them (Recommended) Do not", "0 of 3 questions answered Send choices"]));
      check("AC-285 Send choices is off until each question has a pick", await send.isDisabled());
      await press("Drop v1");
      await press("Monday");
      check("AC-285 a press only picks: nothing goes, the line counts it", posts.length === 0 && await tally.innerText() === "2 of 3 questions answered"
        && await key("Drop v1 (Chosen)").getAttribute("aria-pressed") === "true" && await send.isDisabled());
      if (process.env.TM_TEST_QUESTION_SHOTS) await page.locator("#taskbox").screenshot({
        path: path.join(process.env.TM_TEST_QUESTION_SHOTS, `several-${name}-${device.viewport.width}.png`),
      });
      await press("Monday (Chosen)");
      check("AC-285 a pick pressed again is dropped", await tally.innerText() === "1 of 3 questions answered" && await key("Monday").isVisible());
      await open("API-20");
      check("AC-285 picks outlast the window's redraw", await tally.innerText() === "1 of 3 questions answered" && await key("Drop v1 (Chosen)").isVisible());
      await press("Monday");
      await press("Do not");
      check("AC-285 with each question picked Send choices is on, and still nothing went", posts.length === 0 && await send.isEnabled()
        && await tally.innerText() === "3 of 3 questions answered");
      await press("Send choices");
      const went = await until(async () => (await page.evaluate(() => window.opened.length)) === 1) && await page.evaluate(() => window.opened[0]);
      check("AC-285 Send choices answers once with a pick for each question", JSON.stringify(posts) ===
        JSON.stringify([{ choice: "option", question: "q-API-20", options: ["drop", "mon", "no"], text: "", files: [] }]), JSON.stringify(posts));
      check("AC-285 and goes on as RUN with them", went && went.words === "Go ahead with options: 1. drop; 2. mon; 3. no."
        && JSON.stringify(went.answer) === JSON.stringify({ choice: "option", question: "q-API-20", options: ["drop", "mon", "no"] }), JSON.stringify(went));
      check("AC-285 the window closes once it went", await until(async () => !await page.$eval("#taskbox", (b) => b.open)));

      await open("API-21");
      await press("Monday");
      await press("Continue with Recommended");
      await until(() => posts.length === 2);
      check("AC-285 Continue with Recommended takes the recommended option of each question not picked",
        JSON.stringify(posts[1]?.options) === JSON.stringify(["keep", "mon", "mail"]), JSON.stringify(posts[1]));

      // a choice kept while the question still waits (its answer did not go): its picks alone are on, and it goes again
      const t = tasks["API-21"];
      t.history.push({ id: "a1", kind: "comment", author_kind: "human", author_name: "You", at: 3, text: "Selected options: 1. keep; 2. mon; 3. mail.",
        choice: { question: "q-API-21", options: ["keep", "mon", "mail"], recommended: false } });
      await open("API-21");
      check("AC-230 a kept choice reads with its labels", await page.getByText("Selected options: 1. Keep v1; 2. Monday; 3. Mail them", { exact: true }).isVisible());
      check("AC-230 a kept choice's picks are the only keys on, and Send choices is on", await key("Drop v1").isDisabled()
        && await key("Monday (Chosen)").isEnabled() && await send.isEnabled());
      check("AC-230 no page errors", f.errors.length === 0, f.errors.join(" | "));
    } finally { await f.close(); }
  }
}
