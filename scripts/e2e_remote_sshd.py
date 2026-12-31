#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""Remote hosts over real ssh (terminum-remote.md AC-81–AC-84): a Linux container with sshd
and tmux on a free port (Docker), a throwaway key, and a private terminumd whose build
carries the Linux helper. Checks: the host's session over ssh, typing, a dropped link,
enabling files (the static Linux helper copied and listing), and AC-84: a helper of another
build is replaced only with approval. Missing agents are never auto-installed.

    python3 scripts/e2e_remote_sshd.py MAC_TERMINUMD LINUX_HELPER

Both binaries must carry the same agent id (`scripts/agents.py build macos-aarch64
linux-aarch64`). Needs Docker; pulls alpine:3.20 and its openssh and tmux packages. The
user's ssh config, agent and known_hosts are not used.
"""
import hashlib
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from e2e_remote import api, host_group, view_watch  # noqa: E402
from e2e_ws import Terminumd, check, results, summary, unix_request, wait_for, wait_layout  # noqa: E402
from testrun import container_name, free_port, own, short_tmp  # noqa: E402

PORT, SOCKET, NAME, SSH_PORT = free_port(), own("tm-test-rsshd"), container_name("test-sshd"), free_port()
HOME = "/home/alex"
OLD = "0123456789ab"


def docker(*args, check_ok=True):
    r = subprocess.run(["docker", *args], capture_output=True, text=True)
    if check_ok and r.returncode != 0:
        raise RuntimeError(f"docker {args[0]}: {r.stderr.strip()}")
    return r.stdout


def on_host(cmd):
    return docker("exec", "-u", "alex", NAME, "sh", "-c", cmd, check_ok=False)


def start_host(work):
    subprocess.run(["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-C", "tm-test", "-f", f"{work}/key"], check=True)
    pub = open(f"{work}/key.pub").read().strip()
    # TM_SSHD_BUSYBOX=1: the host's ps is busybox's (no -U, no -p): the orphans are found through /proc
    procps = "" if os.environ.get("TM_SSHD_BUSYBOX") == "1" else " procps"
    setup = (f"apk add --no-cache openssh tmux{procps} >/dev/null && ssh-keygen -A && adduser -D -s /bin/sh alex && "
             "echo 'alex:*' | chpasswd -e && mkdir -p /home/alex/.ssh && "
             f"echo '{pub}' > /home/alex/.ssh/authorized_keys && chown -R alex /home/alex/.ssh && "
             "chmod 700 /home/alex/.ssh && chmod 600 /home/alex/.ssh/authorized_keys && "
             "echo '# on the host' > /home/alex/notes.md && chown alex /home/alex/notes.md && "
             # Alpine ships `AllowTcpForwarding no`, which alone denies a Unix -R, and no
             # AllowStreamLocalForwarding line for a sed to change (AS-84): set the one, add the other
             "sed -i 's/^#*AllowTcpForwarding.*/AllowTcpForwarding yes/; /^#*AllowStreamLocalForwarding/d' /etc/ssh/sshd_config && "
             "echo 'AllowStreamLocalForwarding yes' >> /etc/ssh/sshd_config && "
             "exec /usr/sbin/sshd -D -e")
    docker("rm", "-f", NAME, check_ok=False)
    docker("run", "-d", "--rm", "--name", NAME, "-p", f"127.0.0.1:{SSH_PORT}:22", "alpine:3.20", "sh", "-c", setup)
    # ssh without the user's config, agent or known_hosts
    wrapper = f"{work}/ssh"
    with open(wrapper, "w") as f:
        f.write("#!/bin/sh\nexec /usr/bin/ssh -F /dev/null -o UserKnownHostsFile=" + work + "/kh "
                "-o StrictHostKeyChecking=accept-new -o IdentitiesOnly=yes -o IdentityAgent=none \"$@\"\n")
    os.chmod(wrapper, 0o755)
    for _ in range(60):
        r = subprocess.run([wrapper, "-o", "BatchMode=yes", "-p", str(SSH_PORT), "-i", f"{work}/key", "alex@127.0.0.1", "tmux -V"],
                           capture_output=True, text=True)
        if r.returncode == 0:
            return wrapper
        time.sleep(2)
    raise RuntimeError("the container's sshd did not answer: " + r.stderr)


def host_or_skip(start, work):
    """start(work)'s wrapper; if no host came up, no test ran: the image, its packages or Docker
    (scripts/check_docker.py reads this exit)."""
    try:
        return start(work)
    except (RuntimeError, OSError, subprocess.SubprocessError) as e:
        print(f"could not run: {e}")
        sys.exit(os.EX_TEMPFAIL)


def stage(work, mac, linux, machine):
    """A build folder as the package lays it out: terminumd and agents/<platform>/terminumd-agent."""
    d = f"{work}/build"
    platform = "linux-" + machine.replace("arm64", "aarch64")
    os.makedirs(f"{d}/agents/{platform}")
    shutil.copy2(mac, f"{d}/terminumd")
    shutil.copy2(linux, f"{d}/agents/{platform}/terminumd-agent")
    return f"{d}/terminumd"


def files_up(t, secret, timeout=40):
    end = time.time() + timeout
    st, body = 0, None
    while time.time() < end:
        st, body = api(t, secret, f"/fb/api/ls?path={HOME}", host="devbox")
        if st == 200:
            return [e["n"] for e in body.get("entries", [])]
        time.sleep(0.5)
    return body


def main():
    if len(sys.argv) != 3:
        sys.exit(__doc__.split("\n\n")[1])
    work = tempfile.mkdtemp(prefix="tmr-", dir=short_tmp())
    t = None
    try:
        wrapper = host_or_skip(start_host, work)
        import e2e_ws
        e2e_ws.BIN = stage(work, sys.argv[1], sys.argv[2], on_host("uname -m").strip())
        t = Terminumd(PORT, SOCKET, env={"TM_SSH": wrapper})
        t.start()
        own = subprocess.run([e2e_ws.BIN, "--agent-id"], capture_output=True, text=True).stdout.strip()
        secret = t.signin()
        ws = t.page(secret)
        t0 = time.time()
        st, body = unix_request(t.sock, "POST", "/hosts/add", {"name": "devbox", "recipe": f"alex@127.0.0.1 -p {SSH_PORT} -i {work}/key"})
        groups = wait_layout(ws, lambda gs: (g := host_group(gs, "devbox")) is not None and g["items"], 15)
        check("AC-81 over real ssh the host's session is listed within 5 s", st == 200 and groups and time.time() - t0 < 5, f"{time.time() - t0:.1f} s")
        group = host_group(groups or [], "devbox")
        item = group["items"][0]
        def record():
            return next(h for h in unix_request(t.sock, "GET", "/hosts")[1]["hosts"] if h["name"] == "devbox")

        def missing():
            return on_host('test ! -e "$HOME/.terminum/bin/terminumd-agent" && echo absent').strip() == "absent"

        check("AC-83 tmux attaches without an upload and offers setup", missing() and group["deployment"]["status"] == "ask")
        ws.send({"t": "hostaction", "name": "devbox", "action": "decline", "target": group["deployment"]["target"]})
        wait_for(record, lambda h: h.get("files") == "declined")
        ws.send({"t": "sub", "id": item["id"]})
        ws.send({"t": "size", "cols": 90, "rows": 25, "typing": False})
        ws.until(lambda m: m["t"] == "screen", 10)
        ws.send({"t": "in", "data": "echo on-$(uname -s)-$((6*7))\r"})
        check("AC-81 typing reaches the Linux host's pane",
              ws.until(lambda m: m["t"] == "screen" and "on-Linux-42" in json.dumps(m["ch"]), 10) is not None)

        # AC-03 edge: the host's tmux has extended-keys off, so Shift+Enter goes as its bytes
        ws.send({"t": "in", "data": "printf '\\033[>4;2m'; stty raw -echo; head -c 7 > /tmp/got; stty sane\r"})
        time.sleep(1.0)
        ws.send({"t": "in", "data": "\x1b[13;2u"})
        time.sleep(1.0)
        got = on_host("od -An -c /tmp/got | tr -s ' '").strip()
        check("AC-03 Shift+Enter reaches a program on a host whose tmux has extended-keys off", got == "033 [ 1 3 ; 2 u", got)

        # a client of terminum's shape whose parent went, as a link that dropped while the host stayed up leaves one
        on_host("(sleep 60 | tmux -u -C attach-session -E -f ignore-size -t terminum >/dev/null 2>&1) &")
        time.sleep(0.5)
        planted = on_host("pgrep -f '^tmux -u -C attach-session'").split()
        server = on_host("tmux display -p '#{pid}'").strip()
        docker("exec", NAME, "pkill", "-f", "sshd-session: alex|sshd: alex", check_ok=False)
        lost = wait_layout(ws, lambda gs: (g := host_group(gs, "devbox")) is not None and g.get("state") in ("reconnecting", "failed"), 10)
        back = wait_layout(ws, lambda gs: (g := host_group(gs, "devbox")) is not None and g.get("state") == "attached" and g["items"], 20)
        check("AC-81 a dropped ssh link reconnects by itself", lost is not None and back is not None)
        # the link dropped: terminum's control clients it orphaned on the host are ended (tmux 3.4)
        alive = lambda: planted and on_host(f"[ -d /proc/{planted[0]} ] && echo {planted[0]} || true").strip()
        procs = "ps -e -o pid,ppid,comm,args 2>/dev/null || ps -o pid,ppid,comm,args"
        for _ in range(40):
            if not alive():
                break
            time.sleep(0.25)
        for _ in range(40):
            if logged := [line for line in open(t.log_path).read().splitlines() if "clients.orphans" in line]:
                break
            time.sleep(0.25)
        check("AC-81 the control client the dropped link orphaned is ended, and logged", len(planted) == 1 and not alive()
              and any(f"ended=[{planted[0]}]" in line for line in logged), [planted, logged, on_host(procs)])
        check("AC-81 the host's tmux server, started by terminum's own command, is never taken for one",
              server and on_host("tmux display -p '#{pid}'").strip() == server, [server, on_host(procs)])

        check("AC-83 a decline survives a real SSH reconnect without uploading or asking again",
              missing() and host_group(back or [], "devbox")["deployment"]["status"] == "absent")
        st, body = unix_request(t.sock, "POST", "/hosts/enable", {"name": "devbox"})
        copied = on_host(f"test -x $HOME/.terminum/bin/terminumd-agent-{own} && echo yes").strip()
        check("AC-83 enabling copies the static Linux helper", st == 200 and copied == "yes", body)
        with open(sys.argv[2], "rb") as helper:
            digest = hashlib.sha256(helper.read()).hexdigest()
        check("AC-86 only the packaged helper reaches the host",
              on_host("sha256sum ~/.terminum/bin/terminumd-agent").startswith(digest + " "))
        names = files_up(t, secret)
        check("AC-82 the host's home is listed through the Linux helper", isinstance(names, list) and "notes.md" in names, names)
        st, body = api(t, secret, f"/fb/api/file?path={HOME}/notes.md", host="devbox")
        check("AC-82 a host's file is read through the helper", st == 200 and body.get("text") == "# on the host\n", body)

        view_watch(t, secret, f"{HOME}/notes.md", body["etag"], lambda: on_host('echo updated >> "$HOME/notes.md"'))

        # AC-196: the actual Linux writer follows a rotation without another startup.
        def helper_pids():
            return [v[0] for line in on_host(procs).splitlines() if len(v := line.split()) > 2 and v[2].startswith("terminumd-agent")]
        agent_pids = helper_pids()
        on_host('dd if=/dev/zero bs=1024 count=1100 >> "$HOME/.terminum/logs/agent.log" 2>/dev/null')
        rotated = ""
        until = time.monotonic() + 75
        while time.monotonic() < until:
            rotated = on_host('test -f "$HOME/.terminum/logs/agent.log.1" && '
                              'test "$(stat -c %s "$HOME/.terminum/logs/agent.log")" -lt 1048576 && echo yes').strip()
            if rotated == "yes":
                break
            time.sleep(1)
        check("AC-196 the running Linux agent rotates at its size limit",
              bool(agent_pids) and rotated == "yes" and helper_pids() == agent_pids, (agent_pids, helper_pids(), rotated))

        # AC-84: the host's helper is of another build (a stand-in that says an old id)
        def with_old_agent():
            t.stop()
            on_host(f"cd $HOME/.terminum/bin && rm -f terminumd-agent-{own} && "
                    f"printf '#!/bin/sh\\necho terminumd-agent ready {OLD} h u linux-aarch64\\nexec cat >/dev/null\\n' > terminumd-agent-{OLD} && "
                    f"chmod 755 terminumd-agent-{OLD} && ln -sfn terminumd-agent-{OLD} terminumd-agent")
            t.start()
            return wait_for(record, lambda h: h["agent"] == "outdated", seconds=30)

        def panel_action(action, target=group["deployment"]["target"]):
            body = json.dumps({"key": "devbox", "target": target}).encode()
            return api(t, secret, "/fb/api/remote/" + action, method="POST", body=body,
                       headers={"Content-Type": "application/json", "Origin": f"http://127.0.0.1:{PORT}"})[0]

        on_host(f"cp $HOME/.terminum/bin/terminumd-agent-{own} $HOME/matching")
        outdated = with_old_agent()
        check("AC-84 installed agent left alone by default", outdated and
              on_host("readlink $HOME/.terminum/bin/terminumd-agent").strip() == f"terminumd-agent-{OLD}")
        check("AC-84 Files refuses a changed destination and a stale install",
              panel_action("update", "old-target") == panel_action("restore") == 502 and record()["agent"] == "outdated")
        on_host(f"ln -s $HOME/matching $HOME/.terminum/bin/terminumd-agent-{own}")
        check("AC-84 a matching helper appeared since this connection started and is used without replacing it",
              panel_action("update") == 502 and "notes.md" in files_up(t, secret) and
              on_host(f"readlink $HOME/.terminum/bin/terminumd-agent-{own}").strip() == f"{HOME}/matching")
        with_old_agent()
        check("AC-84 Files updates this helper with auto-update off",
              panel_action("update") == 204 and "notes.md" in files_up(t, secret) and record()["agent"] == "up")
        check("AC-84 a repeated click after the update does not reinstall", panel_action("update") == 502)
        with_old_agent()
        t0 = time.time()
        ws = t.page(secret)
        ws.send({"t": "autoupdateagents", "on": True})
        names = files_up(t, secret, 60)
        took = time.time() - t0
        current = on_host(f"readlink $HOME/.terminum/bin/terminumd-agent; test -x $HOME/.terminum/bin/terminumd-agent-{own} && echo ok").split()
        check("AC-84 on opt-in the connected helper is replaced by this build's within 30 s",
              isinstance(names, list) and "notes.md" in names and current == [f"terminumd-agent-{own}", "ok"] and took < 30, (f"{took:.1f} s", current))
        st, state = api(t, secret, "/fb/api/state?host=devbox")
        check("AC-84 the panel is told the helper was updated", st == 200 and state["remote"].get("updated") == state["build"], state.get("remote"))
        rec = record()
        check("AC-84 the host's record names the helper's build", rec.get("helper") == own, rec.get("helper"))

        inode = "stat -c %i $HOME/.terminum/bin/terminumd-agent-" + own
        before = on_host(inode)
        st, body = unix_request(t.sock, "POST", "/hosts/reinstall", {"name": "devbox"})
        check("AC-84 force reinstall replaces the current executable",
              st == 200 and before and on_host(inode) != before and "notes.md" in files_up(t, secret), body)
        t.stop()
        on_host("rm -f $HOME/.terminum/bin/terminumd-agent*")
        t.start()
        absent = wait_for(record, lambda h: h["agent"] == "missing", seconds=30)
        check("AC-84 auto-update never restores a missing agent", absent and missing(), absent)
        check("AC-84 Files cannot update a missing agent", panel_action("update") == 502 and missing())
        check("AC-84 Files can explicitly restore a missing agent", panel_action("restore") == 204 and "notes.md" in files_up(t, secret))
        st, body = unix_request(t.sock, "POST", "/hosts/files-remove", {"name": "devbox"})
        left = on_host("ls $HOME/.terminum/bin 2>/dev/null | grep terminumd-agent || echo none").strip()
        check("AC-83 the helper is removed from the host", st == 200 and left == "none", left)
        logs_gone = on_host('test ! -e "$HOME/.terminum/logs/agent.log.1" && '
                            'test ! -e "$HOME/.terminum/logs/.agent.log.since" && echo yes').strip()
        check("AC-196 host removal deletes rotated logs and clock metadata", logs_gone == "yes")
    finally:
        if t:
            if not all(results):
                print(t.log())
            t.cleanup()
        docker("rm", "-f", NAME, check_ok=False)
        shutil.rmtree(work, ignore_errors=True)
    summary()


if __name__ == "__main__":
    main()
