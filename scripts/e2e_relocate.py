#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""An installation's state moved to another server (terminum-lifecycle.md AC-297), against private
terminumds and private tmux servers only, with scripts/fake_ssh.py playing the hosts. Server A makes
the state: its own tmux (sessions "main", made by terminumd some time after it answers, and "api"), host "devbox" (a private tmux standing for the
host's) with its session "work" attached; then, A stopped, a project holding a pane of each, a task
linked to one, its run, a plan, an unread mark, a Files state and a message. `terminum relocate`
moves it: A's own tmux becomes host "mac"'s, devbox's becomes this machine's own. Server B started on
the result reaches A's tmux as host "mac" and devbox's as its own attached one: it keeps every one of
them under the new keys and restores none of A's sessions into its own tmux. Then A runs again, its
store large enough that a copy lasts a while: a copy is refused without --rehearsal; made with it while
A writes tasks, A keeps every write, its files and a whole store, and answers; made while A starts
again on a cleanly closed store, A keeps its -wal and -shm. The copy refuses to start on A's state
folder, then started beside the running A, for 20 s every tmux command it runs (logged by a wrapper)
names its own server and it runs no ssh. Last, an installation is split: a source with project ONE on
host devbox and project TWO on its own tmux becomes the new server's copy (--keep-project ONE, devbox
its own) and the old machine's pruned one (--drop-project ONE --same-machine); a terminumd started on
each at once shows only its own project, task, session and schedule, and runs no tmux command on the
other's server. ONE also worked on the old machine's own tmux: the new copy keeps that as history
(--history old): its finished task says what its run there spent, its message is found by its words,
and the new server runs no ssh and no tmux command for the old machine and restores none of its sessions.

    python3 scripts/e2e_relocate.py      (needs terminumd built: cd terminumd && cargo build)
"""
import json
import os
import re
import shlex
import shutil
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
SOCK_S, SOCK_SH, SOCK_N = own("tm-test-rls"), own("tm-test-rlsh"), own("tm-test-rln")
# A's own tmux becomes host mac's, host devbox's becomes the new server's own
MAP = ("--server", f"local:{SOCK_A}=mac:default", "--server", f"devbox:default=local:{SOCK_H}")


def on_state(t):
    """`t` keeps its state in <home>/state, as an installed terminumd does (relocate reads a home folder)."""
    t.app = os.path.join(t.home, "state")
    t.env["TM_APP_DIR"] = t.app
    return t


def panes(socket, session):
    return [p for p in tmux_on(socket, "list-panes", "-s", "-t", f"={session}", "-F", "#{pane_id}").split()]


def names(socket):
    """The sessions of `socket`'s tmux; none while no server runs there."""
    return tmux_on(socket, "list-sessions", "-F", "#{session_name}").split()


def relocate(home, to, *args):
    p = relocating(home, to, *args)
    out = p.communicate(timeout=300)[0]
    return p.returncode, out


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
    kept, after = rows(os.path.join(a.app, "kanban.sqlite"), "SELECT COUNT(*) FROM tasks WHERE title LIKE 'busy %'"), sorted(os.listdir(a.app))
    own_new = {"links", "mac-id"}      # A's own, made when its host's link comes up: during the copy on a slow machine (TERM-1567)
    check("AC-297 the source keeps every write made during the copy, its store whole, its files as they were, and answers",
          all(made) and kept == [len(made)] and source_whole(a) and set(before) <= set(after) and set(after) - set(before) <= own_new, [kept, len(made), before, after])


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
    p = relocating(a.home, to, *MAP, "--rehearsal")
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
    shutil.rmtree(to, ignore_errors=True)               # a copy of the large store, no longer needed


def tmux_through(t, wrapper, first):
    """`t` runs tmux only through the script `wrapper`, which runs the shell line `first` before the real one."""
    with open(wrapper, "w") as f:
        f.write(f'#!/bin/sh\n{first}\nexec {shlex.quote(shutil.which("tmux"))} "$@"\n')
    os.chmod(wrapper, 0o700)
    t.env["TM_TMUX"] = wrapper


def held_tmux(t):
    """`t`'s first look for sessions waits until the second file returned exists (30 s at most); the first one says it
    waits. terminumd answers before it has looked at its tmux: this keeps it there."""
    held, go = (os.path.join(t.root, n) for n in ("held", "go"))
    tmux_through(t, os.path.join(t.root, "held-tmux"), f'case "$*" in *list-sessions*) if mkdir {shlex.quote(held)} 2>/dev/null; then i=0; '
                 f'while [ ! -e {shlex.quote(go)} ] && [ $i -lt 300 ]; do sleep 0.1; i=$((i+1)); done; fi;; esac')
    return held, go


def logging_tmux(t):
    """`t` runs tmux only through a wrapper that logs each command line first; the log's path."""
    folder, log = os.path.join(t.root, "bin"), os.path.join(t.root, "tmux-commands")
    os.makedirs(folder)
    tmux_through(t, os.path.join(folder, "tmux"), f'printf "%s\\n" "$*" >> {shlex.quote(log)}')
    t.env["PATH"] = folder + os.pathsep + t.env.get("PATH", "")
    return log


def named(log, sockets):
    """The logged tmux commands naming one of `sockets`."""
    lines = open(log).read().splitlines() if os.path.exists(log) else []
    return [line for line in lines if any(w == "-L" and nxt in sockets for w, nxt in zip(line.split(), line.split()[1:]))]

def seed_split(db, k_one, k_two, root):
    """Two projects, each with its pane, a task linked to it, a schedule and a message."""
    c = sqlite3.connect(db)
    for n, (pid, key) in enumerate((("one", k_one), ("two", k_two))):
        word = pid.upper()
        c.execute("INSERT INTO projects (id, name, color, dir, place, prefix) VALUES (?, ?, 1, ?, ?, ?)", (pid, f"{word} site", root, n + 1, word))
        c.execute("INSERT INTO project_members (project, pane_key, place) VALUES (?, ?, 0)", (pid, key))
        c.execute("INSERT INTO tasks (id, number, project, status, severity, rank, owner, updated_at, title, body, session_key) "
                  "VALUES (?, ?, ?, 'TODO', 'P2', 1, 'human', 1, ?, '', ?)", (f"t-{pid}", 9100 + n, pid, f"{word} task", key))
        c.execute("INSERT INTO schedules (id, number, project, title, body, severity, agent_id, cron, budget_seconds, last_due, author, created_at, updated_at) "
                  "VALUES (?, ?, ?, ?, 'b', 'P2', 'a', '0 3 1 1 *', 60, 0, 'human', 1, 1)", (f"s-{pid}", 9200 + n, pid, f"{word} nightly"))
        c.execute("INSERT INTO messages (at, sender, via, pane, host, cwd, project, text) VALUES (1, 'human', 'page', ?, 'local', ?, ?, ?)", (key, root, pid, f"{word} typed"))
    c.commit()
    c.close()


def seed_history(db, k_old, root):
    """ONE's past work on the old machine's own tmux: a member pane, a finished task whose closed run there spent
    tokens, a message and an input."""
    c = sqlite3.connect(db)
    c.execute("INSERT INTO project_members (project, pane_key, place) VALUES ('one', ?, 1)", (k_old,))
    c.execute("INSERT INTO tasks (id, number, project, status, severity, rank, owner, updated_at, title, body) "
              "VALUES ('t-old', 9300, 'one', 'DONE', 'P2', 2, 'human', ?, 'ONE done there', '')", (int(time.time()),))
    c.execute("INSERT INTO runs (id, task, agent_id, kind, command, folder, state, pane_key, project) VALUES ('r-old', 't-old', 'a', 'claude', 'claude', ?, 'closed', ?, 'one')", (root, k_old))
    c.execute("INSERT INTO run_tasks (run, task) VALUES ('r-old', 't-old')")
    c.execute("INSERT INTO usage (run, agent_id, at, input, output, cache_write, cache_read) VALUES ('r-old', 'a', 1, 4321, 10, 0, 0)")
    c.execute("INSERT INTO messages (at, sender, via, pane, host, cwd, project, text) VALUES (1, 'human', 'page', ?, 'local', ?, 'one', 'onehistword typed')", (k_old, root))
    c.execute("INSERT INTO inputs (at, ended, sender, component, kind, text, bytes, pane, machine, project, version) VALUES (1, 1, 'human', 'page', 'keys', 'ls', 2, ?, 'm', 'one', 'v')", (k_old,))
    c.commit()
    c.close()


def shown(t):
    """What `t`'s page shows: its projects' ids and panes, its tasks' and schedules' titles."""
    secret = t.signin()
    ws = t.page(secret)
    try:
        projects = ws.until(lambda m: m["t"] == "projects", 20)
    finally:
        ws.close()
    tasks, schedules = api(t, secret, "/api/tasks")[1], api(t, secret, "/api/schedules")[1]
    return projects, json.dumps(tasks), json.dumps(schedules)


def split():
    """One installation becomes two: the new server keeps ONE, the old machine drops it."""
    s = on_state(Terminumd(free_port(), SOCK_S, settings={"tmux": {"socket": SOCK_S}}))
    n = Terminumd(free_port(), SOCK_N)
    try:
        end_tmux(SOCK_SH)
        tmux_on(SOCK_SH, "-f", "/dev/null", "new-session", "-d", "-s", "ones", "-c", s.root)
        s.through_fake_ssh(os.path.join(s.root, "hosthome"), SOCK_SH, os.path.join(s.root, "ssh-pids"))
        os.makedirs(os.path.join(s.root, "hosthome"))
        s.start()
        tmux_on(SOCK_S, "new-session", "-d", "-s", "twos", "-c", s.root)
        tmux_on(SOCK_S, "new-session", "-d", "-s", "oneold", "-c", s.root)
        st, body = unix_request(s.sock, "POST", "/hosts/add", {"name": "devbox", "recipe": "alex@devbox.example"})
        ws = s.page()
        ws.send({"t": "addtmux", "server": "devbox:default", "sessions": ["ones"]})
        ws.until(lambda m: m["t"] in ("tmuxadded", "error"), 10)
        ws.close()
        k_one, k_two = f"tmux:devbox:default:{panes(SOCK_SH, 'ones')[0]}", f"tmux:local:{SOCK_S}:{panes(SOCK_S, 'twos')[0]}"
        s.stop()
        k_old = f"tmux:local:{SOCK_S}:{panes(SOCK_S, 'oneold')[0]}"
        seed_split(os.path.join(s.app, "kanban.sqlite"), k_one, k_two, s.root)
        seed_history(os.path.join(s.app, "kanban.sqlite"), k_old, s.root)
        new, old = os.path.join(n.root, "h"), os.path.join(s.root, "pruned")
        rc1, out1 = relocate(s.home, new, "--keep-project", "ONE", "--server", f"devbox:default=local:{SOCK_SH}", "--history", "old")
        rc2, out2 = relocate(s.home, old, "--drop-project", "ONE", "--same-machine", "--drop", "devbox")
        check("AC-297 split: both copies are made and say per project what was kept and removed",
              st == 200 and rc1 == 0 and rc2 == 0 and "project ONE: " in out1 and "project TWO: " in out1 and "2 tasks removed" in out2, [body, out1, out2])
        check("AC-297 history: the new copy says it kept ONE's run, usage, message and input of the old machine and lost none",
              all(re.search(rf"(: |, ){w}(,|$)", out1, re.M) for w in ("1 runs kept", "1 runs' usage rows kept", "2 messages kept", "1 inputs kept")) and " lost" not in out1, out1)
        n.home, n.app = new, os.path.join(new, "state")
        s.home, s.app = old, os.path.join(old, "state")
        for t in (n, s):
            t.env.update(TM_HOME=t.home, TM_APP_DIR=t.app)
            t.log_path = os.path.join(t.home, "logs", "terminumd.log")
        s.through_fake_ssh(os.path.join(s.root, "hosthome"), SOCK_SH, os.path.join(s.root, "ssh-pids-after"))
        logs = {t: logging_tmux(t) for t in (n, s)}
        n.through_fake_ssh(os.path.join(n.root, "hosthome"), SOCK_SH, os.path.join(n.root, "ssh-pids-new"))
        os.makedirs(os.path.join(n.root, "hosthome"))
        n.start()
        s.start(keep_tmux=True)
        k_new = k_one.replace("tmux:devbox:default:", f"tmux:local:{SOCK_SH}:")
        for t, mine, other, key in ((n, "one", "two", k_new), (s, "two", "one", k_two)):
            projects, tasks, schedules = shown(t)
            ids = sorted(p["id"] for p in projects["items"] if p["id"] != "default")
            word, gone = mine.upper(), other.upper()
            check(f"AC-297 split: the {'new server' if t is n else 'pruned old machine'} shows only project {word}, its task, session and schedule",
                  ids == [mine] and key in json.dumps(projects) and f"{word} task" in tasks and f"{gone} task" not in tasks
                  and f"{word} nightly" in schedules and f"{gone} nightly" not in schedules, [ids, projects, tasks[:400], schedules[:400]])
        secret = n.signin()
        board = api(n, secret, "/api/tasks?status=DONE")[1]
        done = [t for t in board.get("tasks") or [] if t["name"] == "ONE done there"]
        found = api(n, secret, "/api/messages?q=onehistword")[1].get("items", [])
        k_hist = k_old.replace(f"tmux:local:{SOCK_S}:", f"tmux:old:{SOCK_S}:")
        check("AC-297 history: the new server's card says what ONE's run on the old machine spent, and the search finds its message",
              len(done) == 1 and done[0].get("spent", {}).get("input") == 4321 and [m.get("key") for m in found] == [k_hist], [done, found, json.dumps(board)[:600]])
        time.sleep(10)
        own = names(n.tmux_socket)
        check("AC-297 history: the new server restores none of the old machine's sessions and reaches no host over ssh",
              not {"oneold", "twos"} & set(own) and not os.path.exists(os.path.join(n.root, "ssh-pids-new")), [own, n.log()])
        for t, foreign in ((n, SOCK_S), (s, SOCK_SH)):
            check(f"AC-297 split: the {'new server' if t is n else 'pruned old machine'} runs no tmux command on the other's server",
                  not named(logs[t], (foreign,)), named(logs[t], (foreign,))[:5])
        check("AC-297 split: the pruned copy runs no ssh to the dropped host", not os.path.exists(os.path.join(s.root, "ssh-pids-after")), s.log())
    finally:
        for t in (s, n):
            t.cleanup()
        end_tmux(SOCK_SH)


def main():
    a = on_state(Terminumd(free_port(), SOCK_A, settings={"tmux": {"socket": SOCK_A}}))
    b = Terminumd(free_port(), SOCK_B)
    c = Terminumd(free_port(), "")
    ends = [a, b, c]
    held, go = held_tmux(a)
    release = threading.Timer(1, lambda: open(go, "w").close())   # past the moment a session not waiting for "main" would be made
    try:
        end_tmux(SOCK_H)
        tmux_on(SOCK_H, "-f", "/dev/null", "new-session", "-d", "-s", "work", "-c", a.root)
        a.through_fake_ssh(os.path.join(a.root, "hosthome"), SOCK_H, os.path.join(a.root, "ssh-pids"))
        os.makedirs(os.path.join(a.root, "hosthome"))
        a.start()
        early = [wait_for(lambda: os.path.exists(held), bool, 20, last=True), names(SOCK_A)]
        release.start()
        # A makes "main" only where no tmux server runs: "api" made before it would be the server's first, and "main" never come
        first = wait_for(lambda: names(SOCK_A), bool, 20, last=True)
        check("AC-297 setup: A answers before it has looked at its tmux, then makes its own main", early == [True, []] and first == ["main"], [early, first])
        tmux_on(SOCK_A, "new-session", "-d", "-s", "api", "-c", a.root)
        st, body = unix_request(a.sock, "POST", "/hosts/add", {"name": "devbox", "recipe": "alex@devbox.example"})
        check("AC-297 setup: A has host devbox", st == 200, body)
        ws = a.page()
        ws.send({"t": "addtmux", "server": "devbox:default", "sessions": ["work"]})
        ws.until(lambda m: m["t"] in ("tmuxadded", "error"), 10)
        layout = os.path.join(a.app, "layout.json")

        def whole(v):
            return {"main", "api"} <= {s["name"] for s in v.get("sessions", [])} and "work" in [s["name"] for s in v.get("servers", {}).get("devbox:default", {}).get("sessions", [])]
        saved = wait_for(lambda: json.load(open(layout)) if os.path.exists(layout) else {}, whole, 20, 0.5, last=True)
        check("AC-297 setup: A's checkpoint holds its own sessions and devbox's", whole(saved), saved)
        k_api, k_work = f"tmux:local:{SOCK_A}:{panes(SOCK_A, 'api')[0]}", f"tmux:devbox:default:{panes(SOCK_H, 'work')[0]}"
        ident_a = tmux_on(SOCK_A, "show", "-sv", "@terminum-id").strip()
        a.stop()
        seed(os.path.join(a.app, "kanban.sqlite"), k_api, k_work, a.root)
        # the working run's pane carries its mark, as a Dispatcher run's does: an unmarked one is no longer its run's (AC-125)
        tmux_on(SOCK_A, "set-option", "-p", "-t", k_api.rsplit(":", 1)[1], "@terminum-run", "r-reloc")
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
        rc, out = relocate(a.home, new_home, *MAP)
        check("AC-297 relocate moves the stopped state and says its counts and the sign-in", rc == 0 and "project_members.pane_key: 2 rewritten" in out
              and "Sign in again" in out and "signins.json" in out, out)
        said = re.search(r"host mac lists the old machine's sessions: (.*), as layout.json names them; one made or renamed", out)
        check("AC-297 relocate names the old machine's sessions it lists and says which may be missing", said and {"main", "api"} <= set(json.loads(f"[{said[1]}]")), out)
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
        own_sessions = names(SOCK_B)
        check("AC-297 B's own tmux restores no session of A", "api" not in own_sessions, own_sessions)
        b.stop()

        # A runs again (B stopped), its store large enough that a copy of it lasts a while: only a rehearsal copy may be taken
        bulk(os.path.join(a.app, "kanban.sqlite"), 250)
        a.start(keep_tmux=True)
        rc, out = relocate(a.home, os.path.join(c.root, "h"), *MAP)
        check("AC-297 a running source is refused without --rehearsal, nothing written",
              rc == 1 and "Its terminumd runs: stop it first" in out and not os.path.exists(os.path.join(c.root, "h")), out)
        busy_copy(a, os.path.join(c.root, "h"), *MAP, "--rehearsal")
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
        commands = logging_tmux(c)
        c.start()
        time.sleep(20)
        reached = named(commands, (SOCK_A, SOCK_H))
        check("AC-297 the rehearsal copy runs on a tmux of its own and, over 20 s beside the running source, runs no tmux command on the source's or a host's server and no ssh",
              names(c.tmux_socket) and named(commands, (c.tmux_socket,)) and not reached
              and not os.path.exists(os.path.join(c.root, "ssh-pids")), [c.tmux_socket, reached, c.log()])
        cdb = os.path.join(c.app, "kanban.sqlite")
        check("AC-297 the rehearsal copy holds no open run and no project with Auto-Dispatcher on",
              set(rows(cdb, "SELECT state FROM runs")) <= {"left", "closed"} and rows(cdb, "SELECT COUNT(*) FROM projects WHERE auto_on = 1") == [0], rows(cdb, "SELECT state FROM runs"))
    finally:
        release.cancel()
        open(go, "w").close()                          # a run that ended before the release leaves no wrapper waiting
        for t in ends:
            t.cleanup()
        end_tmux(SOCK_H)
    split()
    return summary()


if __name__ == "__main__":
    sys.exit(main())
