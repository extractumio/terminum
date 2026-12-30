#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""A project's Boss (terminum-boss.md AC-318, AC-319) against a private terminumd and tmux, scripts/fake_seat.cjs
standing in for Claude Code: turned on it runs as the project's session on terminumd's own command line, is told it is
the Boss and gets its tools alone; a second seat is refused; it starts again after its agent's exit, a closed
pane and a tmux started anew, and goes on over terminumd's restart; three failed starts stop it with one critical report; another process
in its pane gets no tool; turned off it has none at once and its agent, idle, is asked to exit; its journal then
(scripts/e2e_boss_journal.py).

    python3 scripts/e2e_boss.py      (needs terminumd built: cd terminumd && cargo build)
"""
from functools import partial
import itertools
import json
import os
from pathlib import Path
import shlex
import shutil
import sqlite3
import subprocess
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from e2e_ws import BIN, Terminumd, check, end_tmux, summary, tmux_on, wait_for  # noqa: E402
from e2e_boss_journal import journal  # noqa: E402
from e2e_remote import api  # noqa: E402
from testrun import free_port, own  # noqa: E402

PORT, SOCKET = free_port(), own("tm-test-boss")
SCALE = 6                                   # the seat's minute in a start's judgement: 10 s here
tmux = partial(tmux_on, SOCKET)
HANDS_OFF = "That is the project's Boss: only the owner types into it, and nobody closes it."
NOT_THE_SEATS = "This session is not the project's Boss: its agent was not started as the seat's."


class Seat:
    """The stand-in's folder: how it starts, what it started as, what it is asked."""

    def __init__(self, root, env):
        self.dir = Path(root, "c")
        self.dir.mkdir()
        shutil.copy(Path(__file__).with_name("fake_seat.cjs"), self.dir / "claude")
        (self.dir / "claude").chmod(0o755)
        (self.dir / "env.json").write_text(json.dumps({k: env[k] for k in ("TM_HOME", "TM_APP_DIR")}))
        self.mode("ok")
        self.asked = itertools.count(1)

    @classmethod
    def private(cls, t):
        """The stand-in for `t`, before it starts: first on the PATH of its terminals, by start files of their own
        home; the user's own are never read."""
        seat, home, bin_ = cls(t.root, t.env), Path(t.root, "u"), Path(t.home, "bin")
        home.mkdir()
        line = f"export PATH={shlex.quote(str(seat.dir) + ':' + t.env['PATH'])}\n"
        for name in (".bash_profile", ".profile"):
            (home / name).write_text(line)
        t.env.update(HOME=str(home), SHELL="/bin/bash")
        for own_folder in ("CLAUDE_CONFIG_DIR", "CODEX_HOME"):
            t.env.pop(own_folder, None)
        bin_.mkdir(parents=True)
        (bin_ / "terminum").symlink_to(BIN)
        return seat

    def mode(self, how):
        (self.dir / "mode").write_text(how)

    def starts(self):
        path = self.dir / "starts"
        return [json.loads(line) for line in path.read_text().splitlines()] if path.exists() else []

    def ask(self, seconds=25, **what):
        n = next(self.asked)
        (self.dir / "part").write_text(json.dumps(what))
        (self.dir / "part").rename(self.dir / f"ask-{n}.json")
        said = self.dir / f"said-{n}.json"
        return json.loads(wait_for(lambda: said.exists() and said.read_text(), bool, seconds))

    def run(self, *calls):
        """Each (tool, arguments) of execute_tool: (its text, whether it is an error)."""
        answers = self.ask(mcp=[{"method": "tools/call", "params": {"name": "execute_tool", "arguments": {"name": tool, "arguments": args}}} for tool, args in calls])
        return [(a["content"][0]["text"], bool(a.get("isError"))) for a in answers[1:]]


def main():
    t = Terminumd(PORT, SOCKET, env={"TM_TEST_HOOKS": "1", "TM_TEST_CLOCK_SCALE": str(SCALE), "TM_TEST_CLOSE_AFTER": "7200"})
    work = Path(t.root, "billing")
    work.mkdir()
    seat = Seat.private(t)
    secret = ""

    def call(path, method="GET", body=None, who=None):
        return api(t, secret if who is None else who, path, method=method, body=json.dumps(body).encode() if body is not None else None,
                   headers={"Content-Type": "application/json", "Origin": f"http://127.0.0.1:{PORT}"})

    def db(statement, *bindings):
        with sqlite3.connect(f"file:{os.path.join(t.app, 'kanban.sqlite')}?mode=ro", uri=True) as store:
            return store.execute(statement, bindings).fetchall()

    row = lambda: call(f"{boss}")[1]["row"] or {}  # noqa: E731
    causes = lambda: [c["cause"] for c in call(boss)[1]["chapters"]]  # noqa: E731

    def runs_again(count, cause, seconds=30):
        """The seat's `count`th start, its session reported and its chapter begun."""
        wait_for(lambda: len(seat.starts()), lambda n: n >= count, seconds)
        wait_for(lambda: (causes()[:1], row().get("says")), lambda got: got == ([cause], ""), 20)
        return seat.starts()[-1]

    def past_its_start():
        """An agent that ends within its first minute (here 10 s) counts as a failed start."""
        time.sleep(max(0, 60 / SCALE + 1.5 - (time.time() - db("SELECT started_at FROM boss_seats")[0][0])))

    try:
        t.start()
        secret = t.signin()
        project = call("/api/task-projects", "POST", {"name": "Billing", "dir": str(work)})[1]["id"]
        boss = f"/api/task-projects/{project}/boss"
        agent = call("/api/task-agents", "POST", {"project": project, "name": "Opus", "kind": "claude", "command": "claude --model opus --dangerously-skip-permissions", "at_once": 2})[1]["id"]
        codex = call("/api/task-agents", "POST", {"project": project, "name": "Codex", "kind": "codex", "command": "codex", "at_once": 1})[1]["id"]
        task = call("/api/tasks", "POST", {"title": "Old routes", "text": "Remove them.", "project": project})[1]["id"]
        view = call(boss)[1]
        check("AC-318 a project has no Boss until its owner turns it on; the tab offers only the agents that can hold the seat",
              view["on"] is False and view["row"] is None and view["production"] is None and [a["fits"] for a in view["agents"]] == [True, False], view["agents"])
        check("AC-319 an agent that cannot hold it is refused", call(boss, "PUT", {"agent": codex, "on": True})[0] == 400 and not seat.starts())
        no_page = api(t, "", boss, method="PUT", body=b'{"on": true}', headers={"Content-Type": "application/json", "Origin": f"http://127.0.0.1:{PORT}"})[0]
        check("AC-318 only a signed-in page turns it on", no_page == 401 and not seat.starts(), no_page)

        # turned on
        st, said = call(boss, "PUT", {"production": False, "agent": agent, "on": True})
        check("AC-318 the owner answers No and turns it on; the answer is kept", st == 200 and said["on"] and said["production"] is False, said["row"])
        first = runs_again(1, "turned on")
        key = row()["key"]
        pane = key.rsplit(":", 1)[1]
        check("AC-318 terminumd starts one session in the project's folder, named after it, a member of the project",
              os.path.realpath(first["cwd"]) == os.path.realpath(work) and first["pane"] == pane and tmux("display", "-p", "-t", pane, "#{window_name}").strip() == "Billing · Boss"
              and (project, key) in db("SELECT project, pane_key FROM project_members"), first["cwd"])
        words = first["args"]
        after = lambda flag: words[words.index(flag) + 1]  # noqa: E731
        check("AC-319 its command line is terminumd's: the pool agent's model, terminum's MCP server alone, no tool of the client's, no mode that skips prompts",
              after("--model") == "opus" and after("--tools") == "" and "--strict-mcp-config" in words and list(json.loads(after("--mcp-config"))["mcpServers"]) == ["terminum"]
              and after("--setting-sources") == "" and after("--permission-mode") == "manual" and not any("dangerously" in w for w in words), words[:8])
        st, said = call(boss, "PUT", {"on": True})
        check("AC-318 a second press makes no second seat", st == 400 and said["error"] == "Billing has its Boss." and len(seat.starts()) == 1, said)

        # who it is and what it may run
        start, listed, found, info = seat.ask(mcp=[{"method": "tools/list"}, {"method": "tools/call", "params": {"name": "search_tools", "arguments": {"query": "run a task on an agent", "limit": 10}}},
                                                   {"method": "tools/call", "params": {"name": "get_tool_info", "arguments": {"names": ["run_task"]}}}])
        check("AC-319 terminum mcp there is told it is Billing's Boss", start["instructions"].startswith("You are Billing's Boss: "), start.get("instructions"))
        check("AC-319 it lists no tool but the three that find the others; a manager's are found, run_task takes a required why",
              sorted(d["name"] for d in listed["tools"]) == ["execute_tool", "get_tool_info", "search_tools"] and "run_task" in found["content"][0]["text"]
              and '"why"' in info["content"][0]["text"] and "one line the owner will read" in info["content"][0]["text"], found["content"][0]["text"][:200])
        said = seat.run(("list_tasks", {}), ("add_comment", {"id": task, "text": "Keep v1 for a month."}), ("add_comment", {"id": task, "text": "Keep v1 for a month.", "why": "the owner asked for it"}),
                        ("stop_task", {"id": task, "why": "it is old"}), ("ask_human", {"id": task, "questions": "?"}), ("update_session_plan", {"items": []}), ("send_to_session", {"session": key, "text": "x", "why": "y"}))
        check("AC-319 its tools read the project; a call that acts says why", not said[0][1] and task in said[0][0] and said[1] == ("why is required: one line the owner will read.", True) and not said[2][1], said[:3])
        check("AC-319 a manager's tool waits for the owner's turn, any other name is no tool",
              said[3] == ("Not run: this turn is not the owner's. Put it on a card: ask_owner {act}.", True) and all(s[1] and s[0].startswith("No tool is named") for s in said[4:6]) and said[6][1], said[3:])
        by = db("SELECT u.name, json_extract(e.data, '$.by') FROM events e JOIN users u ON u.id = e.author WHERE e.kind = 'comment' AND e.text LIKE 'Keep v1%'")
        check("AC-319 its comment is under its own name, once, with no word of the why", by == [("Billing · Boss", "boss")], by)

        # nobody closes it, nobody takes it out of its project
        page = t.page(secret)
        page.send({"t": "kill", "id": key})
        refused = page.until(lambda m: m["t"] == "error" and m.get("msg"), 10) or {}
        page.send({"t": "project", "action": "remove", "id": key})
        kept = page.until(lambda m: m["t"] == "error" and m.get("msg") != refused.get("msg"), 10) or {}
        page.close()
        check("AC-318 no caller closes it or takes it out of its project", refused.get("msg") == HANDS_OFF and "stays in its project" in kept.get("msg", "") and tmux("display", "-p", "-t", pane, "#{pane_dead}").strip() == "0", [refused, kept])

        # a manager's hands: a token of the project's manager, by the command it would run
        outside = {k: v for k, v in t.env.items() if k not in ("TMUX", "TMUX_PANE", "TERMINUM_TOKEN")}
        token = subprocess.run([BIN, "tokens", "add", "ops", "--role", "manager", "--project", "Billing"], env=outside, capture_output=True, text=True, timeout=20)
        env = {**outside, "TERMINUM_TOKEN": token.stdout.strip()}
        hands = [subprocess.run([BIN, "tool", tool, json.dumps({"session": key, **more})], env=env, capture_output=True, text=True, timeout=20)
                 for tool, more in (("send_to_session", {"text": "Land it."}), ("close_session", {}))]
        check("AC-318 a manager neither types into it nor closes it", all(r.returncode and HANDS_OFF in r.stdout + r.stderr for r in hands), [(r.returncode, r.stdout, r.stderr) for r in hands])
        st, said = call(f"/api/task-projects/{project}", "PATCH", {"dir": ""})
        check("AC-318 its project keeps its folder while it is on", st == 400 and "turn it off in the Boss tab" in said.get("error", ""), said)

        # Restore again, pressed while it runs
        wait_for(lambda: Path(t.app, "layout.json").exists(), bool, 40)
        page = t.page(secret)
        page.send({"t": "restore"})
        time.sleep(7)
        page.close()
        said = seat.run(("list_tasks", {}))[0]
        check("AC-318 Restore again leaves a Boss that runs alone", not said[1] and len(seat.starts()) == 1 and causes() == ["turned on"] and row()["key"] == key, [causes(), row()])

        # terminumd restarts: the agent, alive in tmux, goes on as the Boss in its chapter
        t.stop()
        t.start(keep_tmux=True)
        wait_for(row, lambda r: r.get("state") == "on" and r.get("key") == key, 15)
        said = seat.run(("list_tasks", {}))[0]
        check("AC-318 over terminumd's restart its agent goes on, still the Boss, in its chapter", not said[1] and len(seat.starts()) == 1 and causes() == ["turned on"], said)

        # its agent exits
        past_its_start()
        seat.ask(exit=3)
        second = runs_again(2, "its agent exited")
        check("AC-318 its agent's exit starts it again in the same row, a new chapter", second["pane"] == pane and row()["key"] == key and causes() == ["its agent exited", "turned on"], causes())

        # its pane closed from outside, while terminumd is away too
        past_its_start()
        tmux("kill-pane", "-t", pane)
        third = runs_again(3, "its pane was closed")
        check("AC-318 its pane closed from outside, it starts again as after an exit", third["pane"] != pane and row()["key"].endswith(third["pane"]), row())
        past_its_start()
        t.stop()
        seat.ask(exit=0)
        t.start(keep_tmux=True)
        fourth = runs_again(4, "its agent exited")
        check("AC-318 its agent ended while terminumd was away: it starts again", fourth["pane"] == third["pane"], causes())

        # the machine restarts: tmux with every pane is gone
        past_its_start()
        panes = lambda: sorted(tmux("list-panes", "-a", "-F", "#{window_name}").split("\n"))  # noqa: E731
        stood = panes()
        t.stop()
        end_tmux(SOCKET)
        t.start(keep_tmux=True)
        wait_for(lambda: len(seat.starts()), lambda n: n >= 5, 40)
        wait_for(row, lambda r: r.get("says") == "", 20)
        fifth = seat.starts()[-1]
        marked = tmux("list-panes", "-a", "-F", "#{pane_id} #{@terminum-boss}").split("\n")
        # the other window is named after what its shell runs, for a moment its startup file's commands
        now = wait_for(panes, lambda p: p == stood, 10)
        check("AC-318 its restored window is its own again: no second one", now == stood, [stood, now])
        check("AC-318 the machine restarted: one seat runs again, a new chapter", len(seat.starts()) == 5 and len(causes()) == 5 and row()["key"].endswith(fifth["pane"])
              and sum(len(line.split()) == 2 for line in marked) == 1, [causes(), marked, row()])

        # another process in its pane is not the Boss
        pane = fifth["pane"]
        out = Path(t.root, "out")
        script = Path(t.root, "s.sh")
        script.write_text(f"export TM_HOME={shlex.quote(t.home)} TM_APP_DIR={shlex.quote(t.app)}\n{shlex.quote(BIN)} tool list_tasks '{{}}' > {out} 2>&1\necho $? >> {out}\nexec sleep 300\n")
        tmux("respawn-pane", "-k", "-t", pane, f"sh {script}")
        said = wait_for(lambda: out.exists() and out.read_text(), lambda s: s and s.rstrip().endswith(("0", "1", "2")), 15)
        check("AC-319 a process in the seat's pane that terminumd did not start gets no Boss's tool", NOT_THE_SEATS in said and task not in said, said)
        st, said = call(f"{boss}/restart", "POST", {})
        sixth = runs_again(6, "restarted by the owner")
        check("AC-318 Restart starts it anew in its pane", st == 200 and sixth["pane"] == pane, said.get("error"))

        # three starts fail
        past_its_start()
        seat.mode("fail")
        seat.ask(exit=0)
        stopped = wait_for(row, lambda r: r.get("state") == "stopped", 45)
        tried = len(seat.starts())
        reports = lambda: [r for r in call("/api/reports")[1]["reports"] if r["title"] == "The Boss of Billing does not start"]  # noqa: E731
        check("AC-318 three failed starts: the row says the cause and offers Restart, one critical report says so",
              stopped["says"] == "The Boss does not start: its agent ended with exit 1: You have hit your weekly limit" and tried == 9 and len(reports()) == 1 and reports()[0]["critical"], [stopped, tried, [r["title"] for r in reports()]])
        time.sleep(7)
        check("AC-318 terminumd stopped trying", len(seat.starts()) == tried and len(reports()) == 1, len(seat.starts()))

        # a start whose agent never reports its session is a failed one: the next is made in its place
        seat.mode("mute")
        call(f"{boss}/restart", "POST", {})
        wait_for(lambda: len(seat.starts()), lambda n: n == tried + 1, 20)
        check("AC-318 until its agent reports its session the row says it is starting", row()["says"] == "The Boss is starting", row())
        seat.mode("ok")
        again = runs_again(tried + 2, "its last start was silent")
        check("AC-318 a start that reports no session within its minute is made again in the same pane", again["pane"] == pane and row()["state"] == "on", [again["pane"], row()])

        # turned off: a draft stands in its box, so it is not asked to exit yet, and it goes on
        tmux("send-keys", "-t", pane, "-l", "hold on")
        st, said = call(boss, "PUT", {"on": False})
        check("AC-318 Turn off is answered at once, its agent said to be ending", st == 200 and said["on"] is False and said["row"]["says"] in ("Boss is off · its agent is ending", "Boss is off"), said["row"])
        late = seat.run(("list_tasks", {}), ("add_comment", {"id": task, "text": "Keep v1 for a month.", "why": "it went on"}), ("stop_task", {"id": task, "why": "it went on"}))
        check("AC-318 the press takes the role away: every later call of its agent answers The Boss is off.", late == [("The Boss is off.", True)] * 3 and row()["state"] == "ending", [late, row()])
        tmux("send-keys", "-t", pane, "C-c")
        off = wait_for(row, lambda r: r.get("state") == "off", 30)
        time.sleep(6)
        check("AC-318 its agent was asked to exit and ended; the row stays with Turn on, its chapters readable, nothing starts",
              off["says"] == "Boss is off" and off["state"] == "off" and len(seat.starts()) == tried + 2 and causes()[0] == "its last start was silent" and call(boss)[1]["production"] is False, [off, causes()])
        exits = db("SELECT ended_at IS NOT NULL FROM boss_chapters")
        check("AC-318 no chapter runs on", all(e == (1,) for e in exits), exits)
        st, _ = call(boss, "PUT", {"on": True})
        runs_again(tried + 3, "turned on")
        check("AC-318 turned on again it takes its own pane and row", st == 200 and row()["key"].endswith(pane), row())
        journal(call, partial(call, who=""), seat, os.path.join(t.app, "kanban.sqlite"), t.sock, boss, task)
        log = Path(t.log_path).read_text()
        lines = [x for x in log.splitlines() if "boss.tool" in x]
        check("AC-319 each call is a line of the log: the tool, the project, whether it ran; no word of its arguments",
              any("add_comment" in x and project in x and "true" in x for x in lines) and any("stop_task" in x and "false" in x for x in lines) and "Keep v1" not in "".join(lines), lines[:4])
    except Exception:
        print(t.log(), file=sys.stderr)
        raise
    finally:
        t.cleanup()
    summary()


if __name__ == "__main__":
    main()
