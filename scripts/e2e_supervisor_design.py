#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""AC-251: real Verify returns a contract nobody reviewed; the project's Design reviewer reviews it in runs of its own,
one of them across a restart of terminumd; the same commit then lands, and no step of it asks a human."""
from contextlib import closing
import os
from pathlib import Path
import shlex
import sqlite3
import subprocess
import tempfile

from e2e_integration import HERE, World, tmux
from e2e_ws import check, summary, wait_for
from testrun import short_tmp


def main():
    with tempfile.TemporaryDirectory(prefix="tm-design-", dir=short_tmp()) as work:
        w = World(work)

        def call(path, method="GET", body=None):
            status, result = w.call(path, method, body)
            assert status == 200, (path, status, result)
            return result

        def rows(query, *args):
            with closing(sqlite3.connect(Path(w.t.app, "kanban.sqlite"))) as db:
                return db.execute(query, args).fetchall()

        def reviewer(name, *more):
            """A pool agent that ends each review with one verdict."""
            command = shlex.join(["python3", "-I", os.path.join(HERE, "fake_agent.py"), w.cli, "--kind", "claude", *more])
            return call("/api/task-agents", "POST", {"project": w.project, "name": name, "kind": "claude", "command": command, "at_once": 1})["id"]

        def reviews(task):
            """The task's review cards as (status, how its run started, that run's state), oldest first."""
            return rows("""SELECT c.status, r.started_how, r.state, r.agent_id FROM tasks c JOIN run_tasks rt ON rt.task = c.id
                JOIN runs r ON r.id = rt.run WHERE c.title = ? ORDER BY c.number""", f"Review the design for {task}")

        def pane_of(task):
            return wait_for(lambda: (w.get(task).get("session") or {}).get("key"), bool, 30).rsplit(":", 1)[1]

        try:
            w.start()
            w.setup()
            path = f"/api/task-projects/{w.project}"
            supervisor = f"{path}/supervisor"
            call(f"{path}/integration", "PUT", {
                "on": True, "verify": shlex.join([w.cli, "integration", "verify-review"]),
            })
            go = os.path.join(work, "go")
            doubts = reviewer("Doubts", "--verdict", "changes_requested")
            agrees = reviewer("Agrees", "--verdict", "approved", "--verdict-after", go)

            def choose(agent):
                saved = call(f"{supervisor}/settings")
                pack = saved["settings"]
                pack["charter"]["surfaces"]["t2"] = ["contract.txt"]
                pack["tiers"]["design"] = agent
                call(f"{supervisor}/settings", "PUT", {"revision": saved["revision"], "settings": pack})

            choose(doubts)
            call(supervisor, "PUT", {"enabled": True})
            task = w.task("contract")
            sha = w.queue(task, "contract")
            red = wait_for(lambda: w.history(task), lambda history: "returned: red check" in history, 45, last=True)
            check("AC-251 the CLI returns the contract nobody reviewed and says who reviews it",
                  "did not pass Verify" in red and "`contract.txt`" in red and "Doubts reviews it" in red and "status 73" in red, red)
            first = wait_for(lambda: reviews(task), lambda got: got and got[0][0] == "DONE", 60, last=True)
            check("AC-251 the reviewer reads the refused commit in a run of its own and its card is DONE by its verdict",
                  len(first) == 1 and first[0][:2] == ("DONE", "review") and first[0][3] == doubts, first)
            check("AC-251 what it was given to read is the refused commit's own change", f"Read contract.txt at {sha}." in w.history(task), w.history(task))
            check("AC-251 what it asks to change reaches the task", "Name the fallback" in w.history(task) and "reject it with your reason" in w.history(task), w.history(task))
            rounds = rows("SELECT count(*) FROM supervisor_rounds")[0][0]
            check("AC-251 a review is no Supervisor round", rounds == 0, rounds)

            choose(agrees)
            tmux("send-keys", "-t", pane_of(task), f"{task} REDESIGNS", "Enter")      # its agent asks for the second look
            at_work = wait_for(lambda: reviews(task), lambda got: len(got) == 2 and got[1][2] == "working", 60, last=True)
            check("AC-251 its agent asks for the second look, which runs on the agent chosen by then", len(at_work) == 2 and at_work[1][3] == agrees, at_work)
            w.restart()
            Path(go).touch()
            second = wait_for(lambda: reviews(task), lambda got: got[-1][0] == "DONE", 60, last=True)
            check("AC-251 a review goes on through terminumd's restart, and none starts beside it", len(second) == 2 and second[1][0] == "DONE", second)

            env = {**w.t.env, "TMUX_PANE": pane_of(task), "TMUX": tmux("display", "-p", "#{socket_path},#{pid},0").strip()}
            retry = subprocess.run([w.cli, "integration", "queue", task, "--commit", sha, "--result-file", str(Path(work, "result-contract.md"))],
                                   env=env, capture_output=True, text=True, timeout=20)
            check("AC-251 the identical commit can be queued again after its review", retry.returncode == 0, retry.stderr)
            if retry.returncode != 0:
                return summary()
            landed = wait_for(lambda: w.status(task), lambda status: status == "DONE", 80, last=True)
            check("AC-251 the reviewed commit passes the real Verify and lands", landed == "DONE", w.history(task))
            asked = rows("SELECT count(*) FROM events WHERE kind = 'move' AND json_extract(data, '$.to') IN ('WAIT FOR HUMAN', 'FAILED')")[0][0]
            check("AC-251 no step of it asked a human", asked == 0, asked)
            shown = call(f"{supervisor}/screen")["design_reviews"]
            check("AC-251 the Supervisor screen has nothing left open", shown == [], shown)
            pack = call(f"{supervisor}/settings")["settings"]
            preview = call(f"{supervisor}/surfaces/preview", "POST", pack["charter"]["surfaces"])
            check("AC-250 the signed-in endpoint sizes the landed task from its own merge",
                  preview["sampled"] >= 1 and preview["t2"] == 1, preview)
        finally:
            w.t.cleanup()
    return summary()


if __name__ == "__main__":
    raise SystemExit(main())
