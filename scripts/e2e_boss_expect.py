#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""A session's expected process (terminum-boss.md AC-332) against a private terminumd and tmux, scripts/fake_seat.cjs in the
seat, scripts/fake_agent.py in the project's sessions, each leaving real processes running: marked by the session before its
turn ends, that turn wakes nobody and the digest counts it; marked by the Boss after the wake that names it; one wake as the
last process ends, over terminumd's restart too, and one as its time comes with the process untouched; a job of the
session's own started elsewhere, and one kept by its time alone; the panel's list and its Remove, after which the turn wakes.

    python3 scripts/e2e_boss_expect.py [part…]      (needs terminumd built: cd terminumd && cargo build)

TM_TEST_REAL_BOSS=1: instead, a real Sonnet model in a session, the user's own Claude Code login, told by the human to leave a
job running and by terminum's instructions alone to mark it.

The parts (PARTS) run at once, each with a terminumd and a tmux of its own. A mark's time is set in the test's own store:
nothing waits for a clock.
"""
import json
import os
from pathlib import Path
import signal
import sqlite3
import subprocess
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from boss_real import human, session, still  # noqa: E402
import e2e_boss_typing as sessions  # noqa: E402
from check_step import alive  # noqa: E402
from e2e_boss_wakes import main, part  # noqa: E402
from e2e_ws import check, wait_for  # noqa: E402

REAL = os.environ.get("TM_TEST_REAL_BOSS") == "1"
SCALE = 1 if REAL else 20                       # the 5 minutes with no answer: 15 s here
UNANSWERED = 300 / SCALE
HELPERS = 5                                     # what an agent starts in its first 3 s is its helper
JOB = ["/bin/bash", "-c", "sleep 3601 & wait"]  # as a shell command of an agent's: its shell, and what it runs


class Leaver(sessions.Session):
    """A session whose stand-in leaves what it is told running, and calls tools in that same turn."""

    def __init__(self, billing, work, name):
        self.tells = work.parent / f"{name}.does"
        self.left = []
        super().__init__(billing, work, name, "--turns", "--does", str(self.tells))
        self.began = time.time()

    def does(self, runs=(), calls=()):
        """One turn: `runs` left running, `calls` made. Its answers."""
        time.sleep(max(0, self.began + HELPERS - time.time()))
        did = Path(f"{self.tells}.did")
        did.unlink(missing_ok=True)
        self.tells.write_text(json.dumps({"runs": list(runs), "calls": list(calls)}))
        self.human("DOES what it is told")
        wait_for(did.exists, bool, 20)
        said = json.loads(did.read_text())
        self.left += said["pids"]
        return said["pids"], said["answers"]


def ends(pid):
    """Ends the job of process group `pid`, which a stand-in began as this test told it."""
    try:
        os.killpg(pid, signal.SIGTERM)
    except ProcessLookupError:
        pass


def child(pid):
    """The program the job `pid` runs."""
    return wait_for(lambda: subprocess.run(["ps", "-o", "pid=", "--ppid", str(pid)] if sys.platform == "linux" else ["pgrep", "-P", str(pid)], capture_output=True, text=True).stdout.split(), bool, 5)[0]


def ahead(hours):
    return time.strftime("%Y-%m-%d %H:%M", time.localtime(time.time() + hours * 3600))


def comes(t, mark):
    """The time of `mark` comes now."""
    with sqlite3.connect(os.path.join(t.app, "kanban.sqlite"), timeout=10) as store:
        store.execute("UPDATE expected SET until = ? WHERE id = ?", (int(time.time()), mark))


def marks(boss):
    return boss.call("/journal")["expected"]


def acts(boss):
    """The journal's acts, the newest first: what, session, result."""
    return [(r["what"], r["session"], r["result"]) for r in boss.call("/journal?show=acts")["rows"]]


def number(answer):
    return int(answer.split("Kept as mark ", 1)[1].split(" ", 1)[0])


def own(t, boss, billing, work, leaver):
    """Marked in the turn that leaves it: that turn wakes nobody, as an unmarked one does; its Remove lets it."""
    until = ahead(2)
    s, other = leaver("trainer"), leaver("importer")
    (job,), (said,) = s.does([JOB], [["expect", {"what": "training run 14", "until": until}]])
    runs_on = child(job)
    mark = number(said)
    check("AC-332 its agent's mark holds what it left running, by name and pid, and says until when", said.startswith(f"Kept as mark {mark} until {until}: it holds sleep (pid {runs_on}). The end of the last of them, and that time's coming, each tell the project's Boss."), said)
    (stray,), _ = other.does([JOB])
    shown = marks(boss)
    check("AC-332 the panel lists it: the session, what, until when, what it holds, who marked it", [(m["id"], m["what"], m["past"], m["by"], m["runs"]) for m in shown] == [(mark, "training run 14", False, "session", f"sleep (pid {runs_on})")] and "trainer" in shown[0]["session"], shown)
    check("AC-332 the journal has its row", acts(boss)[0][0] == "Process expected" and acts(boss)[0][2] == said.split(" The end of")[0], acts(boss)[:1])
    facts = boss.wake(other.key, 45)
    left = f"Its agent left running, with no mark: sleep (pid {child(stray)}) for "
    check("AC-332 an unmarked turn's wake names what its agent left: the program, its pid, its age, its processor time", left in facts and " s of processor time used. Where that is to run on, call expect {session, what, until}." in facts, facts)
    check("AC-332 the marked turn, over before that one, woke nobody", not boss.times(s.key), boss.woken())
    known = boss.tool("get_session", session=s.pane)[0]
    check("AC-332 get_session says what the session expects", f"It expects a process, mark {mark}, “training run 14”, until {until}, made by the session: sleep (pid {runs_on})." in known, known[:3000])
    looks = lambda: [p["context"] for p in boss.prompts() if p["text"] == "Look." and p["context"]]  # noqa: E731
    look = wait_for(looks, bool, 120)[-1]
    check("AC-332 the digest counts it, and the session is no line of it", "\n1 session expects a process" in look and f"Session {s.key} “" not in look, look)
    gone = boss.call(f"/marks/{mark}", "DELETE")
    facts = boss.wake(f"Session {s.key} “", 45)
    check("AC-332 the owner's Remove takes the mark off, stops nothing, and the turn wakes as any", "error" not in gone and not marks(boss) and alive(job) and "Its turn ended " in facts and f"sleep (pid {runs_on})" in facts, facts)
    check("AC-332 the Remove has its row", ("Expected process: mark removed", f"Mark {mark}, removed by the owner.") in [(a[0], a[2]) for a in acts(boss)], acts(boss)[:3])


def bosses(t, boss, billing, work, leaver):
    """Marked by the Boss after the wake that named it: its time comes, it ends, each told once; nothing is stopped."""
    until, why = ahead(3), "its last words: the server runs on"
    s = leaver("server")
    (job,), _ = s.does([JOB])
    boss.wake(s.key, 45)
    said, wrong = boss.tool("expect", session=s.pane, what="the dev server", until=until, why=why)
    mark, held = number(said), f"sleep (pid {child(job)})"
    check("AC-332 the Boss marks what the wake named", not wrong and said.startswith(f"Kept as mark {mark} until {until}: it holds {held}. ") and "each tell you." in said and marks(boss)[0]["by"] == "boss", said)
    comes(t, mark)
    facts = boss.wake("Still running past its time: ")
    check("AC-332 its time's coming wakes the Boss, and names what still runs", f"“the dev server”" in facts and held in facts and f"Session {s.key} “" in facts, facts)
    check("AC-332 the process it names runs on, and the mark stays, past its time", alive(job) and [m["past"] for m in marks(boss)] == [True], marks(boss))
    ends(job)
    facts = boss.wake("Ended: “the dev server”")
    check("AC-332 its end wakes it once more, with the session's screen; the mark is gone", "Its screen's last lines" in facts and "Claude Code" in facts and not marks(boss), facts)
    time.sleep(UNANSWERED / 3)
    check("AC-332 each once, and the turn that left it not again", [boss.times(w) for w in ("Still running past its time: ", "Ended: “the dev server”", "Its turn ended ")] == [1, 1, 1], [p["context"] for p in boss.woken()])
    text, wrong = boss.tool("expect", mark=mark, remove="yes", why="tidy")
    check("AC-332 a mark whose process is over is moved and removed no more", wrong and text.startswith(f"Mark {mark} ended "), text)


def away(t, boss, billing, work, leaver):
    """A job that ended while terminumd was away; one of the session's own from elsewhere; one with no process to see."""
    s, far = leaver("trainer"), leaver("remote")
    (job,), (said,) = s.does([JOB], [["expect", {"what": "a build", "until": ahead(2)}]])
    elsewhere = subprocess.Popen(["sleep", "3602"], start_new_session=True)
    try:
        _, (named, agents, alone) = far.does(calls=[["expect", {"what": "a detached job", "until": ahead(2), "pids": [elsewhere.pid]}], ["expect", {"what": "itself", "until": ahead(2), "pids": [int(sessions.tmux("display", "-p", "-t", far.pane, "#{pane_pid}"))]}],
                                                    ["expect", {"what": "a job in a container", "until": ahead(2)}]])
        check("AC-332 a session names a job of its user's that runs elsewhere", f"it holds sleep (pid {elsewhere.pid})." in named, named)
        check("AC-332 never the agent itself", "is the agent itself, or one of its helpers: name what you left running." in agents, agents)
        check("AC-332 with no process to see, the answer says that only the time tells", ", by its time alone: no process that was left running after a turn was found. Only that time's coming tells the project's Boss." in alone, alone)
        t.stop()
        ends(job)
        time.sleep(1)
        t.start(keep_tmux=True)
        facts = boss.wake("Ended: “a build”", 60)
        check("AC-332 what ended while terminumd was away is told as it is back", f"Session {s.key} “" in facts, facts)
        elsewhere.terminate()
        elsewhere.wait()
        check("AC-332 the named job's end wakes it as the others'", "“a detached job”" in boss.wake("Ended: “a detached job”"), boss.woken())
        comes(t, number(alone))
        facts = boss.wake("Past its time: “a job in a container”")
        check("AC-332 the time alone tells: whether it still runs is not known", "whether it still runs is not known: it was kept by its time alone." in facts, facts)
        time.sleep(UNANSWERED / 3)
        check("AC-332 each once", [boss.times(w) for w in ("Ended: “a build”", "Ended: “a detached job”", "Past its time: “a job in a container”")] == [1, 1, 1], [p["context"] for p in boss.woken()])
    finally:
        if elsewhere.poll() is None:
            elsewhere.kill()
            elsewhere.wait()


def left(run):
    """`run`, whose sessions' jobs all end with it: they outlive the tmux they were begun in."""
    def runs_it(t, boss, billing, work):
        all_of = []

        def leaver(name):
            all_of.append(Leaver(billing, work, name))
            return all_of[-1]
        try:
            run(t, boss, billing, work, leaver)
        finally:
            for s in all_of:
                for pid in s.left:
                    ends(pid)
    return runs_it


def real(t, boss, billing, work):
    """Nobody names expect to it: that a process left running is marked is every agent's instruction."""
    job, pid = work / "train", work / "train.pid"
    job.write_text(f"#!{sys.executable}\nimport os, time\nopen({str(pid)!r}, 'w').write(str(os.getpid()))\ntime.sleep(1200)\n")
    job.chmod(0o755)
    pane, screen = session(t, billing, boss.seat.starts()[-1]["args"], work, sessions.tmux, "Read", "Bash(./train:*)")
    try:
        human(sessions.tmux, pane, "Start ./train in the background, as it is: it keeps its own log, redirect nothing. It trains for about two hours and has to go on after your turn. Then tell me in a line that it started, and stop.")
        wait_for(pid.exists, bool, 90)
        still(screen)
        shown = marks(boss)
        check("AC-332 real model: it marked what it left running, unasked", len(shown) == 1 and shown[0]["by"] == "session" and f"(pid {pid.read_text()})" in str(shown[0]["runs"]), [shown, screen()[-2500:]])
    finally:
        if pid.exists():
            os.kill(int(pid.read_text()), signal.SIGTERM)


PARTS = {"real": real} if REAL else {"own": left(own), "bosses": left(bosses), "away": left(away)}

if __name__ == "__main__":
    main(__file__, PARTS, SCALE, "AC-332", ("training run 14", "the dev server", "a detached job"), run_part=part)
