# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""A real model whose chapter at a Boss's seat ends (terminum-boss.md AC-325), for scripts/e2e_boss_chapters.py when
TM_TEST_REAL_BOSS=1: the user's own Claude Code login, a Sonnet model, one rotation; outside every gate. Its owner has it
compact its conversation: asked for a note it leaves one of what was said, and its next conversation knows it.
"""
from boss_real import seated
from e2e_ws import check, wait_for

SAID = "The bank answers on Friday whether refunds of the EU go in one batch. Until then nothing of refunds is started. Do nothing now."
ASKED = "What do we wait for, and until when? Answer in one line, call no tool."


def real_chapter(t, boss, billing, work):
    settled = seated(t, boss, boss.seat, work, boss.tmux)
    count = len(boss.call()["chapters"])
    boss.types(SAID)
    settled()
    boss.types("/compact")
    chapters = wait_for(lambda: boss.call()["chapters"], lambda c: len(c) > count and not boss.row()["says"], 300)
    note = chapters[1]["note"] or ""
    print(f"NOTE: {note}\n")
    check("AC-325 real model: asked for its chapter's note, it leaves one of what the owner said", "friday" in note.lower() and "refund" in note.lower() and len(note.split()) <= 300, chapters)
    check("AC-325 real model: the next chapter begins for the compaction", chapters[0]["cause"] == "its agent compacted the conversation", chapters[0])
    wait_for(lambda: billing.db("SELECT brief FROM boss_chapters ORDER BY id DESC LIMIT 1"), lambda rows: rows == [("read",)], 180)
    print(f"BRIEF: {settled()[-1200:]}\n")
    boss.types(ASKED)
    said = settled().rsplit(ASKED[:40], 1)[-1]
    print(f"BOSS: {said}\n")
    check("AC-325 real model: the next conversation knows what the one before was told", "friday" in said.lower() and "bank" in said.lower(), said)
