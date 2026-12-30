#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""AC-92: an unreadable tmux row must not take a live session out of its project."""
import time
from functools import partial

from e2e_ws import Terminumd, check, summary, tmux_on, wait_layout
from testrun import free_port, own


def main():
    server = Terminumd(free_port(), own("tm-test-members"))
    tmux = partial(tmux_on, server.tmux_socket)
    try:
        server.start()
        page = server.page()

        def visible(n):
            def keys(groups):
                return [item["id"] for group in groups for item in group["items"]]
            groups = wait_layout(page, lambda gs: len(keys(gs)) == n)
            assert groups is not None, f"expected {n} panes"
            return keys(groups)

        visible(1)
        for i in range(4):
            tmux("new-window", "-d", "-t", "main", "-n", f"demo{i}", "sleep 300")
        ids = visible(5)
        project = None
        for n, key in enumerate(ids, 1):
            page.send({"t": "project", "action": "add", "id": key, "project": project["id"] if project else None})
            made = page.until(lambda m: m["t"] == "projects" and m["items"] and len(m["items"][0]["members"]) == n, 5)
            assert made, f"could not add window {n}"
            project = made["items"][0]
        order = project["members"]
        time.sleep(5.1)  # past the grace period for new members
        first, *others = [key.rsplit(":", 1)[1] for key in ids]
        # One list read sees all four bad rows, independently of tmux's handling of window names.
        args = []
        for pane in others:
            args.extend(["set-option", "-p", "-t", pane, "@tm-title", "two\tfields", ";"])
        tmux(*args, "rename-window", "-t", first, "changed")
        visible(1)
        tmux("kill-pane", "-t", first)
        changed = page.until(lambda m: m["t"] == "projects" and ids[0] not in m["items"][0]["members"], 5)
        expected = [k for k in order if k != ids[0]]
        check("AC-92 only the closed pane leaves alongside four unreadable rows",
              changed and changed["items"][0]["members"] == expected)
        for pane in others:
            tmux("set-option", "-pu", "-t", pane, "@tm-title")
        tmux("rename-window", "-t", others[0], "again")
        check("AC-92 the same four windows return", set(visible(4)) == set(expected))
        fresh = server.page().until(lambda m: m["t"] == "projects", 5)
        check("AC-92 a new page sees their original project order", fresh and fresh["items"][0]["members"] == expected)
    finally:
        server.cleanup()
    summary()


if __name__ == "__main__":
    main()
