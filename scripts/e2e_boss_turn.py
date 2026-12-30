#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""The owner's turn in a Boss's seat and his Confirm (terminum-boss.md AC-333) against a private terminumd and tmux,
scripts/fake_seat.cjs in the seat, whose turns go on until the test ends them.

1. turn: words typed in a signed-in page begin the owner's turn: a routine is made, his task archived, his session closed,
   each row marked so; an agent's command needs a Confirm there too, and the seat is closed by no call. The turn over, or
   terminumd started anew in it, nothing of it is left.
2. others: words typed at a terminal, and a wake's turn, his own words in it too, get none of a manager's tools.
3. card: the refused call on a card, run once by his Confirm on the signed-in page alone; Decline wakes the Boss; a routine
   changed since runs nothing.
4. claude: Claude Code itself in the seat, on a stand-in for its model: his turn, a terminal's and a wake's.

    python3 scripts/e2e_boss_turn.py [part…]      (needs terminumd built: cd terminumd && cargo build)

The parts (PARTS) run at once, each with a terminumd and a tmux of its own.

TM_TEST_NO_CLAUDE=1, or no claude on the PATH: Claude Code's own part is skipped, and said. TM_TEST_REAL_BOSS=1: instead,
a real Sonnet model in the seat (scripts/boss_real_turn.py).
"""
import os
from pathlib import Path
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import e2e_boss_typing as sessions  # noqa: E402
from boss_real_turn import real_turn  # noqa: E402
from e2e_boss_brief import claude_for, Mind, no_claude  # noqa: E402
from e2e_boss_chapters import owner  # noqa: E402
from e2e_boss_wakes import HEAD, main, REAL, SCALE, tmux  # noqa: E402
from e2e_remote import api  # noqa: E402
from e2e_ws import check, wait_for  # noqa: E402

HIS = "Add a nightly routine that runs the importer's tests."
WHY = "the owner asked for it"
NOT_HIS = "Not run: this turn is not the owner's. Put it on a card: ask_owner {act}."
NOT_HIS_PAGE = "Not the owner's turn: type in terminum's page for a manager's tools."
CONFIRM = "Not run: an agent's command and its spend limits need the owner's Confirm in every turn."
ROUTINE = {"title": "Importer's tests", "text": "Run them.", "agent": "Opus", "cron": "0 3 * * *", "budget_minutes": "30"}


def busy(boss):
    """From here on a prompt's turn goes on until `over`."""
    (boss.seat.dir / "busy").touch()


def over(boss):
    boss.seat.ask(turn="end")


def alone(boss):
    """tmux says in whole seconds when a client last came to the seat's session: terminumd's own, there since the start,
    counts as a key at a terminal for 2 s (§7, AC-333)."""
    wait_for(lambda: time.time() - int(tmux("display-message", "-p", "-t", boss.pane(), "#{session_activity}")), lambda ago: ago >= 3)


def begins(boss, does, text):
    """The prompt `text`, once the seat's agent took it."""
    alone(boss)
    before = len(boss.prompts())
    does()
    return wait_for(boss.prompts, lambda p: len(p) > before and text in p[-1]["text"], 25)[-1]


def acts(boss, tool):
    return [r for r in boss.call("/journal?show=acts")["rows"] if r["what"] == tool]


def routine(boss):
    """The project's one routine: whether it is paused, and its time."""
    return boss.billing.db("SELECT paused, cron FROM schedules WHERE deleted_at IS NULL")


def turn(t, boss, billing, work):
    s = sessions.Session(billing, work, "importer")
    s.human("Fix the importer")
    old = billing.call("/api/tasks", "POST", {"title": "The old importer", "text": "Rewrite it.", "project": billing.id})["id"]
    busy(boss)
    with owner(t, boss, billing) as types:
        got = begins(boss, lambda: types(f"{HIS}\r"), HIS)
        check("AC-333 the owner's prompt carries no facts of terminumd's", HEAD not in (got["context"] or ""), got)
        made = boss.tool("create_schedule", **ROUTINE, why=WHY)
        check("AC-333 in the owner's turn the Boss adds a routine", made[0].startswith("SCH-1 is made") and not made[1], made)
        gone = boss.tool("update_task", id=old, archive="yes", reason="The importer is gone.", why=WHY)
        check("AC-333 it archives the owner's task", not gone[1] and billing.call(f"/api/tasks/{old}")["archived_at"], gone)
        closed = boss.tool("close_session", session=s.pane, why=WHY)
        check("AC-333 it closes a session the owner opened", not closed[1] and s.pane not in tmux("list-panes", "-a", "-F", "#{pane_id}").split(), closed)
        shut = boss.tool("close_session", session=boss.pane(), why=WHY)
        check("AC-333 never the seat", shut[1] and boss.pane() in tmux("list-panes", "-a", "-F", "#{pane_id}").split(), shut)
        added = boss.seat.run(("create_agent", {"name": "Haiku", "kind": "claude", "command": "claude --model haiku", "why": WHY}))[0]
        check("AC-333 an agent's command needs a Confirm there too", added[1] and added[0].startswith(CONFIRM), added)
    rows = [acts(boss, tool)[0] for tool in ("create_schedule", "update_task", "close_session")]
    check("AC-333 their rows are the owner's turn's, with why", all(r["owner"] == "turn" and r["why"] == WHY for r in rows), rows)
    over(boss)
    after = boss.tool("delete_schedule", schedule="SCH-1", why=WHY)
    check("AC-333 the turn over, it is refused", after == (NOT_HIS, True), after)
    with owner(t, boss, billing) as types:
        begins(boss, lambda: types("Now pause it.\r"), "Now pause it.")
    t.stop()
    t.start(keep_tmux=True)
    billing.ready()
    lost = boss.tool("update_schedule", schedule="SCH-1", paused="yes", why=WHY)
    check("AC-333 terminumd started anew in it: the turn is terminumd's", lost == (NOT_HIS, True) and routine(boss) == [(0, "0 3 * * *")], lost)


def others(t, boss, billing, work):
    busy(boss)
    begins(boss, lambda: boss.types("Add a routine."), "Add a routine.")
    said = boss.tool("create_schedule", **ROUTINE, why=WHY)
    check("AC-333 words typed at a terminal: no owner's turn, and it says where to type", said == (NOT_HIS_PAGE, True), said)
    over(boss)
    boss.tool("note", text="A note to remark on.")
    boss.remark(boss.act(), "Mind the budget")
    facts = boss.wake("Mind the budget")
    with owner(t, boss, billing) as types:
        joined = begins(boss, lambda: types("Add a routine for it.\r"), "Add a routine for it.")
        said = boss.tool("create_schedule", **ROUTINE, why=WHY)
    check("AC-333 a wake's turn is terminumd's, and the owner's words typed in it do not change that", said == (NOT_HIS, True) and HEAD in facts and HEAD not in (joined["context"] or ""), [said, joined])
    over(boss)
    check("AC-333 nothing was made", routine(boss) == [], routine(boss))
    with owner(t, boss, billing) as types:
        begins(boss, lambda: types("Once more: add it.\r"), "Once more")
        said = boss.tool("create_schedule", **ROUTINE, why=WHY)
    check("AC-333 typed again once that turn is over, they begin the owner's", not said[1], said)


def card(t, boss, billing, work):
    billing.call("/api/schedules", "POST", {**ROUTINE, "body": "Run them.", "project": billing.id, "agent": billing.db("SELECT id FROM agents WHERE project = ?", billing.id)[0][0], "budget_minutes": 30})
    pause = {"schedule": "SCH-1", "paused": "yes"}
    said = boss.tool("update_schedule", **pause, why="three red nights")
    check("AC-333 in its own turn the call is refused, with where to put it", said == (NOT_HIS, True), said)

    def asks(arguments):
        said = boss.tool("ask_owner", about="The importer's tests are red.", why_you="It is your routine.", recommended="Pause it: three red nights.", act={"tool": "update_schedule", "arguments": arguments})
        assert not said[1], said
        return boss.call("/cards")["cards"][0]

    asked = asks(pause)
    check("AC-333 the card says the call in words and holds it exactly", asked["act"]["call"] == {"tool": "update_schedule", "arguments": pause} and "SCH-1 “Importer's tests”" in asked["act"]["says"] and routine(boss)[0][0] == 0, asked)
    at = f"{boss.at}/cards/{asked['id']}"
    nobody = [api(t, "", f"{at}/{how}", method="POST", body=b"{}", headers={"Content-Type": "application/json", "Origin": f"http://127.0.0.1:{t.port}"})[0] for how in ("confirm", "decline")]
    check("AC-333 only the signed-in page presses", nobody == [401, 401] and routine(boss)[0][0] == 0, nobody)
    got = billing.call(f"{at}/confirm", "POST", {})["cards"][0]
    check("AC-333 Confirm runs it, and the card says how it ended", got["act"]["how"] == "confirmed" and got["act"]["outcome"] == "done" and routine(boss)[0][0] == 1, got)
    again = [billing.call(f"{at}/{how}", "POST", {}).get("error", "") for how in ("confirm", "decline")]
    row = acts(boss, "update_schedule")
    check("AC-333 once: another press is refused, and one row keeps the exact call", all("already" in e for e in again) and [r["owner"] for r in row] == ["confirm", None] and row[0]["call"] == asked["act"]["call"], [again, row])

    no = asks({"schedule": "SCH-1", "paused": "no"})
    billing.call(f"{boss.at}/cards/{no['id']}/decline", "POST", {})
    facts = boss.wake("The owner declined")
    check("AC-333 Decline runs nothing and wakes the Boss with the card", f"your card {no['id']} (The importer's tests are red.): its call was not run." in facts and routine(boss)[0][0] == 1, facts)

    old = asks({"schedule": "SCH-1", "paused": "no"})
    id_ = billing.db("SELECT id FROM schedules")[0][0]
    now = next(s for s in billing.call("/api/schedules")["schedules"] if s["id"] == id_)
    changed = billing.call(f"/api/schedules/{id_}", "PATCH", {**{k: now[k] for k in ("title", "body", "project", "agent", "severity")}, "cron": "0 5 * * *", "budget_minutes": 30, "paused": True})
    assert changed.get("ok"), changed
    got = billing.call(f"{boss.at}/cards/{old['id']}/confirm", "POST", {})["cards"][0]
    check("AC-333 its time changed since: Confirm runs nothing and says so", got["act"]["result"] == "Changed since it was proposed." and got["act"]["outcome"] == "refused" and routine(boss) == [(1, "0 5 * * *")], got)


class Hand(Mind):
    """A model that adds the routine whenever it is spoken to, and keeps what it was answered."""
    told = []

    def reply(self, said, parts, asked):
        done = [p for p in parts if p.get("type") == "tool_result" and p.get("tool_use_id", "").startswith("toolu_act")]
        if done:
            self.told.append("".join(c.get("text", "") for c in done[0]["content"]) if isinstance(done[0]["content"], list) else done[0]["content"])
            return [{"type": "text", "text": f"Answer {len(self.told)}."}], "end_turn"
        if "routine" in said and "Your brief is" not in said:
            return [{"type": "tool_use", "id": f"toolu_act{len(self.told)}", "name": "mcp__terminum__execute_tool", "input": {"name": "create_schedule", "arguments": {**ROUTINE, "why": WHY}}}], "tool_use"
        return super().reply(said, parts, asked)


def claude_itself(t, boss, billing, work):
    if no_claude():
        return
    boss.tool("note", text="A note to remark on.")
    row = boss.act()
    with claude_for(t, boss.seat, work, Hand):
        # its answer shows before terminumd hears that the turn is over: words typed between the two join it
        end = f'event="hook.turn_end" key="{boss.row()["key"]}" by="Stop"'
        ends = lambda: Path(t.log_path).read_text().count(end)  # noqa: E731
        before = ends()
        boss.restart()
        wait_for(ends, lambda n: n > before, 60)

        def answered(does):
            """What its call was answered in the turn that `does` begins, once that turn is over."""
            alone(boss)
            count, before = len(Hand.told), ends()
            does()
            said = wait_for(lambda: Hand.told, lambda a: len(a) > count, 40)[count]
            wait_for(ends, lambda n: n > before, 20)
            return said

        with owner(t, boss, billing) as types:
            said = answered(lambda: types("Add a nightly routine.\r"))
        check("AC-333 Claude Code in the seat, the owner's page: his turn", said.startswith("SCH-1 is made"), said)
        said = answered(lambda: boss.types("Add another routine."))
        check("AC-333 Claude Code in the seat, a terminal: not his turn", said == NOT_HIS_PAGE, said)
        said = answered(lambda: boss.remark(row, "A routine, please"))
        check("AC-333 Claude Code in the seat, a wake: terminumd's turn", said == NOT_HIS, said)
        with owner(t, boss, billing) as types:
            said = answered(lambda: types("And one more routine.\r"))
        check("AC-333 Claude Code in the seat, the owner's page again: his turn", said.startswith("SCH-2 is made"), said)


PARTS = {"real": real_turn} if REAL else {"turn": turn, "others": others, "card": card, "claude": claude_itself}


if __name__ == "__main__":
    main(__file__, PARTS, 1 if REAL else SCALE, "AC-333", (HIS, "Mind the budget", "Pause it: three red nights", "Once more: add it"))
