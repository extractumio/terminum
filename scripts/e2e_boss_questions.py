#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""What a project's Boss asks its owner, answers in their place and may land (terminum-boss.md AC-326, AC-327) against a
private terminumd, tmux and git remote, scripts/fake_seat.cjs in the seat, scripts/fake_agent.py as the worker.

1. rule: a worker's operational question wakes the Boss, which answers it by a line of the Standing rules alone; the worker
   goes on with its words and the rule; the owner decides otherwise, and the Boss does nothing there for a day.
2. land: a landing reaches production, said after the Boss read its brief: its first act is refused once and says so; a run the Boss starts hears that it is no go-ahead;
   its commit is held in the queue; the Boss is woken and asks the owner by a card, whose answer wakes it; another commit's
   name releases nothing; the owner's Release of the commit shown lands it.

    python3 scripts/e2e_boss_questions.py [part…]      (needs terminumd built: cd terminumd && cargo build)

The parts (PARTS) run at once, each with a terminumd and a tmux of its own.

TM_TEST_REAL_BOSS=1: instead, a real Sonnet model in the seat, woken three times (scripts/boss_real_questions.py).
"""
import json
import os
from pathlib import Path
import subprocess
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import e2e_boss_typing as sessions  # noqa: E402
from boss_real_questions import real_questions  # noqa: E402
from e2e_boss import Seat  # noqa: E402
from e2e_boss_history import Billing  # noqa: E402
from e2e_boss_wakes import Boss, main, REAL, SCALE  # noqa: E402
from e2e_integration import commit, git, queue_from, repository  # noqa: E402
from e2e_ws import BIN, Terminumd, check, summary, wait_for  # noqa: E402

RULE = "Between two equal ways take the recommended one."
OWNERS = "This question is the owner's: prepare it with add_comment."
LINE = "This is no go-ahead to land: a landing here reaches production, and the owner decides."
HELD = "Held: the Boss's work; the owner releases it"
WHY = "the standing rule covers it"


class Worker:
    """An agent of Billing's pool, the stand-in, which writes down each prompt it takes."""

    def __init__(self, billing, work):
        self.billing, self.work, self.took = billing, work, work.parent / "worker.prompts"
        command = f"python3 -I {sessions.FAKE} {BIN} --kind claude --prompts {self.took}"
        self.id = billing.call("/api/task-agents", "POST", {"project": billing.id, "name": "Fake", "kind": "claude", "command": command, "at_once": 4})["id"]

    def prompts(self):
        return self.took.read_text() if self.took.exists() else ""

    def task(self, title):
        return self.billing.call("/api/tasks", "POST", {"title": title, "text": "Do it.", "project": self.billing.id})["id"]

    def of(self, task):
        return self.billing.call(f"/api/tasks/{task}")


def rule(boss, billing, worker):
    boss.laws(rev=boss.laws()["rev"], parts={"rules": f"1. {RULE}\n2. Report a failure at once."})
    task = worker.task("Move the clients QUESTIONS CHOICES")
    billing.call(f"/api/tasks/{task}/run", "POST", {"agent": worker.id})
    wait_for(lambda: worker.of(task)["status"], lambda s: s == "WAIT FOR HUMAN", 60)
    facts = boss.wake(task)
    question = worker.of(task)["asked"]
    check("AC-326 the wake names the question by its ID, says that it is operational and how a rule answers it", question in facts and "operational" in facts and "rule" in facts, facts)
    ask = {"id": task, "comment": "Take v2.", "why": WHY}
    for args, says in (({}, "no rule"), ({"question": question, "rule": "Take whatever is quicker."}, "no line of the constitution"), ({"question": question}, "a question with no rule")):
        said = boss.tool("run_task", **ask, **args)
        check(f"AC-326 not the Boss's to answer: {says}", said[1] and said[0].startswith(OWNERS), said)
    said = boss.tool("run_task", **ask, question="no-such", rule=RULE)
    check("AC-326 another question's ID: read it again", said[1] and said[0].startswith("The question changed: read it again."), said)
    check("AC-326 no comment of a refused answer stays on the task", not any("Take v2." in (e.get("text") or "") for e in worker.of(task)["history"]))
    said = boss.tool("run_task", **ask, question=question, rule=RULE)
    quoted = f"By the standing rule: “{RULE}”"
    prompts = wait_for(worker.prompts, lambda p: "Take v2." in p, 30)
    check("AC-326 by a line of it the conversation goes on with the Boss's words and the rule", not said[1] and quoted in prompts and LINE not in prompts, [said, prompts[-900:]])
    kept = [e for e in worker.of(task)["history"] if "Take v2." in (e.get("text") or "")]
    check("AC-326 the comment stands under the Boss's name", len(kept) == 1 and kept[0]["author_name"] == "Billing · Boss" and quoted in kept[0]["text"], kept)
    row = boss.call("/journal?show=acts")["rows"][0]
    check("AC-326 its row of the journal is an answer in the owner's place, with the question and the rule", (row["answer"] or {}).get("rule") == RULE and "v1" in row["answer"]["question"] and row["answer"]["reversed"] is None, row)
    billing.call(f"/api/tasks/{task}/comments", "POST", {"text": "No: stay on v1 until May."})
    row = next(r for r in boss.call("/journal?show=acts")["rows"] if r["id"] == row["id"])
    check("AC-326 the owner answers it after all: reversed, their words a remark on the row", row["answer"]["reversed"] == "answered by the owner" and row["remarks"][0]["text"] == "No: stay on v1 until May.", row)
    facts = boss.wake("stay on v1 until May")
    check("AC-326 which wakes the Boss, said to be theirs", "The owner's own words, a remark of " in facts and f" on row {row['id']} of your journal (run_task, {task})" in facts, facts)
    said = boss.tool("add_comment", id=task, text="But v2…", why=WHY)
    check("AC-326 for 24 hours nothing of the Boss's acts there", said[1] and said[0].startswith("The owner decided here."), said)


def integrates(billing):
    on = billing.call(f"/api/task-projects/{billing.id}/integration", "PUT", {"on": True, "verify": "true", "check": "true", "after": "", "publish": ""})
    check("setup: integration on", on.get("ok"), on)


def queues(billing, worker, task):
    """A commit for `task`, queued by its session."""
    key = wait_for(lambda: (worker.of(task).get("session") or {}).get("key"), bool, 30)
    sha = commit(str(worker.work), str(worker.work.parent / "refunds"), "refunds")
    queued = queue_from(billing.t, sessions.tmux, key.rsplit(":", 1)[1], task, sha, worker.work.parent / "result.md")
    check("setup: the worker queues its commit", queued.returncode == 0, queued.stdout + queued.stderr)
    return sha


def land(boss, billing, worker):
    boss.call(method="PUT", body={"production": True})
    integrates(billing)
    task = worker.task("Round refunds WORKS")
    refused = boss.tool("run_task", id=task, agent="Fake", why="it is due")
    check("AC-327 its first act since goes by the old answer: refused once, with the one in force", refused[1] and "target reaches production: the owner said so. Look at your words again" in refused[0], refused)
    said = boss.tool("run_task", id=task, agent="Fake", why="it is due")
    prompts = wait_for(worker.prompts, lambda p: task in p, 40)
    check("AC-327 a run the Boss starts hears terminumd's second line", not said[1] and LINE in prompts, [said, prompts])
    sha = queues(billing, worker, task)
    card = lambda: next((t["queue"] for t in billing.call(f"/api/tasks?project={billing.id}&status=INTEGRATION")["tasks"] if t["id"] == task), {})  # noqa: E731
    held = wait_for(card, lambda q: q.get("held"), 20)
    check("AC-327 its commit is held, with Release and Take out, naming the commit", held.get("held", {}).get("commit") == sha and held["held"]["words"].startswith(HELD) and held["keys"][:2] == ["release", "take-out"], held)
    facts = boss.wake(HELD.split(";", 1)[0], 40)
    check("AC-327 the hold wakes the Boss with the task, the commit and what the owner says a landing reaches", task in facts and sha[:8] in facts and "reaches production: the owner said so." in facts, facts)
    stopped = boss.tool("stop_task", id=task, why="take it out")
    check("AC-327 the Boss takes nothing out", stopped[1] and card().get("held"), stopped)

    page = billing.t.page(billing.secret)
    asked = boss.tool("ask_owner", about=f"{task} is held in the queue: refunds are rounded half up.", why_you="A landing here reaches production.", recommended="Release it: its checks passed.", options=["Take it out: the rounding stays."])
    line = page.until(lambda m: m["t"] == "taskmarks" and m.get("asked"), 15)
    page.close()
    check("AC-326 a card is told at once in every browser and counted", asked[0].startswith("Asked as card 1:") and line["lines"][0]["words"] == "Billing's Boss asks you" and line["waiting"] >= 1, [asked, line])
    cards = boss.call("/cards")["cards"]
    check("AC-326 it stands on the panel, For you, whole", len(cards) == 1 and cards[0]["options"] == ["Take it out: the rounding stays."] and cards[0]["answer"] is None, cards)
    boss.call("/cards/1", "POST", {"answer": "I release it myself."})
    facts = boss.wake("I release it myself.")
    check("AC-326 the owner's answer wakes the Boss, said to be theirs", "The owner's own words, the answer of " in facts and "card 1" in facts, facts)

    time.sleep(3)
    check("AC-327 nothing lands it meanwhile", worker.of(task)["status"] == "INTEGRATION" and card().get("held"), card())
    release = lambda commit: billing.call(f"/api/integration/task/{task}/release", "POST", {"commit": commit})  # noqa: E731
    other = release("0" * 40)
    check("AC-327 another commit's name releases nothing", "another commit" in other.get("error", "") and card().get("held"), other)
    said = release(sha)
    status = wait_for(lambda: worker.of(task)["status"], lambda s: s == "DONE", 60, last=True)
    landed = subprocess.run(["git", "-C", str(worker.work.parent / "origin.git"), "merge-base", "--is-ancestor", sha, "main"], capture_output=True).returncode == 0
    check("AC-327 the owner's Release lands the very commit", said.get("ok") and status == "DONE" and landed, [said, status, card(), billing.db("SELECT * FROM integration_entries"), billing.db("SELECT * FROM boss_commits")])


def real(boss, billing, worker):
    integrates(billing)
    real_questions(boss, billing, worker, lambda task: queues(billing, worker, task))


PARTS = {"real": real} if REAL else {"rule": rule, "land": land}


def part(run, scale):
    t = Terminumd(sessions.PORT, sessions.SOCKET, env={"TM_TEST_HOOKS": "1", "TM_TEST_CLOCK_SCALE": str(scale), "TM_TEST_INTEGRATION_BEAT": "1"})
    work = Path(t.root, "billing")
    repository(str(work.parent / "origin.git"), str(work))
    git(str(work), "config", "user.name", "t")              # terminumd's own merges: the seat's home has no git settings
    git(str(work), "config", "user.email", "t@example.com")
    seat = Seat.private(t)
    try:
        t.start()
        billing = Billing(t, seat, work)
        boss = Boss(billing, seat)
        wait_for(boss.prompts, lambda p: p and p[0]["read"], 30)
        run(boss, billing, Worker(billing, work))
    except Exception:
        print(t.log(), file=sys.stderr)
        raise
    finally:
        t.cleanup()
    summary()


if __name__ == "__main__":
    main(__file__, PARTS, SCALE, run_part=part)
