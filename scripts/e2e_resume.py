#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""A run cut off by its tmux server's end resumes by itself (terminum-dispatcher.md AC-205), end to end: a
private terminumd and tmux server, tasks run by Dispatcher on scripts/fake_agent.py, the server killed.

1. A run at work on a task in progress resumes in a new window: the pool's command with --resume of its
   conversation, the fixed words typed, the task IN PROGRESS, its history saying so.
2. A window closed by hand, the server running on: FAILED, nothing resumed.
3. The server ends again within the hour of that resume: nothing resumed, FAILED with why.
4. A server that ends with its last session, closed on a page: the session's task says who closed it (AC-113).
5. A server that ends with a run's window, its last, closed on a page: FAILED saying who closed it, nothing resumed.
   It goes first, as a resume within the hour would hide one that must not come.

    python3 scripts/e2e_resume.py      (needs terminumd built: cd terminumd && cargo build)
"""
import json
import os
import shutil
import sys
import tempfile
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from e2e_ws import BIN, Terminumd, check, end_tmux, summary, tmux_on, wait_for, wait_layout  # noqa: E402
from e2e_remote import api  # noqa: E402
from testrun import free_port, own, short_tmp  # noqa: E402

HERE = os.path.dirname(os.path.abspath(__file__))
PORT, SOCKET = free_port(), own("tm-test-resume")
WORDS = ("your session ended because terminum's tmux server stopped (a crash or a restart of the machine), and Dispatcher resumed it. "
         "Your conversation shows what was done: do not redo finished steps.")


class World:
    def __init__(self, work):
        self.work, self.prompts = work, os.path.join(work, "prompts.txt")
        self.cli = os.path.join(work, "bin", "terminum")
        os.makedirs(os.path.dirname(self.cli))
        os.symlink(os.path.realpath(BIN), self.cli)
        os.makedirs(os.path.join(work, "api"))
        # a walk each second (30 s / 30); hooks taken as installed; a finished session not closed under the test
        self.t = Terminumd(PORT, SOCKET, env={"TM_TEST_HOOKS": "1", "TM_TEST_CLOCK_SCALE": "30", "TM_TEST_CLOSE_AFTER": "7200"})
        self.secret = self.project = self.agent = None

    def call(self, path, method="GET", body=None):
        return api(self.t, self.secret, path, method=method, body=json.dumps(body).encode() if body is not None else None,
                   headers={"Content-Type": "application/json", "Origin": f"http://127.0.0.1:{PORT}"})

    def setup(self):
        self.t.start()
        self.secret = self.t.signin()
        self.project = self.call("/api/task-projects", "POST", {"name": "Api", "dir": os.path.join(self.work, "api")})[1]["id"]
        command = f"python3 -I {os.path.join(HERE, 'fake_agent.py')} {self.cli} --kind claude --prompts {self.prompts}"
        self.given = {"project": self.project, "name": "Fake", "kind": "claude", "command": command}
        st, added = self.call("/api/task-agents", "POST", {**self.given, "at_once": 4})
        check("setup: the agent", st == 200, added)
        self.agent = added["id"]

    def get(self, tid):
        return self.call(f"/api/tasks/{tid}")[1]

    def history(self, tid):
        return " | ".join(e.get("text") or "" for e in self.get(tid).get("history", []))

    def key(self, tid):
        t = self.get(tid)
        return (t.get("session") or {}).get("key") if t.get("status") == "IN PROGRESS" else None

    def running(self, *titles):
        """Tasks run on the fake agent, started at once, each at work (its WORKS prompt keeps a tool open): their IDs and session keys."""
        ran = []
        for title in titles:
            tid = self.call("/api/tasks", "POST", {"title": f"{title} WORKS", "project": self.project})[1]["id"]
            ran.append((tid, self.call(f"/api/tasks/{tid}/run", "POST", {"agent": self.agent})))
        out = []
        for tid, (st, said) in ran:
            key = wait_for(lambda: self.key(tid), bool, 30, 0.3, last=True)
            check(f"setup: {tid} runs on its agent", st == 200 and bool(key), said)
            out += [tid, key]
        return out

    @staticmethod
    def panes():
        return tmux_on(SOCKET, "list-panes", "-a", "-F", "#{pane_id}").split()

    def close_last(self, ws, key):
        """Closes session `key` on a page as its server's only one: tmux ends with it and is back as another server."""
        pane, server = key.rsplit(":", 1)[1], lambda: tmux_on(SOCKET, "show", "-sqv", "@terminum-id").strip()
        for other in self.panes():
            if other != pane:
                tmux_on(SOCKET, "kill-pane", "-t", other)
        wait_layout(ws, lambda gs: [it["id"] for g in gs for it in g["items"]] == [key])
        self.walked()
        was, only = server(), self.panes() == [pane]
        ws.send({"t": "kill", "id": key})
        now = wait_for(server, lambda i: i not in ("", was), 30, 0.3, last=True)
        check(f"setup: {pane} was its server's only pane, and another server is back", only and was and now not in ("", was), f"{only} {was} {now}")

    @staticmethod
    def walked():
        """Two walks (a second each) saw what stands now."""
        time.sleep(2.5)

    def typed(self):
        try:
            with open(self.prompts, encoding="utf8") as f:
                return f.read()
        except OSError:
            return ""


def main():
    work = os.path.realpath(tempfile.mkdtemp(prefix="tmrs-", dir=short_tmp()))
    w = World(work)
    try:
        w.setup()
        ws = w.t.page()
        # 5. a run's window closed on a page as its server's last, before any end of the server a resume would count from
        e, e_key = w.running("closed as the last window")
        check("setup: its conversation is known, so it could be resumed", bool((w.get(e).get("agent") or {}).get("conversation")), w.get(e).get("agent"))
        w.close_last(ws, e_key)
        wait_for(lambda: w.get(e).get("status") == "FAILED" or "resumes it" in w.history(e), bool, 60, 0.5, last=True)
        w.walked()   # the walks that find the new server
        name = w.history(e).split(" made it")[0]
        check("AC-205 a run's window closed on a page as its server's last: FAILED saying who closed it, nothing resumed",
              w.get(e).get("status") == "FAILED" and f"Its window was closed by {name}." in w.history(e) and "resumes it" not in w.history(e)
              and w.history(e).count("Session started") == 1, w.history(e))
        a, _, b, b_key, c, _ = w.running("resumed", "closed by hand", "no room")
        w.walked()
        # 2. a window closed by hand, its server running on
        tmux_on(SOCKET, "kill-pane", "-t", b_key.rsplit(":", 1)[1])
        check("AC-205 a window closed by hand is no server's end: FAILED, nothing resumed",
              wait_for(lambda: w.get(b).get("status") == "FAILED", bool, 20, 0.5, last=True) and "Its window was closed; terminum has no record of who closed it" in w.history(b)
              and "resumes it" not in w.history(b), w.history(b))
        # 1. the server ends under A's and C's runs and is back, their agent's slots lowered to one meanwhile
        st, said = w.call(f"/api/task-agents/{w.agent}", "PATCH", {**w.given, "at_once": 1})
        check("setup: the agent's slots lowered to one", st == 200, said)
        end_tmux(SOCKET)
        # its new window may take the old one's pane ID: a server started anew counts from %0 again
        took = lambda t: "resumes it" in w.history(t) and w.history(t).count("Session started") == 2 and w.key(t)  # noqa: E731
        first = wait_for(lambda: next((t for t in (a, c) if took(t)), None), bool, 60, 0.5, last=True)
        other = c if first == a else a
        check("AC-205 with no room the other run is not resumed: FAILED with the limit's words, nothing queued",
              wait_for(lambda: w.get(other).get("status") == "FAILED", bool, 30, 0.5, last=True) and "Not resumed after its tmux server started anew: " in w.history(other)
              and not w.get(other).get("waits"), w.history(other))
        a = first or a
        resumed = took(a)
        check("AC-205 the run resumes in a new window, its task IN PROGRESS, its history saying so",
              bool(resumed) and w.get(a).get("status") == "IN PROGRESS" and "Dispatcher resumes it: its tmux server ended and started anew." in w.history(a), w.history(a))
        check("AC-205 the fixed words with its ID are typed through the gate",
              wait_for(lambda: f"[terminum Dispatcher] {a}: {WORDS}" in w.typed(), bool, 30, 0.5, last=True), w.typed()[-600:])
        pane = (resumed or "").rsplit(":", 1)[-1]
        line = tmux_on(SOCKET, "display", "-p", "-t", pane, "#{pane_start_command}") if pane else ""
        conversation = (w.get(a).get("agent") or {}).get("conversation") or ""
        check("AC-205 the pool's command resumes its conversation", "--resume" in line and bool(conversation) and conversation in line, f"{line} | {conversation}")
        # 3. the server ends again within the hour of that resume
        w.walked()
        end_tmux(SOCKET)
        check("AC-205 a second end within the hour resumes nothing: FAILED with why",
              wait_for(lambda: w.get(a).get("status") == "FAILED", bool, 60, 0.5, last=True)
              and "Its tmux server ended again within an hour of resuming it: run it once the cause is found." in w.history(a), w.history(a))
        # 4. a server ends with its last session, closed on a page
        w.walked()
        left = f"tmux:local:{SOCKET}:{wait_for(w.panes, bool, 30, 0.5, last=True)[0]}"
        d = w.call("/api/tasks", "POST", {"title": "in the last session", "project": w.project, "session": left})[1]
        w.call(f"/api/tasks/{d['id']}", "PATCH", {"status": "IN PROGRESS"})
        w.close_last(ws, left)
        gone = wait_for(lambda: w.get(d["id"]).get("status") == "FAILED", bool, 60, 0.5, last=True)
        check("AC-113 the last session of a server closed on a page says who closed it, though its server ended with it",
              gone and f"Its session was closed by {name} with this task open, without a result." in w.history(d["id"]), w.history(d["id"]) or d)
    except Exception as e:   # a step that cannot go on fails the run with terminumd's last words
        check(f"the scenarios run to their end: {e}", False, w.t.log())
    finally:
        w.t.cleanup()
        shutil.rmtree(work, ignore_errors=True)
    summary()


if __name__ == "__main__":
    main()
