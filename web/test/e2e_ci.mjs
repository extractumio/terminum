// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// AC-306. The same project window at both sizes, with an isolated provider.
import { check, runningIn } from "./check.mjs";
import { drawn, fakeBoard, openPage, ORIGIN, PHONE, WIDE, shot, THEME, LIGHT } from "./fake.mjs";

export async function webCi(browser, name) {
  for (const [provider, device] of [["github", WIDE], ["gitlab", PHONE]]) {
    runningIn(`${name} CI/CD ${provider}`);
    const f = await openPage(browser, { device: { ...device, reducedMotion: "reduce" }, secret: "a".repeat(64), stored: "a".repeat(64) });
    const { page } = f, gh = provider === "github";
    try {
      page.setDefaultTimeout(6000);
      await drawn(page);
      const theme = gh ? THEME : LIGHT;
      const meta = () => ({ projects: [{ id: "api", name: "API service", color: 0 }], users: [], sessions: [], agents: [], hosts: [], theme });
      await fakeBoard(page, { meta, tasks: () => [], counts: {} });
      const sha = "dc29".repeat(10), path = gh ? "org/service" : "org/web/service";
      const pr = { id: 21, title: "Handle <b>wide</b> tables", branch: "feature/tables", target: "main", sha, author: "dev" };
      const run = { id: 25, name: "Integration tests", title: "Fix wide tables on mobile", status: "running", branch: pr.branch, event: "push", sha };
      const runs = [run, { ...run, id: 24, name: "Lint", status: "failed", sha: "c".repeat(40) }];
      const actions = [];
      let repo = null, requests = [pr], refuse = true, long = false, hold, release;
      await page.route("**/api/task-projects/api/ci**", (r) => {
        const req = r.request(), reply = (json, status = 200) => r.fulfill({ json, status });
        if (req.method() === "PUT") {
          if (refuse) { refuse = false; return reply({ error: "Check repository access" }, 400); }
          if (repo && repo.path !== req.postDataJSON().previous?.path) return reply({ error: "Connection changed" }, 400);
          repo = req.postDataJSON().repo;
          return reply({});
        }
        if (req.method() === "POST") {
          if (req.postDataJSON().action === "retry") return reply({ error: "Retry refused" }, 400);
          actions.push(req.postDataJSON());
          requests = [];
          return reply({});
        }
        if (req.url().includes("/jobs/")) return reply({ jobs: [{ id: 8, name: "Browser tests", status: "running", detail: gh ? "Run WebKit" : "test" },
          { id: 9, name: "Build", status: "success" }, ...Array.from({ length: long ? 40 : 0 }, (_, i) => ({ id: i + 10, name: "Suite " + i, status: "queued" }))] });
        if (hold) { hold(); hold = null; return new Promise((resolve) => { release = () => resolve(reply({ repo, runs, requests, errors: [] })); }); }
        return reply({ repo, runs, requests, errors: [] });
      });
      await page.goto(ORIGIN + "/kanban/?project=api");
      await page.waitForFunction(() => document.body.dataset.socket === "open");
      await page.click("#projectcog");
      await page.click("#projectci");
      const ci = page.locator("#cipanel"), press = (name) => ci.getByRole("button", { name, exact: true }).click();
      await ci.locator("select").evaluate((s, value) => { s.value = value; s.dispatchEvent(new Event("change")); }, provider);
      await ci.locator("input").fill(path);
      await press("Connect");
      await ci.getByText("Check repository access").waitFor();
      check("AC-306 a refusal keeps the typed path", await ci.locator("input").inputValue() === path);
      await press("Connect");
      await ci.getByText("Browser tests").waitFor();
      check("AC-306 the running job shows its step or stage", repo.provider === provider && (await ci.innerText()).includes(gh ? "Run WebKit" : "test"));
      await shot(page, `ci-${name}-${provider}`);
      const fits = () => ci.evaluate((panel) => [panel, ...panel.querySelectorAll(".cilist,.ciitem")].every((e) => e.scrollWidth <= e.clientWidth + 1)
        && [...panel.querySelectorAll("button")].every((b) => !matchMedia("(pointer: coarse)").matches || b.getBoundingClientRect().height >= 40));
      check("AC-306 runs fit the window and buttons meet the touch target", await fits());
      long = true;
      await press("Refresh");
      await ci.getByText("Suite 39").waitFor();
      await ci.locator(".cilist").evaluate((l) => { l.scrollTop = 500; });
      const jobsRead = page.waitForResponse((r) => r.url().includes("/jobs/25?"));
      await press("Refresh");
      await jobsRead;
      await ci.getByText("Suite 39").waitFor();
      check("AC-306 reading a long job list survives refresh", await ci.locator(".cilist").evaluate((l) => l.scrollTop >= 490));
      long = false;
      await press("Retry");
      await page.click("#confirmok");
      await ci.getByText("Retry refused").waitFor();
      await ci.getByRole("button", { name: "Jobs" }).last().click();
      await ci.locator("article").last().getByText("Browser tests").waitFor();
      check("AC-306 a refused action leaves job inspection working", await ci.getByText("Retry refused").isVisible());
      await press(gh ? "Pull requests · 1" : "Merge requests · 1");
      check("AC-306 literal title and only jobs of the reviewed commit", (await ci.innerText()).includes(pr.title) && !await ci.locator("b").count() && !await ci.getByText("Lint").count());
      await shot(page, `requests-${name}-${provider}`);
      await press("Merge");
      await page.waitForSelector("#confirmbox[open]");
      await page.keyboard.press("Escape");
      await page.waitForSelector("#confirmbox[open]", { state: "hidden" });
      check("AC-306 no write on Escape", !actions.length);
      await press(gh ? "Reject" : "Merge");
      check("AC-306 confirmation names the repository and revision", (await page.innerText("#confirmbox")).includes(path) && (await page.innerText("#confirmbox")).includes(sha.slice(0, 10)));
      await page.click("#confirmok");
      await ci.getByText("No open requests.").waitFor();
      check("AC-306 one decision on that head and target", actions.length === 1 && actions[0].sha === sha && actions[0].target === "main" && actions[0].action === (gh ? "reject" : "merge"));
      const held = new Promise((resolve) => { hold = resolve; });
      await press("Refresh");
      await held;
      await press("Disconnect");
      repo = { provider, path: "org/changed" };
      release();
      await ci.getByText(provider + ".com/org/changed").waitFor({ state: "attached" });
      await page.click("#confirmok");
      await ci.getByText("Connection changed").waitFor();
      check("AC-306 disconnect checks the confirmed link", repo?.path === "org/changed");
      await press("Disconnect");
      await page.click("#confirmok");
      await ci.locator("input").waitFor();
      check("AC-306 disconnect leaves setup and no page errors", !repo && !f.errors.length, String(f.errors));
    } finally { await f.close(); }
  }
}
