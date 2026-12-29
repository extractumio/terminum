// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { once } from "node:events";
import os from "node:os";
import { test } from "node:test";
import { stopChild } from "./process-stop.mjs";

async function child(onTerm) {
  const process = spawn(globalThis.process.execPath, ["-e", `process.on('SIGTERM',()=>{${onTerm}});console.log('ready');setInterval(()=>{},1000)`], { stdio: ["ignore", "pipe", "pipe"] });
  await once(process.stdout, "data");
  return process;
}

test("shutdown waits for graceful exit before cleanup can continue", async () => {
  const process = await child("setTimeout(()=>process.exit(0),100)");
  try {
    const at = performance.now();
    await stopChild(process);
    assert.equal(process.exitCode, 0);
    assert.ok(performance.now() - at >= 80);
  } finally { await stopChild(process, 10); }
});

test("shutdown bounds a child ignoring SIGTERM and accepts an already signaled exit", async () => {
  const process = await child("");
  try {
    await stopChild(process, 50);
    assert.equal(process.signalCode, "SIGKILL");
    await stopChild(process, 10);
  } finally { await stopChild(process, 10); }
});

/** How a run doing `body` ended, its teardown (`teardown()` in it) saying "ended" after 100 ms. */
function run(body) {
  const helper = new URL("./process-stop.mjs", import.meta.url).href;
  const { status, stdout } = spawnSync(process.execPath, ["--input-type=module", "-e", `import { endOnAbort } from ${JSON.stringify(helper)};
    const teardown = endOnAbort(() => new Promise((r) => setTimeout(() => { console.log("ended"); r(); }, 100)));
    ${body}`], { encoding: "utf8" });
  return { status, stdout, ended: stdout.split("\n").filter((l) => l === "ended").length };
}

for (const sig of ["SIGINT", "SIGTERM", "SIGHUP"]) {
  test(`${sig} runs the teardown to its end, then exits as the signal would`, () => {
    const { status, ended } = run(`process.kill(process.pid, "${sig}"); setInterval(() => {}, 1000);`);
    assert.deepEqual([status, ended], [128 + os.constants.signals[sig], 1]);
  });
}

test("a teardown called again from finally runs once", () => {
  const { status, ended } = run("try {} finally { await teardown(); await teardown(); }");
  assert.deepEqual([status, ended], [0, 1]);
});

test("AC-102 an error nothing caught is said as a FAIL and runs the teardown to its end", () => {
  const { status, stdout, ended } = run(`throw new Error("no browser");`);
  assert.deepEqual([status, ended], [1, 1]);
  assert.match(stdout, /^FAIL .*no browser/m);
  assert.equal(run("throw null;").ended, 1);
});

test("AC-102 errors while the teardown runs neither cut it short nor let the run end as passed", () => {
  const { status, stdout, ended } = run(`Promise.reject(new Error("first")); setTimeout(() => { throw new Error("second"); }, 50);
    await teardown(); process.exit(0);`);
  assert.deepEqual([status, ended], [1, 1]);
  assert.match(stdout, /^FAIL .*first/m);
  assert.match(stdout, /^FAIL .*second/m);
});
