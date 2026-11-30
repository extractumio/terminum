#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""Sessions of the user's own tmux attached by name (terminum.md AC-89), at the page's
protocol, against a private terminumd. "The user's own tmux" is a second private server
(`-L tm-test-own`), never the user's: attach, a session that does not run yet, sized on
opening as any pane, two servers with the same window ids, a new window there, detach, the
start of one that does not run.

    python3 scripts/e2e_attach.py      (needs terminumd built: cd terminumd && cargo build)
"""
import json
import os
import subprocess
import sys
import tempfile
import time
from functools import partial

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from e2e_ws import Terminumd, check, end_tmux, summary, tmux_on, unix_request, wait_for, wait_layout  # noqa: E402
from testrun import free_port, own, short_tmp  # noqa: E402

PORT, SOCKET, OWN = free_port(), own("tm-test-att"), own("tm-test-own")
tmux = partial(tmux_on, SOCKET)
own = partial(tmux_on, OWN)


def group(groups, label):
    return next((g for g in groups or [] if g.get("attached") == OWN and g["label"] == label), None)


def size_of(run, pane):
    return run("display", "-p", "-t", pane, "#{window_width}x#{window_height} #{window-size}")


def start_fresh(ws, own, home, said):
    """The [+] of group "fresh" (AC-89), one second after any other new (sessions.rs NEW_EVERY)."""
    time.sleep(1.1)
    ws.send({"t": "new", "group": f"local:{OWN}/fresh"})
    made = ws.until(lambda m: m["t"] == "created" or m["t"] == "error" and "sid" not in m, 5)   # not the shown pane's news
    listed = wait_layout(ws, lambda gs: (x := group(gs, "fresh")) and x["items"], 8)
    cwd = own("display", "-p", "-t", "=fresh:", "#{pane_current_path}").strip()
    check(said, made and made["t"] == "created" and listed and os.path.realpath(cwd) == os.path.realpath(home), [made, cwd])


def main():
    work = tempfile.mkdtemp(prefix="tma-", dir=short_tmp())
    own("-f", "/dev/null", "new-session", "-d", "-s", "work", "-c", work, "-x", "90", "-y", "30")
    # its home: the user's tmux it starts (AC-89's [+]) reads the user's config from there, never the real one
    t = Terminumd(PORT, SOCKET, env={"DISPLAY": ":tm-test", "HOME": work})
    os.makedirs(t.home)
    with open(os.path.join(t.home, "settings.json"), "w") as f:   # no restore (AC-15): the user's tmux killed stays gone
        json.dump({"dispatcher": {"usageCommands": {"claude": "", "codex": ""}}, "restore": False}, f)
    try:
        t.start()
        ws = t.page()
        wait_layout(ws, lambda gs: any(g["label"] == "main" for g in gs))
        # a session tmux destroys with its last client is told apart in the choices; it lives
        # only while a client holds it (a control client here, standing for the user's terminal)
        own("new-session", "-d", "-s", "scratch", "-c", work)
        holder = subprocess.Popen(["tmux", "-L", OWN, "-C", "attach", "-t", "=scratch"], stdin=subprocess.PIPE, stdout=subprocess.DEVNULL)
        wait_for(lambda: own("list-clients", "-t", "=scratch"), bool)   # held before it may go with its last client
        own("set-option", "-t", "scratch", "destroy-unattached", "on")
        ws.send({"t": "tmuxsessions", "server": f"local:{OWN}"})
        offer = ws.until(lambda m: m["t"] == "tmuxsessions", 5)
        holder.stdin.close()
        holder.wait(5)
        check("AC-89 the choices name the running sessions and those tmux destroys with their last client",
              offer and sorted(offer["names"]) == ["scratch", "work"] and offer["ends"] == ["scratch"], offer)

        ws.send({"t": "addtmux", "server": f"local:{OWN}", "sessions": ["work"]})
        added = ws.until(lambda m: m["t"] in ("tmuxadded", "error"), 5)
        groups = wait_layout(ws, lambda gs: (g := group(gs, "work")) and g["items"])
        g = group(groups, "work")
        check("AC-89 a session of the user's tmux is attached by name and listed with its panes",
              added and added["t"] == "tmuxadded" and g and g["where"] == f"tmux -L {OWN}" and g["wid"] == f"local:{OWN}/work"
              and g["items"][0]["id"].startswith(f"tmux:local:{OWN}:%"), added)
        saved = json.load(open(os.path.join(t.home, "settings.json")))
        check("AC-89 the attached session is kept in settings.json", saved.get("attach") == {OWN: ["work"]}, saved)
        check("AC-89 the attach command is the user's own", g and g["attach"] == f"tmux -L {OWN} attach -t '=work'", g and g["attach"])
        check("AC-89 terminum's own sessions are still listed apart", any(x["label"] == "main" and not x.get("attached") for x in groups))
        env = own("show-environment", "-t", "work", "DISPLAY").strip()
        check("AC-89 attaching leaves the session's environment as it was (no update-environment)", ":tm-test" not in env, env)

        ws.send({"t": "addtmux", "server": f"local:{OWN}", "sessions": ["work"]})
        dup = ws.until(lambda m: m["t"] == "error", 5)
        ws.send({"t": "addtmux", "server": f"local:{SOCKET}", "sessions": ["main"]})
        mine = ws.until(lambda m: m["t"] == "error", 5)
        check("AC-89 a session attached twice, or one of terminum's own server, is refused",
              dup and "attached already" in dup["msg"] and mine and "terminum's own tmux" in mine["msg"], [dup, mine])

        ws.send({"t": "addtmux", "server": f"local:{OWN}", "sessions": ["later"]})
        groups = wait_layout(ws, lambda gs: group(gs, "later"))
        later = group(groups, "later")
        check("AC-89 a named session that does not run shows as a group that says so",
              later and later["state"] == "absent" and "not running" in later["why"] and later["items"] == [], later)
        own("new-session", "-d", "-s", "later", "-c", work)
        groups = wait_layout(ws, lambda gs: (x := group(gs, "later")) and x["items"], 8)
        check("AC-89 it attaches once it starts", group(groups, "later") is not None and group(groups, "later").get("state") != "absent")

        # sizing: opening sizes the user's window as any pane, and only that window
        main_pane = next(x for x in groups if x["label"] == "main")["items"][0]["id"]
        ws.send({"t": "sub", "id": main_pane})
        ws.send({"t": "size", "cols": 80, "rows": 24, "typing": False})
        ws.until(lambda m: m["t"] == "sized", 5)
        work_pane = g["items"][0]["id"]
        before = size_of(own, "work:")
        ws.send({"t": "sub", "id": work_pane})
        ws.until(lambda m: m["t"] == "screen", 5)
        opened = ws.until(lambda m: m["t"] == "sized", 5)
        check("AC-89 opening a session of the user's tmux sizes it as any pane (window-size manual)",
              opened and not before.startswith("80x24 manual") and size_of(own, "work:").startswith("80x24 manual"), [before, size_of(own, "work:")])
        ws.send({"t": "size", "cols": 100, "rows": 32, "typing": False})      # after its first frame: a view that changed
        ws.until(lambda m: m["t"] == "sized", 5)
        check("AC-89 its view's new size follows", "100x32 manual" in size_of(own, "work:"), size_of(own, "work:"))
        check("AC-89 the private server's window with the same id keeps its own size", size_of(tmux, "main:").startswith("80x24 "), size_of(tmux, "main:"))
        mate = own("split-window", "-h", "-d", "-t", "work:", "-P", "-F", "#{pane_id}").strip()
        # terminumd has the split in its list; the view's next size is where it would zoom and say
        # "sized", which it never sends for the user's layout: five times the 1-second slot (sizing.rs EVERY)
        split = wait_layout(ws, lambda gs: (x := group(gs, "work")) and any(i["id"].endswith(":" + mate) for i in x["items"]), 8)
        ws.send({"t": "size", "cols": 100, "rows": 30, "typing": False})
        sized = ws.until(lambda m: m["t"] == "sized", 5)
        zoomed = own("display", "-p", "-t", "work:", "#{window_zoomed_flag} #{window_panes}").strip()
        check("AC-13 a split window of the user's tmux keeps its layout: never zoomed or sized",
              split and not sized and zoomed == "0 2", [bool(split), sized, zoomed])
        own("kill-pane", "-t", mate)

        ws.send({"t": "new", "group": f"local:{OWN}/work"})
        made = ws.until(lambda m: m["t"] in ("created", "error"), 5)
        check("AC-89 New window in an attached group makes it in the user's session",
              made and made["t"] == "created" and made["id"].startswith(f"tmux:local:{OWN}:%") and len(own("list-windows", "-t", "work").splitlines()) == 2, made)

        listed = unix_request(t.sock, "GET", "/tmux")[1]
        check("AC-89 terminum tmux lists both sessions with their state", [x["session"] for x in listed["attached"]] == ["work", "later"]
              and listed["attached"][0]["state"].startswith("attached"), listed)

        ws.send({"t": "mark", "ref": "r1", "sid": work_pane, "n": 0, "text": "of the attached session", "note": "", "remind": False})
        ws.until(lambda m: m["t"] == "marked", 5)
        ws.send({"t": "detachtmux", "server": f"local:{OWN}", "session": "work"})
        groups = wait_layout(ws, lambda gs: not group(gs, "work"))
        # a list of that server read after the detach, which orphans what it judges closed (projects::seen)
        own("new-window", "-d", "-t", "later:")
        check("a list of that server read after the detach", wait_layout(ws, lambda gs: (x := group(gs, "later")) and len(x["items"]) == 2, 8))
        marks = json.load(open(os.path.join(t.app, "web-bookmarks.json")))["items"]
        check("AC-33 a session detached keeps its bookmark, not orphaned (its pane still runs)", len(marks) == 1 and not marks[0].get("orphaned"), marks)
        check("AC-89 detaching forgets the session and leaves it running", not group(groups, "work") and "work" in own("ls"), own("ls"))
        check("AC-89 its windows get tmux's own size back (no window-size manual left)", "manual" not in size_of(own, "work:"), size_of(own, "work:"))

        # a session that does not run: its group's [+] starts it, on the user's tmux running and on none
        ws.send({"t": "addtmux", "server": f"local:{OWN}", "sessions": ["fresh"]})
        groups = wait_layout(ws, lambda gs: (x := group(gs, "fresh")) and x["state"] == "absent")
        check("AC-89 the group of a session that does not run offers to start it", (group(groups, "fresh") or {}).get("new") == "Start session", group(groups, "fresh"))
        start_fresh(ws, own, work, "AC-89 its [+] starts it by its name in the home folder, and it attaches")
        own("kill-server")
        groups = wait_layout(ws, lambda gs: (x := group(gs, "fresh")) and x["state"] == "absent" and "is not running (" in x["why"], 8)
        check("AC-89 the user's tmux gone: its groups say so and offer the start", (group(groups, "fresh") or {}).get("new") == "Start session", group(groups, "fresh"))
        start_fresh(ws, own, work, "AC-89 its [+] starts the user's tmux when it does not run, with the session")
    finally:
        end_tmux(OWN)   # first: what terminumd made in it runs with its folder (cleanup's AC-102 check)
        t.cleanup()
        os.system(f"rm -rf '{work}'")
    return summary()


if __name__ == "__main__":
    sys.exit(main())
