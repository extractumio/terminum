#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""`make release` and `make rehearse` (spec AC-200, AC-104): from any checkout, a commit pinned and a tree of its own
detached at it (scripts/release_tree.py), then in that tree, by its own code (`make release-here`, `rehearse-here`):
leftovers cleared, the full run (scripts/check_all.py, which reuses the passes kept for that content), the Mac test
runner's checks beside it from its start (a pass kept per key too), then scripts/release.py, which builds, signs, tags
the pin and publishes. Failing tests, here or on the Mac test runner, stop a release; a problem clearing leftovers, or a runner
that could not run them, is said. The full run starts on a quiet machine, one at a time (scripts/load_gate.py,
AC-146); a release finding a rehearsal's full run in the turn waits for its end and reuses its passes. `--rehearse`
stops before anything is signed or public. Every run leaves a line in the record (scripts/gate_record.py)."""
import argparse
import os
from pathlib import Path
import re
import signal
import subprocess
import sys
import threading
import time

sys.path.insert(0, str(Path(__file__).resolve().parent))
from check_all import FRESH_H  # noqa: E402
from check_changed import tree_id  # noqa: E402
import gate_record  # noqa: E402
import gate_retry  # noqa: E402
import load_gate  # noqa: E402
import release  # noqa: E402
import release_tree  # noqa: E402
import step_keys  # noqa: E402
from worktree import primary_of, Refused  # noqa: E402

MAC_CAP_S = 7200   # a hung suite must not hold a release (a dead link: ssh's keepalive); the whole suite takes about 75 minutes
# a busy runner (another release's or a rehearsal's checks, started at the same time) is waited for as long as one run
BUSY_WAIT_S, BUSY_RETRY_S = MAC_CAP_S, 60
# ci_mac.sh's exits that are no failing test, what each says
COULD_NOT_RUN = {0: "", 2: "the runner could not run them", 3: "the runner is busy, or its lock is stale"}


def mac_checks(repo, log, started=lambda run: None, again=lambda: time.sleep(BUSY_RETRY_S) or True):
    """The checks on the Mac test runner (scripts/ci_mac.sh), their output in `log`: (failing tests, why they did not
    run); `started` gets each run's process, so the chain can end it; `again`, between tries on a busy runner, waits
    and says whether to try again."""
    if not os.environ.get("TM_MAC_RUNNER"):
        return False, "no TM_MAC_RUNNER"
    busy_until = time.monotonic() + BUSY_WAIT_S
    while True:
        with open(log, "ab") as out:
            run = subprocess.Popen(["bash", "scripts/ci_mac.sh"], cwd=repo, stdout=out, stderr=subprocess.STDOUT, start_new_session=True)
        started(run)
        try:
            status = run.wait(MAC_CAP_S)
        except subprocess.TimeoutExpired:
            os.killpg(run.pid, signal.SIGTERM)   # its ssh too
            run.wait()
            return False, f"it took over {MAC_CAP_S // 60} minutes"
        if status != 3 or time.monotonic() >= busy_until or not again():   # another run may just be ending
            return status not in COULD_NOT_RUN, COULD_NOT_RUN.get(status, "")


class MacRun:
    """The Mac test runner's checks beside the full run, from its start (another machine: this one's load is not its,
    and a red there is known as early as one here), in a thread; a pass kept per key (step_keys.py: the content but
    docs), so a fix elsewhere keeps it; a release reuses one younger than 48 hours, a rehearsal none. While the runner
    is busy it looks again for a pass on its key: another run's checks of the same content count."""
    def __init__(self, repo, ident, say, rehearsing=False):
        self.repo, self.say, self.run, self.result = repo, say, None, (False, "")
        self.direct, self.tools = None, None
        self.key = step_keys.keys(repo, [("mac", None)])["mac"]
        self.log = repo / ".checks" / f"{ident}.mac.log"
        self.thread, self.stopping = None, threading.Event()
        if not rehearsing and self.kept():
            say("release: the Mac test runner's checks passed on this content already")
            return
        self.log.parent.mkdir(exist_ok=True)
        self.log.write_bytes(b"")
        say(f"release: the Mac test runner's checks start beside the full run, their log: {self.log}")
        self.thread = threading.Thread(target=self.checks, daemon=True)
        self.thread.start()

    def kept(self):
        notes = gate_record.passed(self.repo, self.key, "mac")
        return notes is not None and gate_record.young(notes, FRESH_H)

    def checks(self):
        failed, why = mac_checks(self.repo, self.log, self.started, self.again)
        if not why:
            self.direct = "fail" if failed else "pass"
        if not failed and not why:
            gate_record.keep(self.repo, self.key, {}, "mac")
        elif why == COULD_NOT_RUN[3] and self.kept():
            failed, why = False, ""   # another run's checks of this content passed meanwhile
        self.result = (failed, why)

    def started(self, run):
        self.run = run

    def again(self):
        return not self.stopping.wait(BUSY_RETRY_S) and not self.kept()

    def wait(self):
        """(failing tests, why they did not run), once they ended; their red lines said."""
        if self.thread:
            if self.thread.is_alive():
                self.say("release: waiting for the Mac test runner's checks")
            self.thread.join()
            failed, why = self.result
            said = gate_retry.lines(self.log)
            tools = [line.split()[1] for line in said if re.fullmatch(r"mac-tools [0-9a-f]{16}", line)]
            if len(tools) == 1:
                self.tools = tools[0]
            red_lines = [line for line in said if line.startswith("FAIL")][:30]
            self.say(f"release: the Mac test runner's checks: {'red' if failed else why or 'passed'}"
                     + ("".join(f"\n  {line}" for line in red_lines or said[-15:]) if failed or why else ""))
        return self.result

    def stop(self):
        """Ends a run still going (the chain stopped, or ended before them): no next try, its process group, its ssh too."""
        self.stopping.set()
        if self.thread and self.thread.is_alive():
            if self.run and self.run.poll() is None:
                os.killpg(self.run.pid, signal.SIGTERM)
            self.thread.join(30)


def chain(repo, tag, rehearsing, say=print):
    """In the pinned tree: leftovers, the Mac test runner's checks beside a quiet machine's full run, then
    scripts/release.py; both runs' results said before a red stops it."""
    by, began = ("rehearse" if rehearsing else "release"), time.monotonic()
    head, ident = release.run("git", "rev-parse", "HEAD", cwd=repo), tree_id(repo)
    entry = {"kind": by, "tag": tag, "commit": head, "content": ident}

    def ended(result, code):
        gate = (gate_record.read(repo, "gate") or [{}])[-1]
        if gate.get("content") == ident:
            entry["red"] = {k: s.get("cause", "failed") for k, s in gate.get("steps", {}).items() if s.get("result") != "pass"}
        entry.update(result=result, seconds=round(time.monotonic() - began))
        gate_record.append(repo, entry)
        return code

    subprocess.run([sys.executable, "scripts/leftovers.py", "--end"], cwd=repo)
    mac = MacRun(repo, ident, say, rehearsing)

    def stopped(signum, frame):   # the Mac's run ends with the chain; the rest as the signal would have it
        mac.stop()
        signal.signal(signum, signal.SIG_DFL)
        os.kill(os.getpid(), signum)
    signals = {s: signal.signal(s, stopped) for s in (signal.SIGTERM, signal.SIGHUP)}
    try:
        # its turn, a quiet machine, the passes it can reuse: the full run's own (AC-146, AC-201)
        status = subprocess.run([sys.executable, "scripts/check_all.py", "--by", by], cwd=repo).returncode
        if status == load_gate.BUSY:
            mac.stop()
            entry["mac"] = "stopped: the build server was busy"
            say(f"release: the build server is not available for a release: {load_gate.MINUTES}: nothing is public", file=sys.stderr)
            return ended("busy", 1)
        if status:
            say("release: failing tests here: the Mac test runner's checks run to their end, then it stops", file=sys.stderr)
        failed, why = mac.wait()
    finally:
        mac.stop()
        for s, handler in signals.items():
            signal.signal(s, handler)
    entry["mac"] = "red" if failed else why or "pass"
    if rehearsing and mac.direct:
        entry["blocking_check"] = mac.direct
        if mac.direct == "fail":
            entry["failed_cases"] = gate_record.failure_cases(gate_record.log_lines(mac.log))
        if mac.tools and tree_id(repo) == ident == gate_record.content_of(repo, head):
            entry["workloads"] = {"release": step_keys.mac_workload(repo, mac.tools)}
    if status or failed:
        red_in = [(where, what) for where, what, red_here in (("here", "the full run", status),
                                                               ("on the Mac test runner", "the Mac test runner", failed)) if red_here]
        say(f"release: failing tests {' and '.join(w for w, _ in red_in)} stop it: nothing is public", file=sys.stderr)
        return ended("red: " + " and ".join(w for _, w in red_in), 1)
    retried = (gate_record.passed(repo, ident) or {}).get("retried", [])
    entry["retried"] = retried
    said = f"the Mac test runner's checks did not run: {why}" if why else ""
    try:
        release.main(tag, head, said, rehearsing, retried)
    except SystemExit as stop:
        ended(f"stopped: {stop.code}", 1)
        raise
    finally:
        if said:
            say(f"release: {said}")
    return ended("rehearsed" if rehearsing else "published", 0)


def say(*words, file=sys.stdout):
    print(*words, file=file, flush=True)


def here(tag, rehearsing):
    """make release-here / rehearse-here: the chain in the pinned tree, by its own code."""
    repo = Path(__file__).resolve().parent.parent
    if primary_of(repo) == repo:   # its build replaces ui/dist and dist/package under other sessions
        sys.exit("release: the chain runs in its pinned tree: make release (or make rehearse) pins one")
    release.check_settings(rehearsing)   # before the long run: none of these is any test's fault
    release.check_source(tag)
    if not rehearsing:
        release.release_notes(tag)
    return chain(repo, tag, rehearsing, say)


def main(argv):
    parser = argparse.ArgumentParser(prog="release_turn.py")
    parser.add_argument("--rehearse", action="store_true")
    parser.add_argument("--here", action="store_true")
    parser.add_argument("--pin")
    parser.add_argument("tag")
    args = parser.parse_args(argv)
    if not re.fullmatch(r"v[0-9]+\.[0-9]+\.[0-9]+", args.tag):
        sys.exit("usage: release_turn.py [--rehearse] [--pin <commit>] vX.Y.Z")
    if args.here:
        return here(args.tag, args.rehearse)
    name = "rehearse" if args.rehearse else "release"
    try:
        primary = primary_of(Path(__file__).resolve().parent)
        wanted = args.pin or (f"refs/tags/{args.tag}" if release.tag_exists(args.tag) else None)   # released where it stands
        commit = release_tree.pin(primary, wanted, args.rehearse, say)
        with release_tree.Held(primary, name) as held:
            if not held.take():
                raise Refused(f"another {name} runs in .worktrees/{name}: {held.holder()}")
            held.hold_as(f"{name} {args.tag} at {commit[:9]}, pid {os.getpid()}")
            tree = release_tree.take(primary, name, commit)
            say(f"release: in {tree}, detached at {commit[:9]}")
            return subprocess.run(["make", "--no-print-directory", f"{name}-here", f"TAG={args.tag}"], cwd=tree).returncode
    except Refused as refused:
        sys.exit(f"release: {refused}")


if __name__ == "__main__":
    sys.stdout.reconfigure(line_buffering=True)   # make's log is often a file: a gate's wait is seen while it waits
    sys.exit(main(sys.argv[1:]))
