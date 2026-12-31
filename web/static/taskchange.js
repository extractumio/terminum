// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// AC-133. Bound each write in the task window, including the response body. A confirmation
// dialog and any preceding changes in the queue take none of this request's time.
import { alertLine, api, say, showError } from "./kanbanutil.js";
import { deadline } from "./proof.js";

const WAIT = 10000;

export async function writeField(id, body) {
  const field = Object.keys(body)[0].replaceAll("_", " ");
  const agent = Object.hasOwn(body, "agent");
  const signal = deadline(WAIT);
  // A request can still be waiting for the shared sign-in proof before fetch sees its signal.
  // Release the queue then too. An aborted write may already have reached terminumd.
  let expire;
  const expired = new Promise((_, reject) => {
    expire = () => {
      const error = new Error(`${id} ${field} save unconfirmed after ${WAIT / 1000} s. Check the task before retrying.`);
      error.unconfirmed = true;
      reject(error);
    };
  });
  signal.addEventListener("abort", expire);
  try {
    const path = `/api/tasks/${id}${agent ? "/agent" : ""}`;
    return await Promise.race([api(path, { method: agent ? "PUT" : "PATCH", body, signal }), expired]);
  } finally { signal.removeEventListener("abort", expire); }
}

/** The next request or refresh can immediately replace a toast. Keep an unconfirmed
 *  save in the open window, outside its scrolling body and across its redraws. */
export function fieldWarning(body, current) {
  const line = alertLine();
  body.before(line);
  let timer;
  function clear() { clearTimeout(timer); showError(line, ""); }
  function report(id, error) {
    if (!error.unconfirmed || !current(id)) return say(error.message);
    clearTimeout(timer);
    showError(line, error.message);
    timer = setTimeout(clear, 10000);
  }
  return { clear, report };
}
