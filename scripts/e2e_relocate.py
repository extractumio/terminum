#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""An installation's state moved to another server (terminum-lifecycle.md AC-297), against private
terminumds and private tmux servers only, with scripts/fake_ssh.py playing the hosts. Server A makes
the state: its own tmux (sessions "main" and "api"), host "devbox" (a private tmux standing for the
host's) with its session "work" attached; then, A stopped, a project holding a pane of each, a task
linked to one, its run, a plan, an unread mark, a Files state and a message. `terminum relocate`
moves it: A's own tmux becomes host "mac"'s, devbox's becomes this machine's own. Server B started on
the result reaches A's tmux as host "mac" and devbox's as its own attached one: it keeps every one of
them under the new keys and restores none of A's sessions into its own tmux. Then A runs again, its
store large enough that a copy lasts a while: a copy is refused without --rehearsal; made with it while
A writes tasks, A keeps every write, its files and a whole store, and answers; made while A starts
again on a cleanly closed store, A keeps its -wal and -shm. The copy refuses to start on A's state
folder, then started beside the running A, for 20 s it reaches no tmux but its own and runs no ssh.

    python3 scripts/e2e_relocate.py      (needs terminumd built: cd terminumd && cargo build)
"""
import json
import os
import sqlite3
import subprocess
import sys
import threading
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from e2e_remote import api  # noqa: E402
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


def bulk(db, mb):
    """About `mb` MB more of the store, in a table of its own: a copy of it lasts a second or two."""
    c = sqlite3.connect(db)
    c.execute("CREATE TABLE IF NOT EXISTS e2e_bulk (b BLOB)")
    c.execute("WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ?) INSERT INTO e2e_bulk SELECT randomblob(2000) FROM n", (mb * 500,))
    c.commit()
    c.close()


def relocating(home, to, *args):
    """A relocation started, not waited for."""
    return subprocess.Popen([BIN, "relocate", "--from", home, "--to", to, *args], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True,
                            env={k: v for k, v in os.environ.items() if not k.startswith("TM_")})


def add_task(t, secret, title):
    st, body = api(t, secret, "/api/tasks", method="POST", body=json.dumps({"title": title}).encode(),
                   headers={"Content-Type": "application/json", "Origin": f"http://127.0.0.1:{t.port}"})
    return st == 200


def source_whole(t):
    """The source's store reads whole and its terminumd answers."""
    return rows(os.path.join(t.app, "kanban.sqlite"), "PRAGMA integrity_check") == ["ok"] and unix_request(t.sock, "GET", "/health")[0] == 200


def busy_copy(a, to, *args):
    """A rehearsal copy of A while A writes tasks: A keeps each write, its folder's files, its store whole, and answers."""
    secret = a.signin()
    before = sorted(os.listdir(a.app))
    made, stop = [], threading.Event()

    def write():
        while not stop.is_set():
            made.append(add_task(a, secret, f"busy {len(made)}"))
    writer = threading.Thread(target=write)
    writer.start()
    try:
        p = relocating(a.home, to, *args)
        out = p.communicate(timeout=300)[0]
    finally:
        stop.set()
        writer.join(60)
    check("AC-297 a rehearsal copy is made from a running source while it writes", p.returncode == 0 and "as a rehearsal copy" in out and len(made) > 1, [out, len(made)])
    kept = rows(os.path.join(a.app, "kanban.sqlite"), "SELECT COUNT(*) FROM tasks WHERE title LIKE 'busy %'")
    check("AC-297 the source keeps every write made during the copy, its store whole, its files as they were, and answers",
          all(made) and kept == [len(made)] and source_whole(a) and sorted(os.listdir(a.app)) == before, [kept, len(made), before, sorted(os.listdir(a.app))])


def inodes(db):
    """The store's -wal and -shm, by their files' identity (None: absent)."""
    return [os.stat(db + x).st_ino if os.path.exists(db + x) else None for x in ("-wal", "-shm")]


def restart_during_copy(a, to):
    """A stopped, its store closed cleanly, a copy started, A started again while it is made: A keeps its -wal and
    -shm and its writes."""
    a.stop()
    db = os.path.join(a.app, "kanban.sqlite")
    rows(db, "SELECT COUNT(*) FROM sqlite_master")  # a store closed cleanly: its last connection takes its -wal and -shm
    check("AC-297 setup: the stopped source's store has no -wal and -shm", inodes(db) == [None, None], os.listdir(a.app))
    p = relocating(a.home, to, "--server", f"local:{SOCK_A}=mac:default", "--server", f"devbox:default=local:{SOCK_H}", "--rehearsal")
    try:
        wait_for(lambda: os.path.exists(os.path.join(os.path.dirname(to), "." + os.path.basename(to) + ".relocating", "state", "kanban.sqlite")), bool, 60, 0.005)
        a.start(keep_tmux=True)
        during = p.poll() is None
        files = inodes(db)
        out = p.communicate(timeout=300)[0]
    finally:
        if p.poll() is None:
            p.kill()
            p.wait()
    check("AC-297 the source's terminumd started again while the copy was made", during and p.returncode == 0, out)
    # the same files, not new ones: a -shm made anew beside a running server is a second wal-index
    kept = inodes(db)
    wrote = add_task(a, a.signin(), "after the copy")
    check("AC-297 the restarted source keeps its -wal and -shm, its later writes and a whole store",
          None not in files and kept == files and wrote
          and rows(db, "SELECT COUNT(*) FROM tasks WHERE title = 'after the copy'") == [1] and source_whole(a), [files, kept, wrote])


def watch(pid, sockets, seconds):
    """What process `pid` and its children did to reach the tmux servers `sockets` or a host, sampled for `seconds`."""
    reached = set()
    end = time.time() + seconds
    while time.time() < end:
        ps = [line.split(None, 2) for line in subprocess.run(["ps", "-A", "-o", "pid=,ppid=,command="], capture_output=True, text=True).stdout.splitlines()]
        ours, grew = {pid}, True
        while grew:
            grew = False
            for p in ps:
                if len(p) == 3 and int(p[1]) in ours and int(p[0]) not in ours:
                    ours.add(int(p[0]))
                    grew = True
                    words = p[2].split()
                    if any(w == "-L" and nxt in sockets for w, nxt in zip(words, words[1:])) or "ssh" in p[2]:
                        reached.add(p[2])
        for s in sockets:
            clients = {int(c) for c in tmux_on(s, "list-clients", "-F", "#{client_pid}").split()}
            reached.update(f"a client of {s}" for c in clients if c in ours)
        time.sleep(0.5)
    return sorted(reached)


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

        # A runs again (B stopped), its store large enough that a copy of it lasts a while: only a rehearsal copy may be taken
        bulk(os.path.join(a.app, "kanban.sqlite"), 250)
        a.start(keep_tmux=True)
        rc, out = relocate(a.home, os.path.join(c.root, "h"), f"--server", f"local:{SOCK_A}=mac:default", "--server", f"devbox:default=local:{SOCK_H}")
        check("AC-297 a running source is refused without --rehearsal, nothing written",
              rc == 1 and "Its terminumd runs: stop it first" in out and not os.path.exists(os.path.join(c.root, "h")), out)
        busy_copy(a, os.path.join(c.root, "h"), "--server", f"local:{SOCK_A}=mac:default", "--server", f"devbox:default=local:{SOCK_H}", "--rehearsal")
        restart_during_copy(a, os.path.join(c.root, "r"))

        # the rehearsal copy started while A runs: its own tmux only, no host, no ssh
        c.home, c.app = os.path.join(c.root, "h"), os.path.join(c.root, "h", "state")
        rehearsal = json.load(open(os.path.join(c.home, "settings.json")))
        c.tmux_socket = adopt(rehearsal["tmux"]["socket"])
        c.env.update(TM_HOME=c.home, TM_APP_DIR=c.app)
        c.env.pop("TM_TMUX_SOCKET", None)
        c.log_path = os.path.join(c.home, "logs", "terminumd.log")
        c.through_fake_ssh(os.path.join(c.root, "nohome"), SOCK_A, os.path.join(c.root, "ssh-pids"))
        try:
            r = subprocess.run([BIN], env={**c.env, "TM_APP_DIR": a.app}, capture_output=True, text=True, timeout=30)
            refused = (r.returncode, r.stderr)
        except subprocess.TimeoutExpired:
            refused = ("it ran", "")
        check("AC-297 a rehearsal copy refuses to start on another installation's state folder, which stays served",
              refused[0] == 2 and "is a rehearsal copy" in refused[1] and "TM_APP_DIR" in refused[1] and unix_request(a.sock, "GET", "/health")[0] == 200, refused)
        c.start()
        reached = watch(c.proc.pid, (SOCK_A, SOCK_H), 20)
        check("AC-297 the rehearsal copy runs on a tmux of its own and, over 20 s beside the running source, attaches no tmux of the source's or of a host and runs no ssh",
              tmux_on(c.tmux_socket, "list-sessions", "-F", "#{session_name}").strip() != "" and not reached
              and not os.path.exists(os.path.join(c.root, "ssh-pids")), [c.tmux_socket, reached, c.log()])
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
