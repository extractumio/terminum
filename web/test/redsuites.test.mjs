// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// The live runner names its red board suites (AC-201): the full run's retry runs them alone, by name, only when
// every failure was in one of them.
import { test } from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const CHECK = fileURLToPath(new URL("./check.mjs", import.meta.url));
/** What liveResult prints after `body` ran with check.mjs's check and inSuite in scope. */
const said = (body) => spawnSync(process.execPath, ["--input-type=module", "-e",
  `import { check, inSuite, liveResult } from ${JSON.stringify(CHECK)}; ${body}; process.exitCode = liveResult();`], { encoding: "utf8" });

test("AC-201 the red board suites are named once each, in order", () => {
  const run = said(`inSuite("liveQueue"); check("a", false); check("b", false); inSuite("liveRaise"); check("c", true); check("d", false); inSuite("")`);
  assert.match(run.stdout, /^red suites: liveQueue liveRaise$/m);
  assert.equal(run.status, 1);
});

test("AC-201 a failure in no suite names none: the step runs again whole", () => {
  const run = said(`inSuite("liveQueue"); check("a", false); inSuite(""); check("the layout kept", false)`);
  assert.doesNotMatch(run.stdout, /red suites/);
});

test("AC-201 a run ended mid-suite names none: the suites after it never ran", () => {
  const run = said(`inSuite("liveQueue"); check("a", false); inSuite("liveDispatcher"); inSuite(""); check("ran to its end", false)`);
  assert.doesNotMatch(run.stdout, /red suites/);
});

test("AC-201 a green run names no suite", () => {
  const run = said(`inSuite("liveQueue"); check("a", true)`);
  assert.doesNotMatch(run.stdout, /red suites/);
  assert.equal(run.status, 0);
});
