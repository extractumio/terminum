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

/** A run ended by SIGINT, SIGTERM or SIGHUP, or by an error nothing caught (a browser that crashes
 *  before the run's `try`), ends what it started too: Node exits at once on each, and a test's
 *  terminumd and tmux server outlive it. Call it before the first of them starts.
 *  `teardown` runs once, from here or from the `finally` that calls the returned function; then a
 *  signal exits as it would by itself (128 + its number), a second one at once, and an error, said
 *  as a FAIL, exits 1. What else fails while the teardown runs is said and does not cut it short,
 *  and a `finally` waiting on it goes no further, so the run cannot end as passed. */
export function endOnAbort(teardown) {
  let ran = null, aborted = null;
  const once = () => (ran ??= Promise.resolve().then(teardown));
  const abort = (status) => { aborted ??= once().catch((e) => console.error(e)).finally(() => process.exit(status)); };
  for (const sig of ["SIGINT", "SIGTERM", "SIGHUP"]) {
    process.once(sig, () => {
      console.error(`${sig}: ending what this run started`);
      abort(128 + os.constants.signals[sig]);
    });
  }
  process.on("uncaughtException", (e) => { ranToItsEnd(e); abort(1); });   // a rejection no one awaits too
  return () => once().then(() => aborted);
}
