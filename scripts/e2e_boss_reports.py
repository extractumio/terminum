#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""A project's Boss asks a session where it stands (terminum-boss.md AC-334) against a private terminumd and tmux,
scripts/fake_seat.cjs in the seat, scripts/fake_agent.py in the project's sessions, which keep a transcript: asked by
terminumd's words, the Boss woken at once with the last words of that turn and of those its own texts began; not asked with
a question waiting, at work, already asked, or cold; over terminumd's restart; closed by a new prompt, by its session's end
and after its 30 minutes; a worker's report neither fails nor reopens its task.

    python3 scripts/e2e_boss_reports.py [part…]      (needs terminumd built: cd terminumd && cargo build)

The parts (PARTS) run at once, each with a terminumd and a tmux of its own.
"""
import json
import os
from pathlib import Path
import re
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import e2e_boss_typing as sessions  # noqa: E402
from e2e_boss_wakes import main, part, tmux  # noqa: E402
from e2e_ws import BIN, check, wait_for  # noqa: E402

WARM, SHORT = 20, 60                            # the clocks: 30 minutes are 90 s and 30 s, a minute 3 s and 1 s
WORDS = "Report in at most 8 lines: the task, what is done, what is left, what blocks you, your next step. Do nothing else in this turn."
TYPED = f"{sessions.FIRST} {WORDS}"             # as the stand-in takes a paste, its line ends as blanks
REPORT = "Task: BILL-12, the importer.\nDone: it reads each row once.\nLeft: the docs."
SHOWN = "Its last words then, its own account:\n| Task: BILL-12, the importer.\n| Done: it reads each row once.\n| Left: the docs."
ASKED = "You asked it for a report"
WHY = "its plan has not moved for two hours"


def history(t):
    """Where Claude Code of this home keeps its transcripts."""
    folder = Path(t.env["HOME"], ".claude/projects/-billing")
    folder.mkdir(parents=True, exist_ok=True)
    return folder


def facts(boss, key):
    """What each wake said of the session `key`, the oldest first; one prompt may tell of several."""
    return [fact for p in boss.woken() for fact in re.split(r"\n\n(?=\d+\. )", p["context"] or "") if f"Session {key} “" in fact]


class Session(sessions.Session):
    """A session of the project's whose agent says what the test told it to, and keeps its transcript."""

    def __init__(self, boss, work, name):
        self.boss, self.answer = boss, work.parent / f"{name}.answer"
        self.says("I did part of it.")
        super().__init__(boss.billing, work, name, "--turns", "--history", str(history(boss.t)), "--answer", str(self.answer))

    def says(self, text, **more):
        self.answer.write_text(json.dumps({"text": text, **more}))

    def ask(self, **more):
        return self.boss.tool("ask_status", session=self.pane, why=WHY, **more)

    def hook(self, event, **fields):
        """A hook of its agent's, in its own conversation."""
        session = f"{int(tmux('display', '-p', '-t', self.pane, '#{pane_pid}')):08x}-0000-4000-8000-000000000000"
        super().hook(event, session_id=session, transcript_path=str(history(self.boss.t) / f"{session}.jsonl"), **fields)

    def refused(self, why, **more):
        """Nothing is typed, and why."""
        before = self.prompts()
        said = self.ask(**more)
        time.sleep(1)
        return said == (why.format(self.pane), True) and self.prompts() == before and sessions.FIRST not in self.screen(), said

    def wakes(self):
        """The facts of it the Boss was woken with, the oldest first."""
        return facts(self.boss, self.key)

    def woken(self, words, seconds=25):
        """The first wake about it that has `words`, and after how long it came."""
        since = time.time()
        there = wait_for(lambda: [w for w in self.wakes() if words in w], bool, seconds)
        return there[0] if there else f"none of these has {words!r}: {self.wakes()}", time.time() - since


BUSY = "Not asked: {} is at work, or a human is typing. Read it with get_history."
ASKS = "Not asked: {} waits with a question; get_session has it."
QUIET = 60 / WARM + 1


def a_report(boss, s):
    s.human("Fix the importer")
    time.sleep(QUIET)
    s.says(REPORT, late=1)
    said = s.ask()
    check("AC-334 an idle session is asked", said == (f"{s.pane} is asked for a report. You are woken once it is given, or will not be: end your turn.", False), said)
    again = s.ask()
    check("AC-334 a report asked and not given yet: the second is refused", again == ("Already asked.", True), again)
    said_of, waited = s.woken(ASKED)
    check("AC-334 terminumd's own words under its first line, once", s.prompts()[1:] == [TYPED], s.prompts())
    check("AC-334 the Boss is woken at once with the last words of that turn, said to be the session's own account; words written a moment after the hook are waited for", SHOWN in said_of and waited < 12, [waited, said_of])
    row = next(r for r in boss.call("/journal?show=acts")["rows"] if r["what"] == "ask_status" and r["outcome"] == "done")
    check("AC-334 its row of the journal has the session and the why", row["why"] == WHY and row["typed"] is None and row["session"] == "importer", row)
    known = boss.tool("get_session", session=s.pane)[0]
    check("AC-334 get_session keeps it as the last report", "Its last report to you, " in known and "| Left: the docs." in known, known)
    turns = json.loads(boss.tool("get_history", session=s.pane, **{"from": "start"})[0].split("\n", 1)[1])["turns"]
    check("AC-334 the history says whose turn it was", turns[-1]["by"] == "you, the Boss, asking for a report", turns)
    time.sleep(300 / WARM + 3)
    check("AC-334 that turn's end raises no other wake", len(s.wakes()) == 1, s.wakes())


def not_now(boss, s):
    s.says("Which API do I move them to, v1 or v2?")
    s.human("Go on")
    time.sleep(QUIET)
    ok, said = s.refused(ASKS)
    check("AC-334 its last turn ended asking: not asked, its question stays", ok, said)
    waits = boss.tool("list_sessions")[0]
    s.says("The tests run.")
    s.works("v2")
    time.sleep(QUIET)
    ok, said = s.refused(BUSY)
    check("AC-334 at work: nothing typed, nothing kept", ok and boss.call("/journal")["kept"] == [], [said, waits])
    s.ends()


def over_a_restart(t, boss, s):
    time.sleep(QUIET)
    s.says(REPORT)
    s.go.unlink()
    n = len(s.wakes())
    said = wait_for(s.ask, lambda r: not r[1], 15)
    wait_for(s.prompts, lambda p: p[-1] == TYPED, 10)
    time.sleep(1)
    t.stop()
    t.start(keep_tmux=True)
    boss.billing.ready()
    again = s.ask()
    s.ends()
    got = wait_for(s.wakes, lambda w: len(w) > n and SHOWN in w[-1], 25)
    check("AC-334 asked before terminumd's restart, given after it", not said[1] and again == ("Already asked.", True) and SHOWN in got[-1], [said, again, got[n:]])


def replies(boss, s):
    """The end of a turn that a text of the Boss's began: at once for the first three, then after the 5 minutes, and at once
    again once a human prompted there."""
    waited, missing = [], []
    for n in range(1, 6):
        if n == 5:
            s.human("Go on")
        s.says(f"Applied finding {n}.")
        time.sleep(QUIET)
        said = wait_for(lambda: boss.tool("send_to_session", session=s.pane, text=f"Apply finding {n}.", why=WHY), lambda r: r[0].startswith("Typed into"), 20)  # noqa: B023
        said_of, after = s.woken(f"| Applied finding {n}.", 45)
        waited.append(round(after, 1))
        if said_of.startswith("none of these"):
            missing.append(said_of)
        if n == 1:
            check("AC-334 a turn the Boss's text began wakes it with that turn's last words", said[0].startswith("Typed into") and "The turn that your text began ended " in said_of, [said, said_of])
    check("AC-334 three such wakes come at once, the next waits for the five minutes", not missing and max(waited[:3]) < 10 and waited[3] > 300 / WARM - 3, [waited, missing])
    check("AC-334 with a human's prompt there they come at once again", not missing and waited[4] < 10, [waited, missing])


def a_worker(boss, work):
    """A session Dispatcher started for a task."""
    billing, t, answer, took = boss.billing, boss.t, work.parent / "worker.answer", work.parent / "worker.prompts"
    answer.write_text(json.dumps({"text": "I did part of it."}))
    command = f"python3 -I {sessions.FAKE} {BIN} --kind claude --turns --history {history(t)} --answer {answer} --prompts {took}"
    agent = billing.call("/api/task-agents", "POST", {"project": billing.id, "name": "Builder", "kind": "claude", "command": command, "at_once": 1})["id"]
    task = billing.call("/api/tasks", "POST", {"title": "Old routes", "text": "Remove them.", "project": billing.id})["id"]
    billing.call(f"/api/tasks/{task}/run", "POST", {"agent": agent})
    prompts = lambda: took.read_text().splitlines() if took.exists() else []  # noqa: E731
    status = lambda: billing.call(f"/api/tasks/{task}")["status"]  # noqa: E731
    wait_for(prompts, bool, 40)
    key = wait_for(lambda: billing.db("SELECT pane_key FROM runs WHERE pane_key IS NOT NULL"), bool, 10)[0][0]
    pane = key.rsplit(":", 1)[1]
    ask = lambda: wait_for(lambda: boss.tool("ask_status", session=pane, why=WHY), lambda r: not r[1], 20)  # noqa: E731
    told = lambda words: wait_for(lambda: [f for f in facts(boss, key) if words in f], bool, 25)  # noqa: E731

    time.sleep(QUIET)
    answer.write_text(json.dumps({"text": "", "failed": "rate_limit"}))
    said = ask()
    failed = told("its turn failed: there is no report")
    time.sleep(2)
    check("AC-334 a report's turn that fails fails no task; the Boss is told", not said[1] and bool(failed) and status() == "IN PROGRESS", [said, failed, status()])
    answer.write_text(json.dumps({"text": REPORT}))
    tmux("send-keys", "-t", pane, "-l", f"{task} FINISHES")
    tmux("send-keys", "-t", pane, "Enter")
    done = wait_for(status, lambda s: s == "DONE", 15)
    time.sleep(QUIET)
    runs = lambda: billing.db("SELECT count(*) FROM runs")  # noqa: E731
    before, said = runs(), ask()
    given = told(SHOWN)
    time.sleep(2)
    check("AC-334 a finished task's session reports, and the task stays finished", done == "DONE" and not said[1] and bool(given) and status() == "DONE" and runs() == before, [done, said, given, status()])


def asked(t, boss, billing, work):
    s = Session(boss, work, "importer")
    a_report(boss, s)
    not_now(boss, s)
    over_a_restart(t, boss, s)
    a_worker(boss, work)
    replies(boss, s)


def closed(t, boss, billing, work):
    """The requests with no report, on the short clock: each session's turn is held open."""
    quiet = 60 / SHORT + 1
    cold = Session(boss, work, "cold")
    cold.says("Fixed.", reads=310_000)
    cold.human("Fix the importer")
    since = time.time()
    held = [Session(boss, work, name) for name in ("prompted", "gone", "late")]
    for s in held:
        s.human("Fix it")
    time.sleep(quiet)
    for s in held:
        s.go.unlink()
    said = [s.ask() for s in held]
    check("AC-334 each session is asked on its own", not any(wrong for _, wrong in said), said)
    asked_at = time.time()
    prompted, gone, late = held
    wait_for(prompted.prompts, lambda p: p[-1] == TYPED, 10)
    prompted.hook("UserPromptSubmit", prompt="Leave it, I decide.", prompt_id="p9")
    tmux("kill-pane", "-t", gone.pane)
    said_of = prompted.woken(ASKED, 15)[0]
    check("AC-334 a new prompt closes it, and the Boss is told which", "a new prompt came into it first: there is no report." in said_of, said_of)
    said_of = gone.woken(ASKED, 15)[0]
    check("AC-334 so does its session's end", "its conversation ended, or its session closed: there is no report." in said_of and "Session" in said_of, said_of)
    said_of = late.woken(ASKED, 45)[0]
    waited = time.time() - asked_at
    check("AC-334 and 30 minutes with no end", "30 minutes passed, and that turn has no end: the request is closed." in said_of and 1800 / SHORT - 2 < waited < 1800 / SHORT + 12, [waited, said_of])
    late.says(REPORT)
    late.ends()
    said_of = late.woken("Its turn ended ")[0]
    check("AC-334 that turn's end, once it comes, is told as any other's", "and no human has typed there since." in said_of and not any(SHOWN in w for w in late.wakes()), late.wakes())
    time.sleep(max(0, 3000 / SHORT + 2 - (time.time() - since)))
    ok, said = cold.refused("Not asked: {} is cold, and a question makes it read its 310,000 tokens again uncached. Its last words and what is new are in get_session. To ask anyway: cold: yes.")
    check("AC-334 a cold session is not asked, and what that would cost is said", ok, said)
    cold.says(REPORT)
    said = cold.ask(cold="yes")
    said_of = cold.woken(ASKED)[0]
    check("AC-334 with cold: yes it is", not said[1] and SHOWN in said_of, [said, said_of])


PARTS = {"asked": (asked, WARM), "closed": (closed, SHORT)}

if __name__ == "__main__":
    main(__file__, PARTS, run_part=lambda one: part(*one, "AC-334", ("each row once", "Applied finding", "Leave it, I decide")))
