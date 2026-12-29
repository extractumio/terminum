#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""A Boss's constitution, brief and notes (terminum-boss.md AC-320) against a private terminumd and tmux. First
scripts/fake_seat.cjs in the seat: the owner's text saved by the signed-in page alone; each conversation's first prompt,
typed once its box is empty, names its brief; the brief is the constitution, then the records; a note stands in the next
conversation's; a prompt that is not read is typed three times, then the row says so. Then Claude Code itself in the
seat, on a stand-in for its model: what its model is given of a brief longer than the client shows by default, and the
owner's exchange before a clear.

    python3 scripts/e2e_boss_brief.py      (needs terminumd built: cd terminumd && cargo build)

TM_TEST_NO_CLAUDE=1, or no claude on the PATH: Claude Code's own part is skipped, and said. TM_TEST_REAL_BOSS=1: a real
Sonnet model in the seat instead of both (scripts/boss_real.py).
"""
from functools import partial
from http.server import ThreadingHTTPServer
import json
import os
from pathlib import Path
import re
import shlex
import shutil
import sys
import threading
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from boss_real import real_model  # noqa: E402
from e2e_boss import Seat  # noqa: E402
from e2e_boss_history import Billing, Model  # noqa: E402
from e2e_ws import Terminumd, check, summary, tmux_on, wait_for  # noqa: E402
from e2e_remote import api  # noqa: E402
from testrun import free_port, own  # noqa: E402

PORT, SOCKET = free_port(), own("tm-test-bossb")
SCALE = 12                                              # a minute between two tries: 5 s here
tmux = partial(tmux_on, SOCKET)
ASKS = 'Your brief is brief_{0}. Read it whole with execute_tool("get_brief", {{"id": "brief_{0}"}}) before anything else. Then say in at most three lines what is open, and wait.'
UNREAD = "The Boss has not read its brief: press Restart"
LAWS = "1. Ask me first.\n   A password I give you myself: you never look for one in a file.\n"
END = "The last word is heliotrope."


class Seated:
    """Billing's Boss: its routes, its prompts, its pane."""

    def __init__(self, t, billing, seat):
        self.t, self.billing, self.seat, self.at = t, billing, seat, f"/api/task-projects/{billing.id}/boss"

    def row(self):
        return self.billing.call(self.at)["row"] or {}

    def pane(self):
        return self.row()["key"].rsplit(":", 1)[1]

    def laws(self, **change):
        return self.billing.call(f"{self.at}/constitution", "PUT" if change else "GET", change or None)

    def restart(self):
        self.billing.call(f"{self.at}/restart", "POST", {})

    def keys(self, *keys):
        tmux("send-keys", "-t", self.pane(), *keys)

    def types(self, text):
        self.keys("-l", text)
        self.keys("Enter")

    def prompts(self):
        path = self.seat.dir / "prompts"
        return [json.loads(line) for line in path.read_text().splitlines()] if path.exists() else []

    def prompted(self, count, seconds=30):
        """The `count`th prompt the stand-in took: its text and the brief it read."""
        return wait_for(self.prompts, lambda p: len(p) >= count, seconds)[count - 1]


def record(brief, title):
    """The rows under `title` in a brief."""
    data = brief.split(f"\n\n{title}", 1)[1].split(":\n", 1)[1].splitlines()[0]
    return [] if data == "none" else json.loads(data)


def stand_in(boss, seat):
    first = boss.prompted(1)
    check("AC-320 its first conversation's first prompt is terminumd's fixed words with its brief's ID", first["text"] == ASKS.format(1), first["text"])
    brief = first["read"]
    parts = ["You are Billing's Boss.", "# Persona and tone", "# Goals and nevers", "# What stays the owner's", f"# Standing rules\n\n{LAWS}", "# How the owner works", "Your working state", "Your journal's last day", "Your last exchanges with the owner"]
    order = [brief.find(p) for p in parts]
    check("AC-320 the brief: the constitution whole and unchanged, then the working state, the journal, the exchanges", -1 not in order and order == sorted(order), order)
    check("AC-320 the journal's last day is in it", {"Turned on", "Seat started"} <= {r["what"] for r in record(brief, "Your journal's last day")}, record(brief, "Your journal's last day"))
    time.sleep(60 / SCALE + 2.5)
    check("AC-320 read, it is asked for once", len(boss.prompts()) == 1 and boss.row()["says"] == "", [boss.prompts()[1:], boss.row()])

    said = seat.run(("note", {"text": "Promised the owner a summary of BILL-40.", "due": "18:00"}), ("note", {"text": "Wrong."}), ("note", {"remove": "2"}), ("note", {"text": "x", "remove": "1"}))
    check("AC-320 a note is kept with its due, another removed, and what is neither is refused", [e for _, e in said] == [False, False, False, True] and said[0][0].startswith("Kept as note 1, due ") and said[2][0] == "Note 2 removed.", said)
    boss.types("/clear")
    second = boss.prompted(2)
    check("AC-320 a new conversation in the seat has its own brief", second["text"] == ASKS.format(2), second["text"])
    notes = record(second["read"], "Your working state")
    check("AC-320 the note stands in it, the removed one does not", [n["text"] for n in notes] == ["Promised the owner a summary of BILL-40."] and notes[0]["due"].endswith(" 18:00"), notes)
    rows = [r for r in record(second["read"], "Your journal's last day") if r["what"] == "note"]
    check("AC-320 keeping and removing are rows of the journal, with none of a note's words", [r["outcome"] for r in rows] == ["done", "done", "done", "refused"] and "summary" not in json.dumps(rows), rows)
    old = seat.run(("get_brief", {"id": "brief_1"}))[0]
    check("AC-320 the brief of a conversation that is over is no more given", old == ("That is not this conversation's brief: yours is brief_2.", True), old)

    # words in its box as it starts: nothing is typed over them
    seat.mode("draft")
    boss.restart()
    wait_for(lambda: len(seat.starts()), lambda n: n == 2, 20)
    time.sleep(6)
    box = tmux("capture-pane", "-p", "-t", boss.pane())
    check("AC-320 while words stand in its box no prompt is typed", len(boss.prompts()) == 2 and "❯ hold on" in box, box)
    boss.keys("C-c")
    third = boss.prompted(3)
    check("AC-320 the box empty again, the prompt comes", third["text"] == ASKS.format(3) and "hold on" not in third["text"], third["text"])

    # an agent that does not read it
    seat.mode("ok")
    (seat.dir / "deaf").touch()
    boss.restart()
    told = wait_for(boss.row, lambda r: r.get("says") == UNREAD, 60)
    tries = [p["text"] for p in boss.prompts()[3:]]
    check("AC-320 a prompt that is not read is typed three times, then the seat's row says so", told["says"] == UNREAD and tries == [ASKS.format(4)] * 3, [told, tries])
    (seat.dir / "deaf").unlink()
    boss.restart()
    again = boss.prompted(7)
    check("AC-320 Restart: its next conversation reads its own", again["text"] == ASKS.format(5) and wait_for(lambda: boss.row().get("says"), lambda s: s == "", 10) == "", again["text"])


class Mind(Model):
    """A model that reads the brief it is asked to, and answers the owner; what its client gave it stays in `given`."""
    given = []

    def reply(self, said, parts, asked):
        got = [p for p in parts if p.get("type") == "tool_result"]
        brief = re.search(r"Your brief is (brief_\d+)\.", said)
        if got:
            self.given.append("".join(c.get("text", "") for c in got[0]["content"]) if isinstance(got[0]["content"], list) else got[0]["content"])
            return [{"type": "text", "text": "Nothing is open."}], "end_turn"
        if brief and any(t["name"] == "mcp__terminum__execute_tool" for t in asked.get("tools", [])):
            return [{"type": "tool_use", "id": f"toolu_{len(self.given)}", "name": "mcp__terminum__execute_tool", "input": {"name": "get_brief", "arguments": {"id": brief[1]}}}], "tool_use"
        return [{"type": "text", "text": "It is green."}], "end_turn"


def claude_itself(t, boss, seat, work):
    program = None if os.environ.get("TM_TEST_NO_CLAUDE") == "1" else shutil.which("claude", path=os.environ["PATH"])
    if not program:
        print("SKIP Claude Code in the seat: no claude on the PATH, or TM_TEST_NO_CLAUDE=1")
        return
    # nearly 6,000 words of twelve characters: more than the client shows of a tool's answer unless it is asked to
    room = boss.laws()
    long = "\n".join(["Bills are right."] + ["longestword"] * (room["most"] - room["words"] - 120) + [END])
    kept = boss.laws(rev=room["rev"], parts={"goals": long})
    check("AC-320 a long constitution is kept", kept.get("rev") == room["rev"] + 1 and len(long) > 50_000, [kept.get("error"), len(long)])
    config = Path(t.env["HOME"], ".claude")                 # where its transcripts are looked for
    config.mkdir()
    (config / ".claude.json").write_text(json.dumps({"hasCompletedOnboarding": True, "officialMarketplaceAutoInstallAttempted": True, "projects": {os.path.realpath(work): {"hasTrustDialogAccepted": True}}}))
    model = ThreadingHTTPServer(("127.0.0.1", 0), Mind)
    threading.Thread(target=model.serve_forever, daemon=True).start()
    env = {"TM_HOME": t.env["TM_HOME"], "TM_APP_DIR": t.env["TM_APP_DIR"], "CLAUDE_CONFIG_DIR": str(config), "ANTHROPIC_AUTH_TOKEN": "no-model-call",
           "ANTHROPIC_BASE_URL": f"http://127.0.0.1:{model.server_port}", "DISABLE_AUTOUPDATER": "1", "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC": "1"}
    (seat.dir / "claude").write_text("#!/bin/sh\n" + "".join(f"export {k}={shlex.quote(v)}\n" for k, v in env.items()) + f'unset ANTHROPIC_API_KEY CLAUDECODE\nexec {shlex.quote(program)} "$@"\n')
    try:
        boss.restart()
        brief = wait_for(lambda: Mind.given, lambda g: len(g) == 1, 60)[0]
        check("AC-320 Claude Code gives its model the brief whole, the constitution's last word and the records after it", END in brief and "Your last exchanges with the owner" in brief and len(brief) > 50_000, [len(brief), brief[:300], brief[-300:]])
        check("AC-320 read by Claude Code, it is owed no more", wait_for(lambda: boss.row().get("says"), lambda s: s == "", 15) == "", boss.row())
        screen = lambda: tmux("capture-pane", "-p", "-t", boss.pane())  # noqa: E731
        wait_for(screen, lambda s: "Nothing is open." in s, 15)
        boss.types("What of BILL-40?")
        wait_for(screen, lambda s: "It is green." in s, 20)
        boss.types("/clear")
        after = wait_for(lambda: Mind.given, lambda g: len(g) == 2, 60)[1]
        past = record(after, "Your last exchanges with the owner")
        check("AC-320 after a clear its next brief holds the owner's exchange, and none of terminumd's prompts", [(e["owner"], e["you"]) for e in past] == [("What of BILL-40?", "It is green.")], past)
    finally:
        model.shutdown()
        model.server_close()


def main():
    t = Terminumd(PORT, SOCKET, env={"TM_TEST_HOOKS": "1", "TM_TEST_CLOCK_SCALE": "1" if os.environ.get("TM_TEST_REAL_BOSS") == "1" else str(SCALE)})
    work = Path(t.root, "billing")
    work.mkdir()
    seat = Seat.private(t)
    seat.mode("mute")                                   # its first conversation begins once the constitution is saved
    try:
        t.start()
        billing = Billing(t, seat, work, waits=False)
        boss = Seated(t, billing, seat)
        if os.environ.get("TM_TEST_REAL_BOSS") == "1":
            real_model(t, boss, seat, work, tmux)
            return summary()
        shown = boss.laws()
        check("AC-320 the tab holds five parts, terminum's text until the owner writes one", [p["title"] for p in shown["parts"]] == ["Persona and tone", "Goals and nevers", "What stays the owner's", "Standing rules", "How the owner works"] and not any(p["written"] for p in shown["parts"]), shown)
        body = json.dumps({"rev": 0, "parts": {"rules": LAWS}}).encode()
        nobody = [api(t, "", f"{boss.at}/constitution", method=m, body=b, headers={"Content-Type": "application/json", "Origin": f"http://127.0.0.1:{PORT}"})[0] for m, b in (("GET", None), ("PUT", body))]
        kept = boss.laws(rev=0, parts={"rules": LAWS})
        over = boss.laws(rev=1, parts={"works": "word " * 6000})
        check("AC-320 only the signed-in page reads and saves it; over 6,000 words it is refused", nobody == [401, 401] and kept.get("rev") == 1 and "at most 6000 are kept" in over.get("error", "") and boss.laws()["rev"] == 1, [nobody, kept.get("error"), over.get("error")])
        check("AC-320 it is kept in the state folder, nothing of it in the project's", b"one in a file" in b"".join(p.read_bytes() for p in Path(t.app).glob("kanban.sqlite*")) and not list(work.iterdir()), list(work.iterdir()))
        seat.mode("ok")
        boss.restart()
        stand_in(boss, seat)
        claude_itself(t, boss, seat, work)
        log = Path(t.log_path).read_text()
        check("AC-320 no word of the constitution, a note or the owner's is in the log", not any(w in log for w in ("one in a file", "summary of BILL-40", "What of BILL-40", END)))
    except Exception:
        print(t.log(), file=sys.stderr)
        raise
    finally:
        t.cleanup()
    summary()


if __name__ == "__main__":
    main()
