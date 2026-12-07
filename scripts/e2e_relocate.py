#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""An installation's state moved to another server (terminum-lifecycle.md AC-297), against private
terminumds and private tmux servers only, with scripts/fake_ssh.py playing the hosts. Server A makes
the state: its own tmux (sessions "main" and "api"), host "devbox" (a private tmux standing for the
host's) with its session "work" attached; then, A stopped, a project holding a pane of each, a task
linked to one, its run, a plan, an unread mark, a Files state and a message. `terminum relocate`
moves it: A's own tmux becomes host "mac"'s, devbox's becomes this machine's own. Server B started on
the result reaches A's tmux as host "mac" and devbox's as its own attached one: it keeps every one of
them under the new keys and restores none of A's sessions into its own tmux. Then A runs again: a copy
is refused without --rehearsal, made with it, and started: it reaches no tmux but its own and runs
no ssh.

    python3 scripts/e2e_relocate.py      (needs terminumd built: cd terminumd && cargo build)
"""
import json
import os
import sqlite3
import subprocess
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from e2e_ws import BIN, Terminumd, check, end_tmux, summary, tmux_on, unix_request, wait_for  # noqa: E402
from testrun import adopt, free_port, own  # noqa: E402

SOCK_A, SOCK_B, SOCK_H = own("tm-test-rla"), own("tm-test-rlb"), own("tm-test-rlh")


def on_state(t):
    """`t` keeps its state in <home>/state, as an installed terminumd does (relocate reads a home folder)."""
    t.app = os.path.join(t.home, "state")
    t.env["TM_APP_DIR"] = t.app
    return t


def panes(socket, session):
    return [p for p in tmux_on(socket, "list-panes", "-s", "-t", f"={session}", "-F", "#{pane_id}").split()]


def relocate(home, to, *args):
    r = subprocess.run([BIN, "relocate", "--from", home, "--to", to, *args], capture_output=True, text=True, timeout=60,
                       env={k: v for k, v in os.environ.items() if not k.startswith("TM_")})
    return r.returncode, r.stdout + r.stderr


def seed(db, k_api, k_work, root):
    """What a user's day leaves, written while A is stopped: a project of both panes, a task linked to one, its run, a message."""
    c = sqlite3.connect(db)
    c.execute("INSERT INTO projects (id, name, color, dir, place) VALUES ('api', 'api', 1, ?, 1)", (root,))
    for i, k in enumerate((k_api, k_work)):
        c.execute("INSERT INTO project_members (project, pane_key, place) VALUES ('api', ?, ?)", (k, i))
    c.execute("INSERT INTO tasks (id, number, project, status, severity, rank, owner, updated_at, title, body, session_key) "
              "VALUES ('t-reloc', 9001, 'api', 'IN PROGRESS', 'P2', 1, 'human', 1, 'Linked', 'see ' || ?, ?)", (k_api, k_api))
    c.execute("INSERT INTO runs (id, task, agent_id, kind, command, folder, state, pane_key, project) "
              "VALUES ('r-reloc', 't-reloc', 'a', 'claude', 'claude', ?, 'working', ?, 'api')", (root, k_api))
    c.execute("INSERT INTO run_tasks (run, task) VALUES ('r-reloc', 't-reloc')")
    c.execute("INSERT INTO messages (at, sender, via, pane, host, cwd, text) VALUES (1, 'human', 'page', ?, 'local', ?, 'make test')", (k_api, root))
    c.commit()
    c.close()


def rows(db, q):
    c = sqlite3.connect(db)
    try:
        return [r[0] for r in c.execute(q)]
    finally:
        c.close()


def main():
    a = on_state(Terminumd(free_port(), SOCK_A, settings={"tmux": {"socket": SOCK_A}}))
    b = Terminumd(free_port(), SOCK_B)
    c = Terminumd(free_port(), "")
    ends = [a, b, c]
    try:
        end_tmux(SOCK_H)
        tmux_on(SOCK_H, "-f", "/dev/null", "new-session", "-d", "-s", "work", "-c", a.root)
        a.through_fake_ssh(os.path.join(a.root, "hosthome"), SOCK_H, os.path.join(a.root, "ssh-pids"))
        os.makedirs(os.path.join(a.root, "hosthome"))
        a.start()
        tmux_on(SOCK_A, "new-session", "-d", "-s", "api", "-c", a.root)
        st, body = unix_request(a.sock, "POST", "/hosts/add", {"name": "devbox", "recipe": "alex@devbox.example"})
        check("AC-297 setup: A has host devbox", st == 200, body)
        ws = a.page()
        ws.send({"t": "addtmux", "server": "devbox:default", "sessions": ["work"]})
        ws.until(lambda m: m["t"] in ("tmuxadded", "error"), 10)
        layout = os.path.join(a.app, "layout.json")
        saved = wait_for(lambda: json.load(open(layout)) if os.path.exists(layout) else {},
                         lambda v: "devbox:default" in v.get("servers", {}) and {"main", "api"} <= {s["name"] for s in v.get("sessions", [])}, 20, 0.5, last=True)
        check("AC-297 setup: A's checkpoint holds its own sessions and devbox's", saved and "devbox:default" in saved.get("servers", {}), saved)
        k_api, k_work = f"tmux:local:{SOCK_A}:{panes(SOCK_A, 'api')[0]}", f"tmux:devbox:default:{panes(SOCK_H, 'work')[0]}"
        ident_a = tmux_on(SOCK_A, "show", "-sv", "@terminum-id").strip()
        a.stop()
        seed(os.path.join(a.app, "kanban.sqlite"), k_api, k_work, a.root)
        now = int(time.time())
        plan = {"agent": "claude", "session": "s1", "items": [{"id": "1", "text": "Fix it", "status": "in_progress"}], "source": "tool", "incomplete": False,
                "title": None, "doing": None, "eta_at": None, "eta_given": None, "updated": now, "turn_started": None, "reminded_at": None}
        for name, v in (("plans.json", {"version": 1, "current": {k_api: plan}, "archived": [], "servers": {}}),
                        ("unread.json", {"unread": [k_api], "servers": {}}),
                        ("workspaces.json", {"version": 1, "panes": {k_api: {"rev": 3, "root": a.root, "expanded": [a.root], "updated": now}}})):
            with open(os.path.join(a.app, name), "w") as f:
                json.dump(v, f)
        with open(os.path.join(a.app, "signins.json"), "w") as f:
            json.dump({"sessions": []}, f)

        new_home = os.path.join(b.root, "h")
        rc, out = relocate(a.home, new_home, "--server", f"local:{SOCK_A}=mac:default", "--server", f"devbox:default=local:{SOCK_H}")
        check("AC-297 relocate moves the stopped state and says its counts and the sign-in", rc == 0 and "project_members.pane_key: 2 rewritten" in out
              and "Sign in again" in out and "signins.json" in out, out)
        k_mac, k_here = k_api.replace(f"tmux:local:{SOCK_A}:", "tmux:mac:default:"), k_work.replace("tmux:devbox:default:", f"tmux:local:{SOCK_H}:")
        settings_path = os.path.join(new_home, "settings.json")
        moved = json.load(open(settings_path))
        check("AC-297 host mac is added off with the old machine's sessions to show; devbox's are attached here",
              moved["hosts"].get("mac", {}).get("off") is True and {"main", "api"} <= set(moved["hosts"]["mac"].get("attach", []))
              and "devbox" not in moved["hosts"] and "work" in moved.get("attach", {}).get(SOCK_H, []), moved)
        moved["hosts"]["mac"]["off"] = False              # the user checks its ssh line and turns it on
        with open(settings_path, "w") as f:
            json.dump(moved, f)

        b.home, b.app = new_home, os.path.join(new_home, "state")
        b.env.update(TM_HOME=b.home, TM_APP_DIR=b.app)
        b.log_path = os.path.join(b.home, "logs", "terminumd.log")
        b.through_fake_ssh(os.path.join(b.root, "machome"), SOCK_A, os.path.join(b.root, "ssh-pids"))
        os.makedirs(os.path.join(b.root, "machome"))
        b.start()
        db = os.path.join(b.app, "kanban.sqlite")
        listed = wait_for(lambda: rows(db, "SELECT start || ' ' || terminum_id FROM servers"),
                          lambda v: f"tmux:mac:default: {ident_a}" in v and any(x.startswith(f"tmux:local:{SOCK_H}:") for x in v), 30, 0.5, last=True)
        check("AC-297 B reaches A's tmux as host mac with its identity, and devbox's as its own", listed and f"tmux:mac:default: {ident_a}" in listed, [listed, b.log()])
        time.sleep(3)                                  # what a server started anew would drop, it drops on its first walks
        check("AC-297 B keeps both panes in project api under their new keys",
              sorted(rows(db, "SELECT pane_key FROM project_members WHERE project = 'api'")) == sorted([k_mac, k_here]), rows(db, "SELECT pane_key FROM project_members"))
        check("AC-297 the task's link, its run and the message follow the pane",
              rows(db, "SELECT session_key FROM tasks WHERE id = 't-reloc'") == [k_mac] and rows(db, "SELECT pane_key FROM runs WHERE id = 'r-reloc'") == [k_mac]
              and rows(db, "SELECT host || ' ' || pane FROM messages") == [f"mac {k_mac}"],
              [rows(db, "SELECT session_key FROM tasks WHERE id = 't-reloc'"), rows(db, "SELECT pane_key || ' ' || state FROM runs"), rows(db, "SELECT host || ' ' || pane FROM messages")])
        plans, unread = json.load(open(os.path.join(b.app, "plans.json"))), json.load(open(os.path.join(b.app, "unread.json")))
        files = json.load(open(os.path.join(b.app, "workspaces.json")))
        check("AC-297 its plan, unread mark and Files state are B's under the new key",
              k_mac in plans["current"] and k_mac in unread["unread"] and files["panes"].get(k_mac, {}).get("root") == a.root, [plans, unread, files["panes"].keys()])
        own_sessions = tmux_on(SOCK_B, "list-sessions", "-F", "#{session_name}").split()
        check("AC-297 B's own tmux restores no session of A", "api" not in own_sessions, own_sessions)
        b.stop()

        # A runs again (B stopped): only a rehearsal copy may be taken
        a.start(keep_tmux=True)
        rc, out = relocate(a.home, os.path.join(c.root, "h"), f"--server", f"local:{SOCK_A}=mac:default", "--server", f"devbox:default=local:{SOCK_H}")
        check("AC-297 a running source is refused without --rehearsal, nothing written",
              rc == 1 and "Its terminumd runs: stop it first" in out and not os.path.exists(os.path.join(c.root, "h")), out)
        rc, out = relocate(a.home, os.path.join(c.root, "h"), "--server", f"local:{SOCK_A}=mac:default", "--server", f"devbox:default=local:{SOCK_H}", "--rehearsal")
        check("AC-297 a rehearsal copy is made from a running source", rc == 0 and "as a rehearsal copy" in out, out)
        a.stop()

        # the rehearsal copy started: its own tmux only, no host, no ssh
        c.home, c.app = os.path.join(c.root, "h"), os.path.join(c.root, "h", "state")
        rehearsal = json.load(open(os.path.join(c.home, "settings.json")))
        c.tmux_socket = adopt(rehearsal["tmux"]["socket"])
        c.env.update(TM_HOME=c.home, TM_APP_DIR=c.app)
        c.env.pop("TM_TMUX_SOCKET", None)
        c.log_path = os.path.join(c.home, "logs", "terminumd.log")
        c.through_fake_ssh(os.path.join(c.root, "nohome"), SOCK_A, os.path.join(c.root, "ssh-pids"))
        clients = {s: tmux_on(s, "list-clients").strip() for s in (SOCK_A, SOCK_H)}
        c.start()
        time.sleep(4)
        check("AC-297 the rehearsal copy runs on a tmux of its own, reaches no other and runs no ssh",
              tmux_on(c.tmux_socket, "list-sessions", "-F", "#{session_name}").strip() != ""
              and {s: tmux_on(s, "list-clients").strip() for s in (SOCK_A, SOCK_H)} == clients
              and not os.path.exists(os.path.join(c.root, "ssh-pids")), [c.tmux_socket, clients, c.log()])
        cdb = os.path.join(c.app, "kanban.sqlite")
        check("AC-297 the rehearsal copy holds no open run and no project with Auto-Dispatcher on",
              set(rows(cdb, "SELECT state FROM runs")) <= {"left", "closed"} and rows(cdb, "SELECT COUNT(*) FROM projects WHERE auto_on = 1") == [0], rows(cdb, "SELECT state FROM runs"))
    finally:
        for t in ends:
            t.cleanup()
        end_tmux(SOCK_H)
    return summary()


if __name__ == "__main__":
    sys.exit(main())
