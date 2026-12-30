// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
import { spawnSync } from "node:child_process";
import { EventEmitter } from "node:events";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { until } from "./check.mjs";
import { openBoardPage } from "./boardkit.mjs";
import { ownTmp } from "./testrun.mjs";
import test from "node:test";
import assert from "node:assert/strict";
import { BY_NAME } from "./e2e_liveboards.mjs";
import { lanes, verdict } from "./e2e_live_lanes.mjs";

test("AC-201: include every board suite once, including Notes, and split slow cases", () => {
  const names = Object.keys(BY_NAME);
  const split = lanes(names);
  assert.deepEqual(split.flat().sort(), names.sort());
  assert(split.flat().includes("liveNotes"));
  assert(split.every((lane) => lane.includes("liveDispatcher") !== lane.includes("liveBoardAgents")));
});

test("AC-201: retries cover failures in both lanes, an incomplete result never qualifies", () => {
  const part = (name) => ({ names: [name], seen: [name], summary: "FAIL (1 of 5)", code: 1, failures: [name] });
  const a = part("a"), b = part("b");
  assert.deepEqual(verdict([a,b]), { count: 10, failed: 2, red: ["a","b"] });
  for (const bad of [{ seen: [] }, { code: null }, { summary: "FAIL (0 checks ran)" }, { failures: [] }])
    assert.equal(verdict([a, { ...b, ...bad }]), null);
  const green = { ...a, code: 0, summary: "PASS (5 checks)", failures: [] };
  assert.deepEqual(verdict([green]), { count: 5, failed: 0, red: [] });
});

test("AC-201: stalled setup reports the document response per attempt and retries only a timeout", async (t) => {
  const page = new EventEmitter();
  page.mainFrame = () => page;
  const url = "http://127.0.0.1/kanban/?project=example";
  const logs = t.mock.method(console, "error", () => {});
  const timeout = Object.assign(new Error("stalled"), { name: "TimeoutError" });
  let calls = 0;
  page.goto = async () => {
    if (++calls === 1) page.emit("response", {
      request: () => ({ isNavigationRequest: () => true }), frame: () => page, status: () => 200,
    });
    throw timeout;
  };
  await assert.rejects(openBoardPage(page, url), timeout);
  assert.deepEqual(logs.mock.calls.map((c) => c.arguments[0]), [
    "Board navigation /kanban/ attempt 1 timed out (HTTP 200)",
    "Board navigation /kanban/ attempt 2 timed out (no document response)",
  ]);
  assert.equal(page.listenerCount("response"), 0);
  calls = 0;
  page.goto = async () => { if (++calls === 1) throw timeout; };
  await openBoardPage(page, url);
  assert.equal(calls, 2);
  calls = 0;
  page.goto = async () => { calls++; throw Error("closed"); };
  await assert.rejects(openBoardPage(page, url), /closed/);
  assert.equal(calls, 1);
  assert.equal(page.listenerCount("response"), 0);
});

test("AC-201: a lane without a summary identifies its exit status or signal and fails the whole step", async () => {
  const cwd = ownTmp("tbl-test-");
  fs.mkdirSync(path.join(cwd, "web/test"), { recursive: true });
  const runner = fileURLToPath(new URL("./e2e_live_lanes.mjs", import.meta.url));
  for (const [command, reason] of [['process.kill(process.pid, "SIGKILL")', "SIGKILL"], ["process.exit(7)", "exit 7"]]) {
    fs.writeFileSync(path.join(cwd, "web/test/e2e_live.mjs"), `
      import fs from "node:fs";
      import { execFileSync, spawn } from "node:child_process";
      import { liveSocket } from "${new URL("./testrun.mjs", import.meta.url).href}";
      const pid = execFileSync("tmux", ["-L", liveSocket(), "-f", "/dev/null", "new-session", "-d",
        "-P", "-F", "#{pid}", "sleep 300"], { encoding: "utf8" }).trim();
      fs.appendFileSync("owned", pid + " ");
      const daemon = spawn("sleep", ["300"], { stdio: "ignore" });
      fs.appendFileSync("owned", String(daemon.pid));
      ${command};
    `);
    const file = path.join(cwd, "owned");
    fs.writeFileSync(file, "");
    const owned = () => fs.readFileSync(file, "utf8").split(" ").map(Number).filter((pid) => Number.isInteger(pid) && pid > 1);
    const running = (pid) => {
      const state = spawnSync("ps", ["-p", String(pid), "-o", "stat="], { encoding: "utf8" }).stdout.trim();
      return state && !state.startsWith("Z");
    };
    try {
      const run = spawnSync(process.execPath, [runner, "webkit", "boards", "liveBoardAgents"],
        { cwd, encoding: "utf8", timeout: 10000 });
      assert.equal(run.status, 1, run.stderr);
      const servers = owned();
      assert.equal(servers.length, 2, run.stderr);
      assert.ok(await until(() => !servers.some(running), 3000), "the lane's servers ended");
      assert.ok(run.stderr.includes("ended without summary (" + reason + ")"), run.stderr);
      assert.match(run.stderr, /FAIL incomplete or unattributed board run/);
    } finally {
      for (const pid of owned()) if (running(pid)) process.kill(pid, "SIGTERM");
    }
  }
});
