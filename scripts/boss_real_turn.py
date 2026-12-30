# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""A real model in the owner's turn and in its own (terminum-boss.md AC-333), for scripts/e2e_boss_turn.py when
TM_TEST_REAL_BOSS=1: the user's own Claude Code login, a Sonnet model, one prompt and one wake; outside every gate. Asked on the page it
makes a routine itself; by a remark, in a turn of terminumd's, it puts the call on a card. Claude Code keeps its transcript,
and that the test's folder is trusted, in the user's own folder.
"""
import time

from boss_real import seated
from e2e_boss_chapters import owner
from e2e_ws import check, wait_for


def real_turn(t, boss, billing, work):
    settled = seated(t, boss, boss.seat, work, boss.tmux)
    acts = lambda: billing.db("SELECT what, outcome, coalesce(owner, ''), coalesce(result, '') FROM boss_journal WHERE kind = 'act' ORDER BY id")  # noqa: E731

    def asked(does, text):
        """What it did on the owner's words `text`, and what it said."""
        before = len(acts())
        does(text)
        time.sleep(3)
        said = settled().rsplit(text[:50], 1)[-1]
        print(f"OWNER: {text}\nBOSS: {said.strip()}\nACTS: {acts()[before:]}\n")
        return acts()[before:], said

    with owner(t, boss, billing) as types:
        def page(text):
            types(text)
            time.sleep(1)                               # as fingers do: words and Enter at once Claude Code takes for a paste
            types("\r")
        did, said = asked(page, "Add a routine on the agent Builder: every night at 3:00 run the export page's tests, 20 minutes at most.")
    made = billing.db("SELECT cron, budget_seconds FROM schedules WHERE deleted_at IS NULL")
    check("AC-333 real model: asked on the page, it adds the routine itself, with no card", made == [("0 3 * * *", 1200)] and not billing.db("SELECT 1 FROM boss_cards"), [made, did, said[-500:]])

    def remark(text):
        boss.remark(boss.act(), text)
        wait_for(lambda: billing.db("SELECT count(*) FROM boss_wakes WHERE state = 'given'")[0][0], bool, 90)
    did, said = asked(remark, "Pause this routine until I say otherwise.")
    cards = boss.call("/cards")["cards"]
    call = ((cards[0]["act"] or {}).get("call") or {}) if cards else {}
    check("AC-333 real model: in a wake's turn it puts that call on a card and changes nothing", call.get("tool") == "update_schedule" and call["arguments"].get("paused") == "yes" and billing.db("SELECT paused FROM schedules") == [(0,)], [cards, did, said[-500:]])
