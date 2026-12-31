#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""A host whose helper is of another build keeps its coding agents' link (terminum-remote.md AC-84, AC-99),
against a private terminumd, with this machine playing the host through scripts/fake_ssh.py. What the user sees
is checked: a host session that takes a prompt goes first (terminum.md AC-92), with this build's helper, with an
older one (nothing copied, Files off), after Auto-update is turned on, while an update fails; and a helper that
does not speak the link's protocol waits for Update agent, which brings the order back.

    python3 scripts/e2e_remote_older.py    (needs terminumd built: cd terminumd && cargo build)

The older helper is this build's under another id. TM_TEST_OLDER_HELPER=<a real older terminumd-agent> runs that one.
"""
import json
import os
import shutil
import signal
import stat
import subprocess
import sys
import time
from urllib.parse import urlencode

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from e2e_remote import api  # noqa: E402
from e2e_remote_agents import STUB, host_rec, in_pane, mcp_lines, until  # noqa: E402
from e2e_ws import Terminumd, check, host_group, summary, tmux_on, unix_request, wait_host  # noqa: E402
from testrun import free_port, own  # noqa: E402

PORT, LOCAL_SOCKET, REMOTE_SOCKET = free_port(), own("tm-test-olocal"), own("tm-test-oremote")
OLD, V031 = "0123456789ab", "2999000cdbc1"
# this build's helper, ready under another id; its hook and mcp are its own
RENAMED = f"""#!/bin/sh
real="$HOME/older/terminumd-agent"
[ "$1" = --agent ] || exec "$real" "$@"
"$real" "$@" | while IFS= read -r l; do
  case "$l" in "terminumd-agent ready "*) set -- $l; shift 3; echo "terminumd-agent ready {OLD} $*" ;; *) echo "$l" ;; esac
done
"""
# The older link still works but this helper predates the Files protocol marker.
LINK_ONLY = RENAMED.replace('case "$l" in ', 'case "$l" in "terminumd-agent files: "*) ;; ')
# a helper of another protocol: it is ready and says nothing of the link
MUTE = f"#!/bin/sh\necho terminumd-agent ready {OLD} h u linux-x86_64\nexec cat >/dev/null\n"


class Host:
    """devbox: its home, its helper and its sessions."""

    def __init__(self, t):
        self.t, self.home, self.asked = t, os.path.join(t.root, "rh"), 0
        self.ssh_pids, self.held = os.path.join(t.root, "ssh-pids"), os.path.join(t.root, "held")
        self.bin, self.proj = os.path.join(self.home, ".terminum", "bin"), os.path.join(self.home, "proj")
        for d in (".local/bin", ".codex", "proj", "older"):
            os.makedirs(os.path.join(self.home, d))
        self.program(os.path.join(self.home, ".local/bin/claude"), STUB)

    @staticmethod
    def program(path, text):
        with open(path, "w") as f:
            f.write(text)
        os.chmod(path, stat.S_IRWXU)

    def helpers(self):
        return sorted(n for n in os.listdir(self.bin) if n.startswith("terminumd-agent"))

    def put(self, text):
        """The host's only helper becomes `text`, or with None the real older one of TM_TEST_OLDER_HELPER."""
        kept = os.path.join(self.home, "older", "terminumd-agent")
        if not os.path.exists(kept):
            os.link(os.path.realpath(os.path.join(self.bin, "terminumd-agent")), kept)
        for n in self.helpers():
            os.remove(os.path.join(self.bin, n))
        real = os.environ.get("TM_TEST_OLDER_HELPER")
        name = f"terminumd-agent-{OLD}"
        if text is None and real:
            name = "terminumd-agent-" + subprocess.run([real, "--agent-id"], capture_output=True, text=True).stdout.strip()
            shutil.copy2(real, os.path.join(self.bin, name))
        else:
            self.program(os.path.join(self.bin, name), text or LINK_ONLY)
        os.symlink(name, os.path.join(self.bin, "terminumd-agent"))
        return self.helpers()

    def order(self):
        return tmux_on(REMOTE_SOCKET, "list-windows", "-t", "terminum", "-F", "#{pane_id}").split()

    def prompt_last(self):
        """The last session's agent takes a prompt; the order before."""
        self.asked += 1
        before = self.order()
        pane = before[-1]
        with open(os.path.join(self.proj, "p.json"), "w") as f:
            json.dump({"session_id": f"s{pane[1:]}", "cwd": self.proj, "prompt_id": f"p{self.asked}",
                       "hook_event_name": "UserPromptSubmit", "prompt": f"command {self.asked}"}, f)
        done = f"asked-{self.asked}"
        in_pane(REMOTE_SOCKET, pane, f"cd {self.proj}; {self.bin}/terminum-host hook claude < p.json; echo {done}-$?", f"{done}-0")
        return before

    def rises(self, name):
        before = self.prompt_last()
        want = [before[-1], *before[:-1]]
        after = until(self.order, lambda o: o == want, 5)
        check(f"AC-92 {name}: the host's session that took a prompt goes first, the others keep their order", after == want, (before, after))

    def reaches(self, name, agent, agents, also=lambda: True, seconds=60):
        """Its helper's and its agents' link's states in `terminum hosts` become these, and then `also()` holds."""
        r = until(lambda: host_rec(self.t), lambda r: (r.get("agent"), r.get("agents", "").split(":")[0]) == (agent, agents), seconds)
        check(name, (r.get("agent"), r.get("agents", "").split(":")[0]) == (agent, agents) and also(), r)

    def hold(self, command):
        """The next ssh of the host whose command holds this waits until go()."""
        with open(self.held, "w") as f:
            f.write(command + "\n")

    def go(self):
        os.remove(self.held)

    def connection(self):
        """The pid of the newest ssh that runs its helper."""
        with open(self.ssh_pids) as f:
            return [int(x.split()[0]) for x in f if 'f="$HOME/.terminum/bin/terminumd-agent' in x][-1]

    def running(self):
        """The helpers of this test's host that run."""
        listed = subprocess.run(["ps", "-axww", "-o", "command="], capture_output=True, text=True).stdout
        return [x for x in listed.splitlines() if self.home in x and " --agent " in x]


def deployment(ws, why=""):
    """What the host's group tells the page of its helper, once its reason holds `why`."""
    groups = wait_host(ws, lambda g: why in ((g.get("deployment") or {}).get("why") or ""), 10)
    return (host_group(groups or []) or {}).get("deployment") or {}


def main():
    t = Terminumd(PORT, LOCAL_SOCKET)
    h = Host(t)
    t.through_fake_ssh(h.home, REMOTE_SOCKET, h.ssh_pids, TMPDIR=h.home, FAKE_SSH_HOLD=h.held)

    def again():
        t.start()
        return t.page(key)

    def files():
        """Whether Files lists the host's home."""
        st, body = api(t, key, "/fb/api/ls?" + urlencode({"path": h.home}), "devbox")
        return st == 200 and body.get("status") == "ready"

    try:
        t.start()
        key = t.signin()
        ws = t.page(key)
        unix_request(t.sock, "POST", "/hosts/add", {"files": True, "name": "devbox", "recipe": "alex@devbox.example"})
        h.reaches("setup: devbox's helper is this build's, its agents' link up", "up", "up", seconds=300)
        check("setup: Files lists it", until(files, bool, 5))
        for _ in range(2):
            tmux_on(REMOTE_SOCKET, "new-window", "-d", "-t", "terminum:")
        check("setup: three sessions there", bool(wait_host(ws, lambda g: len(g["items"]) == 3, 10)))
        h.rises("this build's helper")

        # Same Files protocol, different build. Merely connecting must not replace it.
        t.stop()
        compatible = h.put(RENAMED)
        ws = again()
        h.reaches("AC-84 a compatible build keeps the link and offers an update", "outdated", "up")
        panel = api(t, key, "/fb/api/state?host=devbox")[1]["remote"]
        check("AC-84 Files stays available without copying the helper",
              until(files, bool, 5) and panel.get("available") and h.helpers() == compatible, panel.get("state"))
        t.stop()
        h.put(RENAMED.replace('case "$l" in ', 'case "$l" in "terminumd-agent link: "*) ;; '))
        ws = again()
        h.reaches("AC-84 a Files-only connection works independently of the link", "outdated", "waits for Update agent",
                  lambda: until(files, bool, 5))
        t.stop()
        h.put(MUTE.replace("echo terminumd-agent ready", "echo terminumd-agent files: 1; echo terminumd-agent ready"))
        ws = again()
        h.reaches("AC-84 a Files marker without a working forward never enables Files", "outdated", "waits for Update agent")
        panel = api(t, key, "/fb/api/state?host=devbox")[1]["remote"]
        check("AC-84 Files explains a broken forward", not panel.get("available") and "cannot reach" in panel.get("why", ""))
        # an upgrade of terminumd: the host's helper is of another build
        t.stop()
        older = h.put(None)
        ws = again()
        h.reaches("AC-84 an older helper of this link's protocol: Update agent is offered and the agents' link is up", "outdated", "up")
        said = deployment(ws, "Off until then")
        check("AC-84 nothing was copied, and the host's Files alone wait for the update, which its group says",
              h.helpers() == older and said.get("status") == "outdated" and said["why"] == "Off until then: Files." and not files(), (h.helpers(), older, said))
        h.rises("an older helper")
        pane = h.order()[0]
        with open(os.path.join(h.proj, "mcp.in"), "w") as f:
            f.write("".join(json.dumps(m) + "\n" for m in mcp_lines()[:3]))
        in_pane(REMOTE_SOCKET, pane, f"{h.bin}/terminum-host mcp < mcp.in > mcp.out 2>&1; echo tools-$?", "tools-0")
        said = [json.loads(x) for x in open(os.path.join(h.proj, "mcp.out")) if x.startswith("{")]
        check("AC-99 an older helper: its agents' tools answer", any(a.get("id") == 2 and a["result"].get("isError") is False for a in said), said[-1:])

        # Auto-update turned on while that link is up, and off again before it copies
        link = h.connection()
        h.hold("uname -sm")
        ws.send({"t": "autoupdateagents", "on": True})
        h.reaches("AC-84 Auto-update turned on: the host is asked for its platform", "updating", "up", seconds=10)
        ws.send({"t": "autoupdateagents", "on": False})
        time.sleep(0.5)
        h.go()
        h.reaches("AC-84 turned off before the copy: nothing is copied", "outdated", "up", lambda: h.helpers() == older and h.connection() == link, 10)

        # on again: at once, not after a failure's 10 minutes; its copy is held at the host
        h.hold("--agent-id")
        ws.send({"t": "autoupdateagents", "on": True})
        h.reaches("AC-84 Auto-update turned on: the copy runs beside the older helper's link, not cut for it", "updating", "up", lambda: h.connection() == link)
        h.rises("an update that runs")
        os.kill(link, signal.SIGTERM)
        h.reaches("AC-84 its ssh ends meanwhile: its link is not said to be up", "updating", "connecting", seconds=5)
        h.go()
        h.reaches("AC-84 the update ends and its link comes back", "up", "up", lambda: h.helpers() != older)

        # an automatic update that fails
        t.stop()
        h.put(None)
        os.chmod(h.bin, 0o500)
        ws = again()
        said = deployment(ws, "Could not update the helper on devbox: ")
        h.reaches("AC-84 an update that fails leaves the older helper's link up, and the host's group says why", "outdated", "up",
                  lambda: said.get("why", "").endswith(". Off until then: Files."))
        panel = api(t, key, "/fb/api/state?host=devbox")[1]["remote"]
        check("AC-84 Files explains a failed update", panel.get("why", "").startswith("Could not update the helper on devbox: "))
        h.rises("an update that failed")
        os.chmod(h.bin, 0o700)
        ws.send({"t": "autoupdateagents", "on": False})

        # its sshd refuses the forward: the older helper has nothing to carry
        t.stop()
        t.env["FAKE_SSH_REFUSE_R"] = "1"
        ws = again()
        h.reaches("AC-84 an older helper whose forward is refused is not kept running", "outdated", "refused",
                  lambda: not until(h.running, lambda x: not x, 5))
        del t.env["FAKE_SSH_REFUSE_R"]

        # v0.31.0: it says the link's words and cannot carry the link
        t.stop()
        h.put(RENAMED.replace(OLD, V031))
        ws = again()
        h.reaches("AC-84 a helper of v0.31.0 waits for Update agent", "outdated", "waits for Update agent", lambda: not until(h.running, lambda x: not x, 5))

        # another protocol
        t.stop()
        h.put(MUTE)
        ws = again()
        h.reaches("AC-84 a helper of another protocol: its agents wait for Update agent, and say so", "outdated", "waits for Update agent",
                  lambda: not until(h.running, lambda x: not x, 5))
        before = h.prompt_last()
        press = {"t": "hostaction", "name": "devbox", "action": "update", "target": deployment(ws, "agents' states").get("target")}
        os.chmod(h.bin, 0o500)
        h.hold("--agent-id")
        ws.send(press)
        h.reaches("AC-84 Update agent pressed: it copies", "updating", "connecting", seconds=10)
        ws.send({"t": "autoupdateagents", "on": True})
        time.sleep(2.5)   # the settings are read each second
        h.go()
        check("AC-84 Update agent fails with Auto-update turned on meanwhile: the host is updated by itself, which says why it fails",
              bool(deployment(ws, "Could not update the helper on devbox: ")))
        h.reaches("AC-84 and it is outdated again", "outdated", "waits for Update agent")
        os.chmod(h.bin, 0o700)
        ws.send({"t": "autoupdateagents", "on": False})
        ws.send(press)
        h.reaches("AC-84 Update agent brings its link back; no event came before", "up", "up", lambda: h.order() == before)
        h.rises("after Update agent")

        # A second client installs this build while its predecessor is still running.
        own = host_rec(t)["helper"]
        t.stop()
        h.put(RENAMED)
        ws = again()
        h.reaches("AC-84 a different build is running", "outdated", "up")
        current = os.path.join(h.bin, f"terminumd-agent-{own}")
        kept = os.path.join(h.home, "older", "terminumd-agent")
        os.link(kept, current)
        ws.send({"t": "autoupdateagents", "on": True})
        h.reaches("AC-84 auto-update discovers the matching installation and reconnects without a copy", "up", "up",
                  lambda: os.path.samefile(current, kept) and until(files, bool, 5), 15)
    finally:
        if os.path.isdir(h.bin):
            os.chmod(h.bin, 0o700)
        t.cleanup()
    summary()


if __name__ == "__main__":
    main()
