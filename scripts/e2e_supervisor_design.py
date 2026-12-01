#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""AC-251: real Verify returns an unreviewed contract; a recorded architecture review lets the same commit land."""
from contextlib import closing
import json
from pathlib import Path
import shlex
import sqlite3
import subprocess
import tempfile

from e2e_integration import World, tmux
from e2e_ws import check, summary, wait_for
from testrun import short_tmp


def main():
    with tempfile.TemporaryDirectory(prefix="tm-design-", dir=short_tmp()) as work:
        w = World(work)

        def call(path, method="GET", body=None):
            status, result = w.call(path, method, body)
            assert status == 200, (path, status, result)
            return result

        try:
            w.start()
            w.setup()
            path = f"/api/task-projects/{w.project}"
            supervisor = f"{path}/supervisor"
            call(f"{path}/integration", "PUT", {
                "on": True, "verify": shlex.join([w.cli, "integration", "verify-review"]),
            })
            settings = call(f"{supervisor}/settings")
            pack = settings["settings"]
            pack["charter"]["surfaces"]["t2"] = ["contract.txt"]
            call(f"{supervisor}/settings", "PUT", {"revision": settings["revision"], "settings": pack})
            call(supervisor, "PUT", {"enabled": True})
            task = w.task("contract")
            sha = w.queue(task, "contract")
            red = wait_for(lambda: w.history(task), lambda history: "returned: red check" in history, 45, last=True)
            check("AC-251 the CLI returns the unreviewed contract and leaves a review comment",
                  "T2 Verify needs an architecture review" in red and "status 73" in red, red)
            with closing(sqlite3.connect(Path(w.t.app, "kanban.sqlite"))) as db, db:
                rounds = db.execute("SELECT count(*) FROM supervisor_rounds").fetchone()[0]
                check("AC-251 the Supervisor starts no review round of its own", rounds == 0, rounds)
                # the architecture review a reviewer records with record_design_review (cargo test design_gates)
                db.execute("""INSERT INTO supervisor_design_records (task, role, author, tier, scope, verdict, record, at)
                    SELECT g.task, 'architecture', 'human', g.tier, g.scope, 'approved', ?2, unixepoch()
                    FROM supervisor_design_gates g JOIN tasks t ON t.id = g.task WHERE t.slug = ?1""",
                           (task, json.dumps({"role": "architecture", "verdict": "approved",
                                              "compatibility": "Clients still use it.", "rejected_advice": "None"})))
            current = w.get(task)
            if not current.get("session"):
                call(f"/api/tasks/{task}/run", "POST", {"agent": w.agent})
            key = wait_for(lambda: (w.get(task).get("session") or {}).get("key"), bool, 30, last=True)
            pane = key.rsplit(":", 1)[1]
            env = {**w.t.env, "TMUX_PANE": pane, "TMUX": tmux("display", "-p", "#{socket_path},#{pid},0").strip()}
            retry = subprocess.run([w.cli, "integration", "queue", task, "--commit", sha,
                                    "--result-file", str(Path(work, "result-contract.md"))],
                                   env=env, capture_output=True, text=True, timeout=20)
            check("AC-251 the identical commit can be requeued after review", retry.returncode == 0, retry.stderr)
            if retry.returncode != 0:
                return summary()
            landed = wait_for(lambda: w.status(task), lambda status: status == "DONE", 80, last=True)
            check("AC-251 the reviewed commit passes the real Verify and lands", landed == "DONE", w.history(task))
            preview = call(f"{supervisor}/surfaces/preview", "POST", pack["charter"]["surfaces"])
            check("AC-250 the signed-in endpoint sizes the landed task from its own merge",
                  preview["sampled"] == 1 and preview["without_diff"] == 0 and preview["t2"] == 1, preview)
        finally:
            w.t.cleanup()
    return summary()


if __name__ == "__main__":
    raise SystemExit(main())
