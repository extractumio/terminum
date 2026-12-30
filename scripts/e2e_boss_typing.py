#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""A project's Boss types into its project's sessions (terminum-boss.md AC-322) against a private terminumd and tmux,
scripts/fake_seat.cjs in the seat, scripts/fake_agent.py in the sessions: into one the human opened and into a worker's of
Dispatcher's, under terminumd's first line; refused in a shell; kept while the agent works, over terminumd's restart, and
typed once; never as the answer to a question a Codex asked before that restart, after an event too large to read, or by a
hook of every tool that runs late, its hooks run as Codex runs those `terminum hooks install codex` writes; the human first: a draft holds it, their
prompt drops it; Cancel; dropped as the Boss is turned off.

    python3 scripts/e2e_boss_typing.py      (needs terminumd built: cd terminumd && cargo build)

TM_TEST_REAL_BOSS=1: instead, a real Sonnet model in a session, given two texts of the Boss (scripts/boss_real_words.py).
"""
from functools import partial
import json
import os
from pathlib import Path
import re
import shlex
import subprocess
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from boss_real_words import real_words  # noqa: E402
from e2e_boss import Seat  # noqa: E402
from e2e_boss_history import Billing  # noqa: E402
from e2e_remote import api  # noqa: E402
from e2e_ws import BIN, Terminumd, check, summary, tmux_on, wait_for, wait_layout  # noqa: E402
from testrun import free_port, own  # noqa: E402

PORT, SOCKET = free_port(), own("tm-test-bosst")
REAL = os.environ.get("TM_TEST_REAL_BOSS") == "1"
SCALE = 1 if REAL else 12                       # the minute without a human's key: 5 s here
QUIET = 60 / SCALE + 1
tmux = partial(tmux_on, SOCKET)
FIRST = "From the project's Boss, not the human."
TEXT = "Apply only findings of P1 and above, then land."
WHY = "four review rounds, only P3 left"
FAKE = Path(__file__).with_name("fake_agent.py")


class Session:
    """A pane of the project with the stand-in for Claude Code, or Codex, in front, which writes down each prompt it takes."""

    def __init__(self, billing, work, name, *more, kind="claude"):
        self.t, self.kind = billing.t, kind
        self.took, self.go = work.parent / f"{name}.prompts", work.parent / f"{name}.go"
        env = [f"{k}={billing.t.env[k]}" for k in ("TM_HOME", "TM_APP_DIR")]
        # by the program's name terminumd knows it once it started anew and has heard no prompt of it
        program = work.parent / "agents" / kind
        program.parent.mkdir(exist_ok=True)
        if not program.exists():
            program.symlink_to(sys.executable)
        command = shlex.join(["env", *env, str(program), "-I", str(FAKE), BIN, "--kind", kind, "--prompts", str(self.took), "--stop-after", str(self.go), *more])
        self.go.touch()                                 # a turn ends at once, but where `works` holds it
        self.pane = tmux("new-window", "-d", "-P", "-F", "#{pane_id}", "-n", name, "-c", str(work), command).strip()
        self.key = f"tmux:local:{SOCKET}:{self.pane}"
        billing.takes(self.key)
        wait_for(self.screen, lambda s: ("›" if kind == "codex" else "❯") in s, 15)

    def screen(self):
        return tmux("capture-pane", "-p", "-t", self.pane)

    def prompts(self):
        return self.took.read_text().splitlines() if self.took.exists() else []

    def human(self, text, enter=True):
        """Words typed at a terminal, no page's."""
        tmux("send-keys", "-t", self.pane, "-l", text)
        if enter:
            tmux("send-keys", "-t", self.pane, "Enter")
            wait_for(self.prompts, lambda p: p and p[-1] == text, 10)

    def works(self, text="Go on"):
        self.go.unlink()
        self.human(text)

    def ends(self):
        self.go.touch()

    def hook(self, event, command=None, **fields):
        """A hook of its agent that the stand-in itself does not send, in its first turn, run by its `command`."""
        fields = {"hook_event_name": event, "cwd": self.t.root, "session_id": f"fake-{tmux('display', '-p', '-t', self.pane, '#{pane_pid}').strip()}", "prompt_id": "p1", **fields}
        env = {**self.t.env, "TMUX": f"{tmux('display', '-p', '#{socket_path}').strip()},0,0", "TMUX_PANE": self.pane}
        subprocess.run(command or shlex.join([BIN, "hook", self.kind]), shell=True, input=json.dumps(fields), text=True, env=env, timeout=10, check=False, capture_output=True)

    def mark(self):
        return tmux("display", "-p", "-t", self.pane, "#{@terminum-turn}").strip()


class Typing:
    """The Boss's calls and what the owner sees of them."""

    def __init__(self, billing, seat):
        self.billing, self.seat, self.at = billing, seat, f"/api/task-projects/{billing.id}/boss"

    def send(self, pane, text=TEXT):
        return self.seat.run(("send_to_session", {"session": pane, "text": text, "why": WHY}))[0]

    def journal(self):
        return self.billing.call(f"{self.at}/journal")

    def kept(self):
        return self.journal()["kept"]

    def last(self):
        """The newest row of an act: what, outcome, result."""
        r = next(r for r in self.journal()["rows"] if r["kind"] == "act")
        return r["what"], r["outcome"], r["result"]

    def waits(self, key, said=True):
        """Whether the session's row comes to say that a text waits, or, not `said`, that none does."""
        page = self.billing.t.page(self.billing.secret)
        try:
            return wait_layout(page, lambda groups: any(i["id"] == key and (i.get("bossWaits") is True) == said for g in groups for i in g["items"]), 10) is not None
        finally:
            page.close()


def typed_at_once(billing, boss, work):
    s = Session(billing, work, "importer")
    s.human("Fix the importer")
    time.sleep(QUIET)
    said = boss.send(s.pane)
    check("AC-322 into a session the human opened: typed and sent", said == (f"Typed into {s.pane}. get_history shows what it does with it.", False), said)
    got = wait_for(s.prompts, lambda p: len(p) == 2, 10)
    check("AC-322 under terminumd's own first line, once", got[-1] == f"{FIRST} {TEXT}" and len(got) == 2, got)
    logged = wait_for(lambda: billing.db("SELECT sender, component, text FROM inputs WHERE pane = ? AND component = 'boss.send'", s.key), bool, 10)
    check("AC-322 the input log holds it as the Boss's", bool(logged) and all(r[0] == "boss" for r in logged) and TEXT in "".join(r[2] for r in logged), logged)
    sent = wait_for(lambda: billing.db("SELECT sender FROM messages WHERE text LIKE ?", f"%{TEXT}%"), bool, 10)
    check("AC-322 the sent history says who sent it, once", sent == [("boss",)], sent)
    said = boss.send(s.pane, "And push.")
    check("AC-322 a second text right after it is kept: no other words within the minute", said[0].startswith(f"Kept: {s.pane} cannot take it now (") and not said[1], said)
    boss.billing.call(f"{boss.at}/texts/{boss.kept()[0]['id']}", "DELETE")
    return s


def never_typed(billing, boss):
    shell = tmux("new-window", "-d", "-P", "-F", "#{pane_id}", "sh").strip()
    billing.takes(f"tmux:local:{SOCKET}:{shell}")
    said = boss.send(shell, "touch owned")
    check("AC-322 a shell gets nothing: the text would be a command", said == (f"Not typed: no coding agent is in front in {shell}; in a shell the text would be a command.", True) and "owned" not in tmux("capture-pane", "-p", "-t", shell), said)
    said = boss.send(shell, "a" * 2001)
    check("AC-322 over 2,000 characters is refused", said[1] and "at most 2000" in said[0] and boss.kept() == [], said)


def kept_then_typed(billing, boss, s, restart):
    s.works()
    time.sleep(QUIET)
    first, second = boss.send(s.pane, "Stop after the tests."), boss.send(s.pane)
    check("AC-322 at work: kept, and said why and until when", first == (f"Kept: {s.pane} cannot take it now (the agent is working). It is typed once when it can, within 24 hours.", False), first)
    check("AC-322 one a session: the second takes the first's place, said", second[0].endswith(" It takes the place of the text kept there before, which is not typed.") and [k["text"] for k in boss.kept()] == [TEXT], second)
    check("AC-322 the session's row says a text waits", boss.waits(s.key))
    n = len(s.prompts())
    restart()
    check("AC-322 it outlives terminumd", [k["text"] for k in boss.kept()] == [TEXT] and boss.waits(s.key), boss.kept())
    s.ends()
    got = wait_for(s.prompts, lambda p: len(p) > n, 40)
    time.sleep(QUIET + 2)
    check("AC-322 its turn over and nobody there, it is typed once", s.prompts() == got and got[n:] == [f"{FIRST} {TEXT}"], got)
    check("AC-322 a row of the journal says so; the session's row no more", boss.last() == ("Kept text typed", "done", "Typed into the session, with Enter.") and boss.kept() == [] and boss.waits(s.key, said=False), boss.last())


class Asker(Session):
    """A Codex whose second turn is at work and asks by its tool that does not wait."""
    TOOL = "request_user_input_async"

    def __init__(self, billing, work, name):
        super().__init__(billing, work, name, "--turns", kind="codex")
        self.human("Read the routes")
        wait_for(Path(f"{self.go}.sent").exists, bool, 10)      # its first turn is over: the barrier is the next one's
        self.works("Remove the old ones")
        self.before = len(self.prompts())

    @classmethod
    def installed(cls, t):
        """The commands terminum installs for Codex before that tool, picked as Codex picks them (a matcher of word
        characters alone is the tool's whole name): those it waits for, and those in the background."""
        subprocess.run([BIN, "hooks", "install", "codex"], env=t.env, check=True, capture_output=True, timeout=30)
        entries = json.loads(Path(t.env["HOME"], ".codex", "hooks.json").read_text())["hooks"]["PreToolUse"]
        meant = lambda m: m == cls.TOOL if re.fullmatch(r"\w+", m) else re.search(m, cls.TOOL)  # noqa: E731
        hooks = [h for e in entries if meant(e["matcher"]) for h in e["hooks"]]
        cls.waited, cls.background = ([h["command"] for h in hooks if h.get("async", False) is late] for late in (False, True))

    def asks(self, *commands):
        for command in commands:
            self.hook("PreToolUse", command, prompt_id="p2", tool_name=self.TOOL, tool_input={"questions": [{"title": "v1 or v2?"}]})


def questions(t, billing, boss, work, restart):
    """Codex asks by its tool that does not wait while a text is kept for it, and its turn ends: before terminumd's restart;
    so after an event too large to read; and after the restart, the hook of every tool running only once the turn is over."""
    Asker.installed(t)
    before, unread, late = askers = [Asker(billing, work, name) for name in ("asker", "unread asker", "late asker")]
    time.sleep(QUIET)
    said = [boss.send(s.pane) for s in askers]
    check("AC-322 a Codex at work: kept", all("(the agent is working)" in one[0] for one in said), said)
    before.asks(*Asker.waited, *Asker.background)
    unread.hook("PostToolUse", prompt_id="p2", tool_name="Bash", tool_response="x" * (1 << 20))
    check("AC-285 an event too large to read takes the turn's mark away", unread.mark() == "", unread.mark())
    unread.asks(*Asker.waited, *Asker.background)
    restart()
    late.asks(*Asker.waited)
    for s in askers:
        s.ends()
    ended = lambda: [k["why"] for k in boss.kept() if "asked a question after the text was sent" in k["why"]]  # noqa: E731
    kept = wait_for(ended, lambda k: len(k) == len(askers), 40)
    late.asks(*Asker.background)
    time.sleep(QUIET + 2)
    for s, when in (before, "asked before terminumd's restart"), (unread, "asked after an event too large to read, then a restart"), (late, "whose hook of every tool ran after its turn's end"):
        check(f"AC-322 the question {when}: the text kept from before is not typed as its answer", s.prompts()[s.before:] == [] and s.mark().endswith(" p2 asked"), [kept, s.mark(), s.prompts()[s.before:]])
    asked = boss.seat.run(("ask_status", {"session": before.pane, "why": WHY}))[0]
    check("AC-334 nor is it asked for a report", asked == (f"Not asked: {before.pane} waits with a question; get_session has it.", True), asked)
    for text in boss.kept():
        boss.billing.call(f"{boss.at}/texts/{text['id']}", "DELETE")


def the_human_first(billing, boss, s):
    s.human("my own words", enter=False)
    time.sleep(QUIET)
    said = boss.send(s.pane)
    check("AC-322 the human's draft stands: kept", "(its input box holds a draft)" in said[0], said)
    time.sleep(QUIET + 2)
    n = len(s.prompts())
    check("AC-322 and nothing is typed behind it", "my own words" in s.screen() and FIRST not in s.screen() and n == len(s.prompts()))
    tmux("send-keys", "-t", s.pane, "Enter")
    wait_for(boss.kept, lambda k: k == [], 15)
    check("AC-322 the human's prompt went there: the text is dropped, a row says why", boss.last() == ("Kept text dropped", "done", "Not typed: a human's prompt went into it after the text was sent."), boss.last())
    time.sleep(QUIET + 2)
    check("AC-322 it is never typed", s.prompts()[n:] == ["my own words"], s.prompts()[n:])


def the_owner(billing, boss, s):
    s.works("Go on again")
    boss.send(s.pane)
    one = boss.kept()[0]["id"]
    st = api(billing.t, "", f"{boss.at}/texts/{one}", method="DELETE", headers={"Origin": f"http://127.0.0.1:{PORT}"})[0]
    check("AC-322 no Cancel without the sign-in", st == 401 and len(boss.kept()) == 1, st)
    billing.call(f"{boss.at}/texts/{one}", "DELETE")
    check("AC-322 the owner's Cancel takes it back", boss.kept() == [] and boss.last()[0] == "Kept text cancelled", boss.last())
    boss.send(s.pane)
    n = len(s.prompts())
    billing.call(boss.at, "PUT", {"on": False})
    check("AC-322 the Boss turned off: its kept text is dropped, a row says so", boss.kept() == [] and any(r["what"] == "Kept text dropped" and r["result"] == "Not typed: the Boss was turned off." for r in boss.journal()["rows"]), boss.journal()["rows"][:3])
    s.ends()
    time.sleep(QUIET + 2)
    check("AC-322 and never typed", len(s.prompts()) == n, s.prompts()[n:])


def worker(billing, work, *options):
    """A session Dispatcher started for a task, its stand-in run with `options`: the task, the pane's key, the prompts it took."""
    took = work.parent / "worker.prompts"
    command = shlex.join(["python3", "-I", str(FAKE), str(BIN), "--kind", "claude", "--prompts", str(took), *options])
    agent = billing.call("/api/task-agents", "POST", {"project": billing.id, "name": "Builder", "kind": "claude", "command": command, "at_once": 1})["id"]
    task = billing.call("/api/tasks", "POST", {"title": "Old routes", "text": "Remove them.", "project": billing.id})["id"]
    billing.call(f"/api/tasks/{task}/run", "POST", {"agent": agent})
    prompts = lambda: took.read_text().splitlines() if took.exists() else []  # noqa: E731
    wait_for(prompts, bool, 40)
    return task, wait_for(lambda: billing.db("SELECT pane_key FROM runs WHERE pane_key IS NOT NULL"), bool, 10)[0][0], prompts


def a_worker(billing, boss, work):
    """A session Dispatcher started for a task: the same gate, and the text neither reopens nor restarts the task."""
    task, key, prompts = worker(billing, work)
    pane = key.rsplit(":", 1)[1]
    status = lambda: billing.call(f"/api/tasks/{task}")["status"]  # noqa: E731
    time.sleep(QUIET)
    before = status(), billing.db("SELECT count(*) FROM runs")
    said = wait_for(lambda: boss.send(pane), lambda s: s[0].startswith("Typed into"), 30)
    got = wait_for(prompts, lambda p: p[-1].startswith(FIRST), 10)
    check("AC-322 into a worker's session as into the human's", said[0].startswith("Typed into") and got[-1] == f"{FIRST} {TEXT}", [said, got])
    time.sleep(1)
    check("AC-322 to Dispatcher it is no new work", (status(), billing.db("SELECT count(*) FROM runs")) == before, [before, status()])


def stand_ins(t, billing, boss, work):
    def restart():
        t.stop()
        t.start(keep_tmux=True)
        billing.ready()

    s = typed_at_once(billing, boss, work)
    never_typed(billing, boss)
    a_worker(billing, boss, work)
    kept_then_typed(billing, boss, s, restart)
    the_human_first(billing, boss, s)
    questions(t, billing, boss, work, restart)
    the_owner(billing, boss, s)


def main():
    t = Terminumd(PORT, SOCKET, env={"TM_TEST_HOOKS": "1", "TM_TEST_CLOCK_SCALE": str(SCALE)})
    work = Path(t.root, "billing")
    work.mkdir()
    seat = Seat.private(t)
    try:
        t.start()
        billing = Billing(t, seat, work)
        boss = Typing(billing, seat)
        if REAL:
            real_words(t, billing, boss, seat.starts()[-1]["args"], work, tmux)
        else:
            stand_ins(t, billing, boss, work)
    except Exception:
        print(t.log(), file=sys.stderr)
        raise
    finally:
        t.cleanup()
    summary()


if __name__ == "__main__":
    main()
