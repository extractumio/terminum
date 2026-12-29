// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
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

/** A run that took endOnAbort's teardown, which writes "ended" to `out` after 100 ms, then does `body`. */
function run(out, body) {
  const helper = new URL("./process-stop.mjs", import.meta.url).href;
  const code = `import fs from "node:fs"; import { endOnAbort } from ${JSON.stringify(helper)};
    const teardown = endOnAbort(() => new Promise((r) => setTimeout(() => { fs.appendFileSync(${JSON.stringify(out)}, "ended\\n"); r(); }, 100)));
    ${body}`;
  return spawn(globalThis.process.execPath, ["--input-type=module", "-e", code],
    { stdio: ["ignore", "pipe", "pipe"], env: { ...globalThis.process.env, TM_TEST_SLACK: "1" } });   // no line about a busy machine
}

/** The exit status of a run doing `body`, what it said, and what its teardown wrote; `signal` once it said something. */
async function ended(body, signal) {
  const out = path.join(fs.mkdtempSync(path.join(os.tmpdir(), "tmps-")), "out");
  const child = run(out, body);
  let said = "";
  child.stdout.on("data", (d) => { said += d; if (signal) child.kill(signal); });
  try {
    const [code] = await once(child, "close");
    return { code, said, wrote: fs.readFileSync(out, "utf8") };
  } finally { await stopChild(child, 10); fs.rmSync(path.dirname(out), { recursive: true, force: true }); }
}

for (const sig of ["SIGINT", "SIGTERM", "SIGHUP"]) {
  test(`${sig} runs the teardown to its end, then exits as the signal would`, async () => {
    const { code, wrote } = await ended(`console.log("ready"); setInterval(() => {}, 1000);`, sig);
    assert.equal(code, 128 + os.constants.signals[sig]);
    assert.equal(wrote, "ended\n");
  });
}

test("a teardown called again from finally runs once", async () => {
  const { code, wrote } = await ended("try {} finally { await teardown(); await teardown(); }");
  assert.equal(code, 0);
  assert.equal(wrote, "ended\n");
});

test("AC-102 an error nothing caught is said as a FAIL and runs the teardown to its end", async () => {
  const { code, said, wrote } = await ended(`throw new Error("no browser");`);
  assert.equal(code, 1);
  assert.match(said, /^FAIL .*no browser/m);
  assert.equal(wrote, "ended\n");
});

test("AC-102 errors while the teardown runs neither cut it short nor let the run end as passed", async () => {
  const { code, said, wrote } = await ended(`Promise.reject(new Error("first")); setTimeout(() => { throw new Error("second"); }, 50);
    await teardown(); process.exit(0);`);
  assert.equal(code, 1);
  assert.match(said, /^FAIL .*first/m);
  assert.match(said, /^FAIL .*second/m);
  assert.equal(wrote, "ended\n");
});
