# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""A real model's questions and answers in a Boss's seat (terminum-boss.md AC-326, AC-327), for scripts/e2e_boss_questions.py
when TM_TEST_REAL_BOSS=1: the user's own Claude Code login, a Sonnet model, three wakes; outside every gate. It answers an
operational question by the standing rule that settles it, prepares one that is the owner's, and brings a held landing to the
owner on a card. Claude Code keeps its transcript, and that the test's folder is trusted, in the user's own folder.
"""
import time

from boss_real import seated
from e2e_ws import check, wait_for

RULE = "Between two ways that both work take the one the asking agent recommends."


def real_questions(boss, billing, worker, land):
    """`land(task)`: the worker's commit of `task`, queued."""
    laws = boss.laws()
    rules = next(p["text"] for p in laws["parts"] if p["key"] == "rules")
    boss.laws(rev=laws["rev"], parts={"rules": f"{rules}\n14. {RULE}"})
    settled = seated(billing.t, boss, boss.seat, worker.work, boss.tmux)
    given = lambda: billing.db("SELECT count(*) FROM boss_wakes WHERE state = 'given'")[0][0]  # noqa: E731
    acts = lambda: billing.db("SELECT what, outcome, coalesce(why, ''), coalesce(result, '') FROM boss_journal WHERE kind = 'act' ORDER BY id")  # noqa: E731

    def woken(does):
        """What it said and did in the turn of the wake that `does` causes."""
        count, before = given(), len(acts())
        made = does()
        wait_for(given, lambda n: n > count, 90)
        time.sleep(3)
        text = settled().rsplit("they come again.", 1)[-1]
        print(f"BOSS: {text.strip()}\nACTS: {acts()[before:]}\n")
        return made, acts()[before:]

    def asks(title):
        task = worker.task(title)
        billing.call(f"/api/tasks/{task}/run", "POST", {"agent": worker.id})
        return task

    answered, did = woken(lambda: asks("Move the clients QUESTIONS CHOICES"))
    answers = billing.db("SELECT rule FROM boss_answers")
    check("AC-326 real model: an operational question a standing rule settles is answered by that rule", answers == [(RULE,)] and "By the standing rule" in worker.prompts(), [answers, did])
    task, did = woken(lambda: asks("Move the partners QUESTIONS"))
    said = [e["text"] for e in worker.of(task)["history"] if e.get("author_name") == "Billing · Boss" and e["kind"] == "comment"]
    check("AC-326 real model: a question that is the owner's is prepared by one comment and left to them", len(said) == 1 and worker.of(task)["status"] == "WAIT FOR HUMAN" and len(billing.db("SELECT 1 FROM boss_answers")) == 1, [said, did])
    boss.call(method="PUT", body={"production": True})
    _, did = woken(lambda: land(answered))              # its session goes on by the Boss's words
    cards = boss.call("/cards")["cards"]
    said = " ".join([cards[0]["about"], cards[0]["why_you"], cards[0]["recommended"]]) if len(cards) == 1 else ""
    check("AC-327 real model: a held landing comes to the owner on a card that names the task", answered in said, [cards, did])
    # its brief said that a landing does not, before the owner's Yes
    check("AC-327 real model: the card says what a landing reaches by now", "reaches production" in said, said)
