# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""A real model that looks at its project from a Boss's seat (terminum-boss.md AC-324), for scripts/e2e_boss_look.py when
TM_TEST_REAL_BOSS=1: the user's own Claude Code login, a Sonnet model, two looks; outside every gate. A digest with no
exception it answers "on plan" and calls no tool; one with a note past its time it does not. Claude Code keeps its
transcript, and that the test's folder is trusted, in the user's own folder.
"""
from datetime import datetime, timedelta
import os
from pathlib import Path

from boss_real import seated
from e2e_ws import check, wait_for

ASKED = "Keep a note for yourself, due {0}: tell me which refunds of the EU wait. Do nothing else now."


def real_looks(t, boss, billing, work):
    # terminumd reads transcripts only in the folders its pool names; this agent names the user's own, and nothing starts it
    folder = os.environ.get("CLAUDE_CONFIG_DIR") or Path(os.environ["HOME"], ".claude")
    billing.call("/api/task-agents", "POST", {"project": billing.id, "name": "Its folder", "kind": "claude", "command": f"CLAUDE_CONFIG_DIR={folder} claude --model sonnet", "at_once": 1})
    settled = seated(t, boss, boss.seat, work, boss.tmux)
    acts = lambda look: billing.db("SELECT what, outcome, coalesce(why, ''), coalesce(result, '') FROM boss_journal WHERE kind = 'act' AND at >= ? ORDER BY id", look["at"])  # noqa: E731
    looks = lambda: [r for r in boss.looks() if r["outcome"] != "running"]  # noqa: E731

    one = wait_for(looks, bool, 180)[0]
    print(f"LOOK: {one}\n")
    check('AC-324 real model: a quiet look is answered "on plan", with no tool called', one["result"] == "on plan" and not acts(one), [one, acts(one)])
    check("AC-324 real model: its tokens are kept, most of them read from the cache", one["tokens"] and one["tokens"]["output"] > 0 and one["tokens"]["cache_read"] > one["tokens"]["input"], one)
    due = datetime.now().replace(second=0) + timedelta(minutes=2)
    boss.types(ASKED.format(f"{due:%H:%M}"))
    settled()
    kept = wait_for(lambda: billing.db("SELECT due FROM boss_notes"), bool, 60)
    late = lambda: [r for r in looks() if r["at"] >= kept[0][0]]  # noqa: E731
    other = wait_for(late, bool, 300)[0]
    print(f"LOOK: {other}\nACTS: {acts(other)}\n")
    check("AC-324 real model: a digest with a note past its time is no look on plan", other["result"] != "on plan" and "refund" in other["result"].lower(), other)
