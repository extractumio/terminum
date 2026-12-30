#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""The Boss's chapters (terminum-boss.md AC-325) against a private terminumd and tmux, its clock 60 times as fast: ten
minutes are 10 s here. scripts/fake_seat.cjs in the seat, which writes down how large its conversation is: grown by 40,000
tokens it is asked for a note as its look is due, cleared, and given its brief with the note and what is open; the owner's
keys before `/clear` call that off, those after it wait for the brief, though their page closed; a terminumd that restarts
in between says so in the seat's row; no new conversation of `/clear`: the agent is started again; the owner talking on, the
row says that the conversation is long, until the agent compacts it. Then Claude Code itself in the seat, on a stand-in for
its model.

    python3 scripts/e2e_boss_chapters.py [part…]      (needs terminumd built: cd terminumd && cargo build)

The parts (PARTS) run at once, each with a terminumd and a tmux of its own.

TM_TEST_NO_CLAUDE=1, or no claude on the PATH: Claude Code's own part is skipped, and said. TM_TEST_REAL_BOSS=1: instead,
a real Sonnet model in the seat, one rotation (scripts/boss_real_chapters.py).
"""
from contextlib import contextmanager
import json
import os
import re
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import e2e_boss_typing as sessions  # noqa: E402
from boss_real_chapters import real_chapter  # noqa: E402
from e2e_boss_brief import claude_for, Mind, no_claude, record  # noqa: E402
from e2e_boss_look import ACTIVE, LATE, planned, SCALE  # noqa: E402
from e2e_boss_wakes import main, REAL  # noqa: E402
from e2e_ws import check, wait_for  # noqa: E402

QUIET = 600 / SCALE
BACK = 30 / 4                                   # the agent's own waits run four times as fast at most
SOON = 2 * ACTIVE + LATE + 15                   # a look is due, and one more that something held back
tmux = sessions.tmux
ASKS = "terminum: this conversation ends after your answer, and a new one takes its place."
NOTE = "We were at the refunds; the owner knows; next the importer."
STARTING = "Starting a new chapter…"
LONG = "The Boss's conversation is long"
CUT = r"A new chapter was cut short: what you typed around \d\d:\d\d may not have reached the Boss\."
GROWN = "the conversation had grown long"
OPEN = "What is open"


def size(boss, tokens):
    """What the seat's conversation holds from its next message on."""
    (boss.seat.dir / "size").write_text(str(tokens))


def says(boss):
    return boss.row().get("says")


def asked(boss, count, seconds=SOON):
    """The `count`th time the stand-in was asked for a chapter's note."""
    return wait_for(lambda: [p for p in boss.prompts() if p["text"].startswith(ASKS)], lambda got: len(got) >= count, seconds)[count - 1]


def cleared(boss, count, seconds=SOON):
    """The conversations `/clear` came into, once they are `count`."""
    path = boss.seat.dir / "clears"
    return wait_for(lambda: path.read_text().split() if path.exists() else [], lambda got: len(got) >= count, seconds)


def briefs(boss, count, seconds=40):
    """The `count`th brief's prompt the stand-in took, and what it read."""
    return wait_for(lambda: [p for p in boss.prompts() if p["text"].startswith("Your brief is ")], lambda got: len(got) >= count, seconds)[count - 1]


def turnings(boss):
    """The journal's rows of its chapters' rotations, the newest first: why, outcome, result."""
    return [(r["why"], r["outcome"], r["result"]) for r in boss.call("/journal?show=seat")["rows"] if r["what"] == "New chapter"]


def grown(boss, billing, work):
    """A chapter that began at 52,000 tokens stands 40,000 above that; an agent at work keeps the looks 15 minutes apart."""
    planned(billing, work)
    size(boss, 52_000)
    with owner(billing.t, boss, billing) as types:
        types("How do the refunds stand?\r")
        wait_for(lambda: billing.db("SELECT start_size FROM boss_chapters"), lambda rows: rows == [(52_000,)], 15)
        size(boss, 92_000)
        types("And the importer?\r")
        wait_for(boss.prompts, lambda p: p[-1]["text"] == "And the importer?", 10)
    return time.time()


@contextmanager
def owner(t, boss, billing):
    """The owner's page, the seat shown in it: what types there. Its keys wait for terminumd's words, as a bare send-keys does
    not: a look may fall due at that very moment."""
    page, key = t.page(billing.secret), boss.row()["key"]
    try:
        page.until(lambda m: m["t"] == "layout" and key in json.dumps(m), 10)
        page.send({"t": "sub", "id": key})
        page.until(lambda m: m["t"] != "layout" and m.get("sid", m.get("id")) == key, 10)
        yield lambda text: page.send({"t": "in", "data": text})
    finally:
        page.leave()


def rotated(t, boss, billing, work):
    """At a quiet moment, as the next look is due."""
    boss.tool("note", text="Promised a summary of BILL-40.", due="18:00")
    boss.tool("ask_owner", about="BILL-40 is held.", why_you="It reaches production.", recommended="Release it.", options=["Take it out."])
    typed = grown(boss, billing, work)
    (boss.seat.dir / "slow").write_text("3000")
    first = asked(boss, 1)
    waited = time.time() - typed
    check("AC-325 40,000 tokens above its start, the next look asks for the chapter's note instead, by fixed words, ten minutes after the owner's last word",
          waited >= QUIET - 1 and boss.prompts()[-1]["text"] == first["text"] and first["context"] is None, [waited, [p["text"][:60] for p in boss.prompts()]])
    old = cleared(boss, 1, 10)
    check("AC-325 then /clear is typed into it, and the row says what goes on", old == [first["session"]] and wait_for(lambda: says(boss), lambda s: s == STARTING, 5) == STARTING, [old, first["session"], says(boss)])
    new = briefs(boss, 2)
    check("AC-325 the new conversation is given its brief by its prompt", new["text"].startswith("Your brief is brief_2.") and new["session"] != first["session"], new["text"])
    kept, open_ = record(new["read"], "The note your conversation before"), record(new["read"], OPEN)
    check("AC-325 with the note, and what is open listed by terminum itself", kept == [NOTE] and any(o.get("text") == "Promised a summary of BILL-40." and o["due"].endswith("18:00") for o in open_) and any(o.get("about") == "BILL-40 is held." for o in open_), [kept, open_])
    chapters = boss.call()["chapters"]
    check("AC-325 the one before stands under Past chapters by its number, its dates and its note", [(c["number"], c["cause"], c["note"], bool(c["ended_at"])) for c in chapters] == [(2, GROWN, None, False), (1, "turned on", NOTE, True)], chapters)
    done = wait_for(lambda: turnings(boss), lambda rows: rows[0][1] != "running", 5)
    check("AC-325 one row of the journal says why, and how it ended", done == [(GROWN, "done", "Conversation 2 goes on, the note of the one before in its brief.")], done)
    check("AC-325 the row says nothing more", wait_for(lambda: says(boss), lambda s: s == "", 10) == "", says(boss))
    past, wrong = boss.tool("get_history", session="seat", chapter="1", **{"from": "start"})
    check("AC-325 the Boss reads the old one by its number", not wrong and "How do the refunds stand?" in past and "And the importer?" in past, past[:600])
    time.sleep(2 * ACTIVE + LATE)
    check("AC-325 the new one, no larger than it began, is asked for none", len(turnings(boss)) == 1 and len(boss.seat.starts()) == 1, turnings(boss))


def keys(t, boss, billing, work):
    """The owner's keys around it: before `/clear` they come first, after it they wait."""
    grown(boss, billing, work)
    (boss.seat.dir / "thinks").touch()
    asked(boss, 1)
    with owner(t, boss, billing) as types:
        types("and")
        typed = time.time()
        off = wait_for(lambda: turnings(boss), lambda rows: rows[0][1] != "running", 10)
    check("AC-325 a key of the owner's before /clear calls it off, and the journal says so", off == [(GROWN, "refused", "Called off: the owner typed there.")], off)
    boss.seat.ask(turn="end")
    time.sleep(5)
    screen = tmux("capture-pane", "-p", "-t", boss.pane())
    check("AC-325 the conversation goes on with his words in its box", not (boss.seat.dir / "clears").exists() and "❯ and" in screen, screen)
    boss.keys("C-c")
    (boss.seat.dir / "thinks").unlink()
    (boss.seat.dir / "slow").write_text("5000")
    asked(boss, 2)
    check("AC-325 it is begun again no sooner than ten minutes later", time.time() - typed >= QUIET - 1, time.time() - typed)
    old = cleared(boss, 1, 10)
    with owner(t, boss, billing) as types:
        types("What ")
        time.sleep(0.2)
        types("of ")
        time.sleep(0.2)
    with owner(t, boss, billing) as types:          # his page connected anew
        types("BILL-40?\r")
        said = wait_for(lambda: says(boss), lambda s: s == STARTING, 5)
        held = tmux("capture-pane", "-p", "-t", boss.pane())
    check("AC-325 keys typed after /clear wait, and the row says why", said == STARTING and "What of" not in held, [said, held])
    got = wait_for(boss.prompts, lambda p: p[-1]["text"].endswith("BILL-40?"), 40)
    check("AC-325 they go in whole after the brief, in his order, though the pages that typed them are closed", got[-1]["text"] == "What of BILL-40?" and got[-2]["text"].startswith("Your brief is brief_2.") and got[-2]["read"], [p["text"][:40] for p in got])
    check("AC-325 none came into the conversation that was cleared", got[-1]["session"] == got[-2]["session"] != old[0], [old, got[-1]["session"]])
    # the agent started again: his keys wait for its brief as well
    before = len(boss.seat.starts())
    with owner(t, boss, billing) as types:
        boss.restart()
        wait_for(lambda: len(boss.seat.starts()), lambda n: n > before, 20)
        types("Still there?\r")
    got = wait_for(boss.prompts, lambda p: p[-1]["text"].endswith("there?"), 40)
    check("AC-320 AC-325 keys typed as its agent starts go in after the brief", got[-1]["text"] == "Still there?" and got[-2]["text"].startswith("Your brief is brief_3."), [p["text"][:40] for p in got])


def cut(t, boss, billing, work):
    """terminumd ends between `/clear` and the brief."""
    grown(boss, billing, work)
    (boss.seat.dir / "slow").write_text("9000")
    cleared(boss, 1)
    pane = boss.pane()
    with owner(t, boss, billing) as types:
        types("Pay it")
        time.sleep(0.5)
        t.stop()
    (boss.seat.dir / "slow").unlink()
    t.start(keep_tmux=True)
    said = wait_for(lambda: says(boss), lambda s: re.fullmatch(CUT, s or ""), 20)
    check("AC-325 a restart of terminumd between /clear and the brief: the row says that his words may be lost, and when", re.fullmatch(CUT, said or ""), said)
    wait_for(lambda: len(boss.seat.starts()), lambda n: n == 2, 30)
    new = wait_for(boss.prompts, lambda p: p[-1]["text"].startswith("Your brief is ") and p[-1]["read"], 30)[-1]
    chapters = boss.call()["chapters"]
    check("AC-325 the seat starts as after an exit, in its pane, with its note", boss.pane() == pane and chapters[0]["cause"] == "terminumd restarted as a new conversation began" and record(new["read"], "The note your conversation before") == [NOTE], chapters)
    rows = turnings(boss)
    check("AC-325 the journal says that it was cut short", rows[0][:2] == (GROWN, "partly"), rows)
    time.sleep(5)
    check("AC-325 the row says it on, until he types there again", re.fullmatch(CUT, says(boss)), says(boss))
    with owner(t, boss, billing) as types:
        types("x")
        check("AC-325 he typed: it says nothing more", wait_for(lambda: says(boss), lambda s: s == "" or s.startswith("Looks paused"), 15) is not None and not re.fullmatch(CUT, says(boss)), says(boss))


def back(t, boss, billing, work):
    """No new conversation comes of `/clear`."""
    grown(boss, billing, work)
    (boss.seat.dir / "numb").touch()
    cleared(boss, 1)
    at, pane = time.time(), boss.pane()
    with owner(t, boss, billing) as types:
        types("Pay it\r")
        wait_for(lambda: len(boss.seat.starts()), lambda n: n == 2, 60)
    check("AC-325 no session start within its time: the agent is ended and started again in the same pane", time.time() - at >= BACK - 1 and boss.seat.starts()[-1]["pane"] == pane, [time.time() - at, boss.seat.starts()[-1]["pane"], pane])
    got = wait_for(boss.prompts, lambda p: p[-1]["text"] == "Pay it", 40)
    check("AC-325 it is given its brief, the note in it, then what the owner typed", record(got[-2]["read"], "The note your conversation before") == [NOTE] and got[-2]["session"] == got[-1]["session"], [p["text"][:40] for p in got])
    chapters = boss.call()["chapters"]
    check("AC-325 its chapter says why", [c["cause"] for c in chapters] == ["no new conversation was reported within 30 seconds of /clear", "turned on"], chapters)


def long(t, boss, billing, work):
    """The owner talks on in a long one; then its agent compacts it."""
    grown(boss, billing, work)
    size(boss, 152_000)
    until = time.time() + 2 * ACTIVE + LATE
    with owner(t, boss, billing) as types:
        while time.time() < until:
            types("Go on\r")
            time.sleep(QUIET / 3)
    row = boss.row()
    check("AC-325 the owner typing on, nothing is cleared: the row says that the conversation is long, and offers Restart", not (boss.seat.dir / "clears").exists() and row["says"] == LONG and row["press"] == "restart" and not turnings(boss), [row, turnings(boss)])
    boss.seat.ask(turn="begin")
    boss.seat.ask(turn="compact")
    time.sleep(5)
    check("AC-325 its agent compacts it: nothing is typed while the turn goes on", not turnings(boss), turnings(boss))
    ended = time.time()
    boss.seat.ask(turn="end")
    cleared(boss, 1, 20)
    waited = time.time() - ended
    briefs(boss, 2)
    rows = wait_for(lambda: turnings(boss), lambda rows: rows[0][1] != "running", 10)
    check("AC-325 at that turn's end it is rotated, whoever typed last, and the journal says why", waited < QUIET + 5 and rows[0][:2] == ("its agent compacted the conversation", "done"), [waited, rows])
    with owner(t, boss, billing) as types:
        types("What is next?\r")
    wait_for(boss.prompts, lambda p: p[-1]["text"] == "What is next?", 10)
    time.sleep(1)
    boss.seat.ask(turn="compact")
    cleared(boss, 2, 20)
    briefs(boss, 3)
    rows = wait_for(lambda: turnings(boss), lambda rows: rows[0][1] != "running", 10)
    check("AC-325 compacted between two turns, as by his own /compact, it is rotated then", len(rows) == 2 and rows[0][:2] == ("its agent compacted the conversation", "done"), rows)


class Rotating(Mind):
    """The model's stand-in: asked for a chapter's note it leaves one."""
    usage = {"input_tokens": 2000, "cache_read_input_tokens": 50_000, "cache_creation_input_tokens": 0, "output_tokens": 6}

    def reply(self, said, parts, asked):
        if any(p.get("type") == "tool_result" and p.get("tool_use_id") == "toolu_note" for p in parts):
            return [{"type": "text", "text": "noted"}], "end_turn"
        if ASKS in said:
            return [{"type": "tool_use", "id": "toolu_note", "name": "mcp__terminum__execute_tool", "input": {"name": "note", "arguments": {"chapter": NOTE}}}], "tool_use"
        return super().reply(said, parts, asked)


def claude_itself(t, boss, billing, work):
    if no_claude():
        return
    planned(billing, work)
    with claude_for(t, boss.seat, work, Rotating):
        boss.restart()
        screen = lambda: tmux("capture-pane", "-p", "-t", boss.pane())  # noqa: E731
        wait_for(screen, lambda s: "Nothing is open." in s, 60)
        start = wait_for(lambda: billing.db("SELECT start_size FROM boss_chapters ORDER BY id DESC LIMIT 1"), lambda rows: rows[0][0], 20)
        check("AC-325 Claude Code's chapter is as large as its last message says", start == [(52_000,)], start)
        Rotating.usage = {**Rotating.usage, "cache_read_input_tokens": 40_000, "cache_creation_input_tokens": 50_000}
        with owner(t, boss, billing) as types:
            types("What of BILL-40?")
            wait_for(screen, lambda s: "What of BILL-40?" in s, 10)
            types("\r")
        wait_for(screen, lambda s: "It is green." in s, 20)
        given = wait_for(lambda: Mind.given, lambda g: len(g) == 2, SOON + 60)[1]
        past = record(given, "Your last exchanges with the owner")
        check("AC-325 rotated, its model is given the note and the owner's exchange before it", record(given, "The note your conversation before") == [NOTE] and [(e["owner"], e["you"]) for e in past] == [("What of BILL-40?", "It is green.")], [given[:400], past])
        chapters = wait_for(lambda: boss.call()["chapters"], lambda c: c[0]["cause"] == GROWN, 10)
        check("AC-325 as one new chapter, its agent the same", [c["cause"] for c in chapters] == [GROWN, "restarted by the owner", "turned on"] and wait_for(lambda: says(boss), lambda s: s == "", 10) == "", chapters)


PARTS = {"real": real_chapter} if REAL else {"rotated": rotated, "keys": keys, "cut": cut, "back": back, "long": long, "claude": claude_itself}


if __name__ == "__main__":
    main(__file__, PARTS, 1 if REAL else SCALE, "AC-325", (NOTE, "Promised a summary", "What of BILL-40"))
