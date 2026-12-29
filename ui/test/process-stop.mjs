// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// Ending what a test started, a signal or an uncaught error ending the run too.
import os from "node:os";
import { ranToItsEnd } from "../../web/test/check.mjs";

// Stop only the child the harness owns, and wait before deleting its state or tmux.
export async function stopChild(child, grace = 5000) {
  if (child.exitCode !== null || child.signalCode !== null) return;
  let timer, forced, ended, failed;
  const exit = new Promise((resolve, reject) => {
    ended = resolve; failed = reject;
    child.once("exit", ended); child.once("error", failed);
    timer = setTimeout(() => {
      child.kill("SIGKILL");
      forced = setTimeout(() => reject(Error("The private test daemon did not exit after SIGKILL")), 2000);
    }, grace);
    child.kill("SIGTERM");
  });
  try { await exit; }
  finally {
    clearTimeout(timer); clearTimeout(forced);
    child.off("exit", ended); child.off("error", failed);
  }
}

/** Playwright's launch options that leave SIGINT, SIGTERM and SIGHUP to `endOnAbort`: its own
 *  SIGINT handler exits once the browsers close, before a teardown ends. Its exit handler still
 *  kills the browsers. */
export const NO_SIGNALS = { handleSIGINT: false, handleSIGTERM: false, handleSIGHUP: false };

/** Runs `teardown` when SIGINT, SIGTERM, SIGHUP or an error nothing caught ends the run: Node exits at
 *  once on each, and a test's terminumd and tmux server outlive it. Call it before the first starts.
 *  It runs once, from here or from the `finally` that calls the returned function, and errors meanwhile
 *  do not cut it short. Then the run exits, that `finally` going no further: 128 + a signal's number (a
 *  second signal ends it at once), 1 after an error, said as a FAIL. */
export function endOnAbort(teardown) {
  let ran = null;
  const once = () => (ran ??= Promise.resolve().then(teardown));
  const abort = (status) => { ran = once().catch((e) => console.error(e)).finally(() => process.exit(status)); };
  for (const sig of ["SIGINT", "SIGTERM", "SIGHUP"]) {
    process.once(sig, () => {
      console.error(`${sig}: ending what this run started`);
      abort(128 + os.constants.signals[sig]);
    });
  }
  process.on("uncaughtException", (e) => { ranToItsEnd(e); abort(1); });   // a rejection no one awaits too
  return () => once().then(() => ran);   // an abort meanwhile: its exit is awaited too
}
