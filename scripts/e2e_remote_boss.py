#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""A project's Boss reads a session on a host (terminum-boss.md AC-330) against a private terminumd, this machine
playing the host through scripts/fake_ssh.py: the session's log lies in the host's home, its hooks go over the
host's link, and its history, one item and a search come through the host's Agent; with the host's files off the call
says that the host does not answer.

    python3 scripts/e2e_remote_boss.py      (needs terminumd built: cd terminumd && cargo build)
"""
from functools import partial
import json
import os
from pathlib import Path
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from e2e_boss import Seat  # noqa: E402
from e2e_boss_history import Billing, Codex, hook  # noqa: E402
from e2e_remote_agents import STUB, host_rec  # noqa: E402
from e2e_ws import Terminumd, check, end_tmux, summary, tmux_on, unix_request, wait_for  # noqa: E402
from testrun import free_port, own  # noqa: E402

PORT, SOCKET, REMOTE = free_port(), own("tm-test-bosshl"), own("tm-test-bosshr")


def main():
    t = Terminumd(PORT, SOCKET, env={"TM_TEST_HOOKS": "1"})
    work, far = Path(t.root, "billing"), Path(t.root, "rh")
    work.mkdir()
    stub = far / ".local/bin/claude"
    stub.parent.mkdir(parents=True)
    stub.write_text(STUB)
    stub.chmod(0o700)
    seat = Seat.private(t)
    for name in ("CLAUDE_CONFIG_DIR", "CODEX_HOME"):
        t.env.pop(name, None)
    t.through_fake_ssh(str(far), REMOTE, os.path.join(t.root, "ssh-pids"), TMPDIR=str(far))
    end_tmux(REMOTE)
    host = lambda ask: unix_request(t.sock, "POST", f"/hosts/{ask}", {"name": "devbox"})  # noqa: E731
    try:
        t.start()
        st, body = unix_request(t.sock, "POST", "/hosts/add", {"files": True, "name": "devbox", "recipe": "alex@devbox.example"})
        check("setup: the host is added", st == 200, body)
        wait_for(lambda: host_rec(t).get("state"), lambda s: s == "attached", 25)
        st, body = host("agents-on")
        check("setup: its agents on", st == 200, body)
        wait_for(lambda: str(host_rec(t).get("agents", "")), lambda s: s.startswith("up"), 25)
        billing = Billing(t, seat, work)
        boss = billing.boss
        pane = tmux_on(REMOTE, "new-window", "-d", "-t", "=terminum:", "-P", "-F", "#{pane_id}").strip()
        key = f"tmux:devbox:default:{pane}"
        billing.takes(key)

        session = Codex(far, partial(hook, t, REMOTE, pane, f"{far}/.terminum/bin/terminum-host hook codex"))
        session.turn("t1", "Fix the importer", "The importer reads each row once.")
        turns = wait_for(lambda: boss.begun(key), bool)
        check("AC-330 a host's session: its turns come through the host's Agent", [(x["prompt"], x.get("last_words")) for x in turns] == [("Fix the importer", "The importer reads each row once.")], turns)
        rows = boss.data("get_history", session=key, turn=turns[0]["turn"])["rows"]
        item = boss.data("get_item", session=key, item=rows[-1]["item"])
        check("AC-330 one item of it whole", item["text"] == "The importer reads each row once.", [rows, item])
        found = boss.data("search_history", query="each row", session=key)
        check("AC-330 a search reads it there", [r["item"] for r in found["rows"]] == [rows[-1]["item"]], found)
        st, body = host("files-remove")
        said = wait_for(lambda: boss.said("get_history", session=key), lambda s: s[1], 15)
        check("AC-330 with the host's files off the call says why it cannot read", "its host devbox does not answer: its files are not enabled in Files" in said[0] and st == 200, [said, body])
        card = boss.said("get_session", session=key)
        check("AC-330 what else is known of it is still given", not card[1] and "devbox" in card[0], card)
    except Exception:
        print(t.log(), file=sys.stderr)
        raise
    finally:
        t.cleanup()
    summary()


if __name__ == "__main__":
    main()
