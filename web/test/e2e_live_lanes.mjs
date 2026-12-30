// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// AC-201. Separate servers, sockets and browser contexts. Keep the two slowest suites apart.
import { spawn } from "node:child_process";
import { createInterface } from "node:readline";
import { pathToFileURL } from "node:url";
import { liveSocket, ownTmp } from "./testrun.mjs";
import { BY_NAME } from "./e2e_liveboards.mjs";

export function lanes(names) {
  const first = new Set(["liveNotes", "liveBoard", "liveBoardEdge0", "liveBoardSessions",
    "liveBoardAgents", "liveBoardBusy", "liveBoardTasks", "liveSchedules", "livePrerequisite", "liveMain",
    "liveIconKeys", "liveWaitingRun", "liveCi"]);
  return [names.filter((n) => first.has(n)), names.filter((n) => !first.has(n))];
}

export function verdict(parts) {
  let count = 0, failed = 0;
  const red = [];
  for (const { names, seen, code, summary, failures } of parts) {
    const match = /^(?:PASS \((\d+) checks\)|FAIL \((\d+) of (\d+)\))$/.exec(summary);
    if (!match || !names.length || !Number(match[1] ?? match[3]) ||
        seen.length !== names.length || names.some((n, i) => n !== seen[i]) ||
        code !== (match[1] ? 0 : 1) || (code && !failures.length) ||
        failures.some((n) => !names.includes(n))) return null;
    count += Number(match[1] ?? match[3]);
    failed += Number(match[2] ?? 0);
    red.push(...failures);
  }
  return { count, failed, red };
}

// A killed runner cannot run its finally. Its daemon belongs to our
// process group, but tmux starts a session of its own.
async function endLane(pid) {
  if (!pid) return;
  try { process.kill(-pid, "SIGKILL"); }
  catch (e) { if (e.code !== "ESRCH") console.error(e.message); }
  const tmux = spawn("tmux", ["-L", liveSocket(pid), "kill-server"],
    { timeout: 5000, killSignal: "SIGKILL", stdio: ["ignore", "ignore", "inherit"] });
  tmux.on("error", (e) => console.error(e.message));
  await new Promise((resolve) => tmux.on("close", resolve));
  if (tmux.signalCode) console.error("tmux cleanup ended on " + tmux.signalCode);
}

async function main([browser, mode, ...retry]) {
  // Under check_step the guard must see everything a lane leaves behind.
  if (!process.env.TM_TEST_CHILDREN_FILE) process.env.TMPDIR = process.env.TMUX_TMPDIR = ownTmp("tml-");
  const children = new Set();
  let stopped = false;
  const stop = () => {
    stopped = true;
    for (const child of children) child.kill("SIGTERM");
  };
  for (const sig of ["SIGTERM", "SIGINT", "SIGHUP"]) process.once(sig, stop);
  function run(names) {
    return new Promise((resolve) => {
      const child = spawn(process.execPath, ["web/test/e2e_live.mjs", browser, mode, ...names],
        { detached: true, stdio: ["ignore", "pipe", "inherit"] });
      children.add(child);
      const part = { names, seen: [], failures: [] };
      createInterface({ input: child.stdout }).on("line", (line) => {
        const name = /^Board suite (\w+) took /.exec(line)?.[1];
        if (name) part.seen.push(name);
        if (line.startsWith("red suites: ")) part.failures = line.slice(12).split(" ");
        else if (/^(FAIL|PASS) \(\d+/.test(line)) part.summary = line;
        else console.log(line);
      });
      child.on("error", (e) => { console.error(e.message); stopped = true; });
      child.on("close", async (code, signal) => {
        children.delete(child);
        if (!part.summary) {
          console.error(`Board lane ${names[0]} ended without summary (${signal ?? "exit " + code}), last complete suite: ${part.seen.at(-1) ?? "none"}`);
          await endLane(child.pid);
        }
        resolve({ ...part, code });
      });
    });
  }
  const sets = retry.length ? [retry] : lanes(Object.keys(BY_NAME));
  const parts = await Promise.all(sets.map(run));
  const result = !stopped && verdict(parts);
  if (!result) {
    console.error("FAIL incomplete or unattributed board run. Recheck the whole step.");
    return 1;
  }
  const { count, failed, red } = result;
  if (failed) console.log("red suites: " + red.join(" "));
  console.log(failed ? "FAIL (" + failed + " of " + count + ")" : "PASS (" + count + " checks)");
  return failed ? 1 : 0;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href)
  process.exitCode = await main(process.argv.slice(2));
