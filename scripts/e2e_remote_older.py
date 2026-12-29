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
import stat
import subprocess
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from e2e_remote_agents import STUB, host_rec, in_pane, mcp_lines, until  # noqa: E402
from e2e_ws import Terminumd, check, summary, tmux_on, unix_request, wait_layout  # noqa: E402
from testrun import free_port, own  # noqa: E402

PORT, LOCAL_SOCKET, REMOTE_SOCKET = free_port(), own("tm-test-olocal"), own("tm-test-oremote")
OLD = "0123456789ab"
# this build's helper, ready under another id; its hook and mcp are its own
RENAMED = f"""#!/bin/sh
real="$HOME/older/terminumd-agent"
[ "$1" = --agent ] || exec "$real" "$@"
"$real" "$@" | while IFS= read -r l; do
  case "$l" in "terminumd-agent ready "*) set -- $l; shift 3; echo "terminumd-agent ready {OLD} $*" ;; *) echo "$l" ;; esac
done
"""
# a helper of another protocol: it is ready and says nothing of the link
MUTE = f"#!/bin/sh\necho terminumd-agent ready {OLD} h u linux-x86_64\nexec cat >/dev/null\n"


class Host:
    """devbox: its home, its helper and its sessions."""

    def __init__(self, t):
        self.t, self.home, self.asked = t, os.path.join(t.root, "rh"), 0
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
            shutil.copy2(os.path.realpath(os.path.join(self.bin, "terminumd-agent")), kept)
        for n in self.helpers():
            os.remove(os.path.join(self.bin, n))
        real = os.environ.get("TM_TEST_OLDER_HELPER")
        name = f"terminumd-agent-{OLD}"
        if text is None and real:
            name = "terminumd-agent-" + subprocess.run([real, "--agent-id"], capture_output=True, text=True).stdout.strip()
            shutil.copy2(real, os.path.join(self.bin, name))
        else:
            self.program(os.path.join(self.bin, name), text or RENAMED)
        os.symlink(name, os.path.join(self.bin, "terminumd-agent"))
        return self.helpers()

    def order(self):
        return tmux_on(REMOTE_SOCKET, "list-windows", "-t", "terminum", "-F", "#{pane_id}").split()

    def prompt_last(self, rises=True):
        """The last session's agent takes a prompt: (its pane, the order before, the order after)."""
        self.asked += 1
        before = self.order()
        pane = before[-1]
        with open(os.path.join(self.proj, "p.json"), "w") as f:
            json.dump({"session_id": f"s{pane[1:]}", "cwd": self.proj, "prompt_id": f"p{self.asked}",
                       "hook_event_name": "UserPromptSubmit", "prompt": f"command {self.asked}"}, f)
        done = f"asked-{self.asked}"
        in_pane(REMOTE_SOCKET, pane, f"cd {self.proj}; {self.bin}/terminum-host hook claude < p.json; echo {done}-$?", f"{done}-0")
        after = until(self.order, lambda o: o[0] == pane, 5 if rises else 3)
        return pane, before, after

    def rises(self, name):
        pane, before, after = self.prompt_last()
        check(f"AC-92 {name}: the host's session that took a prompt goes first, the others keep their order",
              after == [pane, *before[:-1]], (before, after))

    def state(self, agent, agents, seconds=30):
        return until(lambda: host_rec(self.t), lambda h: (h.get("agent"), h.get("agents")) == (agent, agents), seconds)


def shown(ws):
    """devbox's group once its deployment is known."""
    groups = wait_layout(ws, lambda gs: any(g.get("host") == "devbox" and g.get("deployment") for g in gs), 10) or []
    return next((g for g in groups if g.get("host") == "devbox" and g.get("deployment")), {})


def main():
    t = Terminumd(PORT, LOCAL_SOCKET)
    h = Host(t)
    pids = os.path.join(t.root, "ssh-pids")
    t.through_fake_ssh(h.home, REMOTE_SOCKET, pids, TMPDIR=h.home)

    def again():
        t.start()
        return t.page(t.signin())

    is_ = lambda r, agent, agents: (r.get("agent"), r.get("agents")) == (agent, agents)  # noqa: E731
    try:
        ws = again()
        unix_request(t.sock, "POST", "/hosts/add", {"files": True, "name": "devbox", "recipe": "alex@devbox.example"})
        r = h.state("up", "up", 300)
        check("setup: devbox's helper is this build's, its agents' link up", is_(r, "up", "up") and '"remote.up"' in t.log(), r)
        for _ in range(2):
            tmux_on(REMOTE_SOCKET, "new-window", "-d", "-t", "terminum:")
        listed = wait_layout(ws, lambda gs: any(g.get("host") == "devbox" and len(g["items"]) == 3 for g in gs), 10)
        check("setup: three sessions there", bool(listed))
        h.rises("this build's helper")

        # an upgrade of terminumd: the host's helper is of another build
        t.stop()
        older = h.put(None)
        ws = again()
        r = h.state("outdated", "up")
        check("AC-84 an older helper of this link's protocol: Update agent is offered and the agents' link is up", is_(r, "outdated", "up"), r)
        g = shown(ws)
        check("AC-84 nothing was copied, and the host's Files wait for the update",
              h.helpers() == older and g["deployment"]["status"] == "outdated" and '"remote.up"' not in t.log().rsplit('event="start"', 1)[-1], (h.helpers(), older, g.get("deployment")))
        h.rises("an older helper")
        pane = h.order()[0]
        with open(os.path.join(h.proj, "mcp.in"), "w") as f:
            f.write("".join(json.dumps(m) + "\n" for m in mcp_lines()[:3]))
        in_pane(REMOTE_SOCKET, pane, f"{h.bin}/terminum-host mcp < mcp.in > mcp.out 2>&1; echo tools-$?", "tools-0")
        said = [json.loads(x) for x in open(os.path.join(h.proj, "mcp.out")) if x.startswith("{")]
        check("AC-99 an older helper: its agents' tools answer", any(a.get("id") == 2 and a["result"].get("isError") is False for a in said), said[-1:])

        # Auto-update turned on while that link is up
        ws.send({"t": "autoupdateagents", "on": True})
        r = h.state("up", "up", 60)
        check("AC-84 Auto-update turned on updates the host whose older helper is connected", is_(r, "up", "up") and h.helpers() != older, (r, h.helpers()))

        # an automatic update that fails
        t.stop()
        h.put(None)
        os.chmod(h.bin, 0o500)
        ws = again()
        r = h.state("down", "up")
        check("AC-84 an update that fails leaves the older helper's link up", is_(r, "down", "up") and "agent.update_failed" in t.log(), r)
        h.rises("an update that failed")
        os.chmod(h.bin, 0o700)
        ws.send({"t": "autoupdateagents", "on": False})

        # another protocol
        t.stop()
        h.put(MUTE)
        ws = again()
        r = h.state("outdated", "waits for Update agent")
        check("AC-84 a helper of another protocol: its agents wait for Update agent, and say so", is_(r, "outdated", "waits for Update agent"), r)
        _, before, after = h.prompt_last(rises=False)
        check("AC-84 no event comes from it", before == after, (before, after))
        ws.send({"t": "hostaction", "name": "devbox", "action": "update", "target": shown(ws)["deployment"]["target"]})
        r = h.state("up", "up", 60)
        check("AC-84 Update agent brings its link back", is_(r, "up", "up"), r)
        h.rises("after Update agent")
    finally:
        if os.path.isdir(h.bin):
            os.chmod(h.bin, 0o700)
        t.stop()
        os.system(f"tmux -L {REMOTE_SOCKET} kill-server 2>/dev/null")
        if os.path.exists(pids):
            for line in open(pids):
                try:
                    os.kill(int(line.split()[0]), 15)
                except (ProcessLookupError, ValueError):
                    pass
        if "--keep" not in sys.argv:
            t.cleanup()
    summary()


if __name__ == "__main__":
    main()
