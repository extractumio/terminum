// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// AC-102: e2e_panel.mjs whose browser fails before its first check, run whole under the guard
// `make check` runs it under (scripts/check_step.py), which names and ends what a run left. Its tmux
// server is real; terminumd and the browser are stand-ins, so no build of either is needed.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { ownTmp } from "../../web/test/testrun.mjs";

const here = (file) => fileURLToPath(new URL(file, import.meta.url));
const tmp = ownTmp("tm-start-");
const TM_BIN = path.join(tmp, "terminumd.cjs"), PLAYWRIGHT_CORE = path.join(tmp, "browser.mjs");
fs.writeFileSync(TM_BIN, `#!${process.execPath}
const server = () => require("node:http").createServer((req, res) => res.end(JSON.stringify({ secret: "0".repeat(64) })));
server().listen(process.env.TM_PORT, "127.0.0.1");
server().listen(process.env.TM_APP_DIR + "/terminumd.sock");
`, { mode: 0o755 });
fs.writeFileSync(PLAYWRIGHT_CORE, `
const reach = (step, value) => { if (step === process.env.TM_TEST_FAILS_AT) throw new Error(step + ": Target crashed"); return value; };
const page = { on() {}, evaluate: async () => {}, goto: async (url) => reach(url.includes("/fb/") ? "first load" : "sign-in") };
const context = { newPage: async () => reach("first page", page) };
export const chromium = { launch: async () => reach("launch", { newContext: async () => context }) };
`);

for (const step of ["launch", "first page", "sign-in", "first load"]) {
  test(`AC-102 the panel suite whose browser fails at its ${step} says so and leaves nothing`, () => {
    const run = spawnSync("python3", [here("../../scripts/check_step.py"), process.execPath, here("e2e_panel.mjs")],
      { encoding: "utf8", env: { ...process.env, TM_BIN, PLAYWRIGHT_CORE, TM_TEST_FAILS_AT: step } });
    assert.match(run.stdout, new RegExp(`^FAIL .*${step}: Target crashed`, "m"), run.stderr);
    assert.doesNotMatch(run.stderr, /^LEFT /m);
    assert.equal(run.status, 1);
  });
}
