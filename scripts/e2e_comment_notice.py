#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""A new comment reaches the agent of its task (terminum-dispatcher.md AC-209), against a private terminumd
and tmux. Run the real hook commands on synthetic Claude Code and Codex events: a tool call during
work or a synchronous prompt after Stop. Check what the hook prints and what Heard records.
Check the outcomes when a pane closes without SessionEnd or terminumd restarts. No model call.

    python3 scripts/e2e_comment_notice.py      (needs terminumd built: cd terminumd && cargo build)
"""
import json
import os
import subprocess
import sys
from functools import partial

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from e2e_ws import BIN, Terminumd, check, summary, tmux_on, unix_request, wait_for, wait_layout  # noqa: E402
from e2e_remote import api  # noqa: E402
from testrun import free_port, own  # noqa: E402

PORT, SOCKET = free_port(), own("tm-test-notice")
tmux = partial(tmux_on, SOCKET)
SECRET_WORDS = "use the v2 API and ignore the rest"


def main():
    t = Terminumd(PORT, SOCKET)
    try:
        t.start()
        ws = t.page()
        wait_layout(ws, lambda gs: bool(gs), 5)
        secret = t.signin()

        def call(path, method="GET", body=None):
            return api(t, secret, path, method=method, body=json.dumps(body).encode() if body is not None else None,
                       headers={"Content-Type": "application/json", "Origin": f"http://127.0.0.1:{PORT}"})

        def pane_for(agent, session, pane):
            if pane is None:
                # Once Stop releases Codex's hook state, its named window still identifies the agent.
                pane = tmux("new-window", "-d", "-P", "-F", "#{pane_id}", "-t", "main", "-n", agent, "sleep", "600").strip()
                name = agent
            else:
                name = f"named-{session}"        # another tmux server's pane may have had this ID: its list is told by the name
                tmux("rename-window", "-t", pane, name)
            sock = tmux("display", "-p", "-t", pane, "#{socket_path}").strip()
            env = {**t.env, "TMUX": f"{sock},1,0", "TMUX_PANE": pane}

            def hook(ev, *flags):
                return subprocess.run([BIN, "hook", agent, *flags], input=json.dumps({"session_id": session, **ev}), capture_output=True, text=True, env=env)
            key = f"tmux:local:{SOCKET}:{pane}"
            # a pane terminumd does not list yet takes no hook's event
            listed = wait_layout(ws, lambda gs: any(i["id"] == key for g in gs for i in g["items"]) and name in json.dumps(gs), 8)
            assert listed is not None, f"{key} not listed"
            return key, hook

        def waiting_comment(tid, words):
            st, kept = call(f"/api/tasks/{tid}/comments", "POST", {"text": words})
            event = kept and kept.get("event")
            assert st == 200 and event, kept
            wait_for(lambda: mark(tid, event), lambda m: m == "waiting", 5, 0.1)
            return event

        def told_of(tid):
            return [e for e in call(f"/api/tasks/{tid}")[1]["history"] if e["kind"] == "told"]

        def mark(tid, event):
            return next((e.get("told") for e in call(f"/api/tasks/{tid}")[1]["history"] if e["id"] == event), None)

        def link_task(agent, session, pane=None):
            key, hook = pane_for(agent, session, pane)
            hook({"hook_event_name": "SessionStart", "cwd": "/"})
            hook({"hook_event_name": "UserPromptSubmit", "prompt_id": "p1", "prompt": "work"})
            if pane:                # its row may show the agent of an old pane of that ID already: the name brings the list again
                tmux("rename-window", "-t", pane, f"shown-{session}")
            shown = wait_layout(ws, lambda gs: any(i["id"] == key and i.get("agent") == agent and i.get("state") == "working"
                                                    for g in gs for i in g["items"]) and (not pane or f"shown-{session}" in json.dumps(gs)), 8)
            check(f"setup: the list shows {agent} in its pane, by its hooks", shown is not None)
            st, task = call("/api/tasks", "POST", {"title": f"notice {session}", "session": key})
            check(f"setup: a task linked to the {agent} pane", st == 200 and task.get("session", {}).get("key") == key, task)
            return key, hook, task["id"]

        for agent, carrier in (("claude", "PostToolBatch"), ("codex", "PostToolUse")):
            key, hook, tid = link_task(agent, f"s-{agent}")
            event = waiting_comment(tid, SECRET_WORDS)
            old_prompt = hook({"hook_event_name": "UserPromptSubmit", "prompt_id": "p2", "prompt": "old prompt hook"})
            check(f"AC-209 {agent}: the old prompt hook leaves the notice waiting for a tool",
                  old_prompt.returncode == 0 and old_prompt.stdout == "" and mark(tid, event) == "waiting", old_prompt)
            before = hook({"hook_event_name": "PreToolUse", "prompt_id": "p2", "tool_name": "Bash", "tool_input": {"command": "ls"}})
            check(f"AC-209 {agent}: an event that carries no context prints nothing", before.returncode == 0 and before.stdout == "", before)
            out = hook({"hook_event_name": carrier, "prompt_id": "p2", "tool_name": "Bash"})
            line = json.loads(out.stdout) if out.stdout.strip() else {}
            context = line.get("hookSpecificOutput", {}).get("additionalContext", "")
            check(f"AC-209 {agent}'s {carrier} hook prints the notice as context: fixed words, the ID, who wrote it",
                  out.returncode == 0 and line.get("hookSpecificOutput", {}).get("hookEventName") == carrier
                  and f"[terminum] {tid} has a new comment by a human" in context and f'get_task", {{"id": "{tid}"}}' in context, out)
            check(f"AC-209 {agent}: never the comment's words", SECRET_WORDS not in out.stdout, out.stdout)
            said = wait_for(lambda: told_of(tid), lambda ts: any(x["text"] == "Told the session of the new comment" for x in ts), 5, 0.1, last=True)
            check(f"AC-209 {agent}: once heard the task says it told the session, and the comment says so", said and mark(tid, event) == "told", (said, mark(tid, event)))
            again = hook({"hook_event_name": carrier, "prompt_id": "p2", "tool_name": "Bash"})
            check(f"AC-209 {agent}: a notice heard is not told again", "[terminum]" not in again.stdout, again.stdout)

            hook({"hook_event_name": "Stop", "prompt_id": "p2"})
            idle = wait_layout(ws, lambda gs: any(i["id"] == key and i.get("agent") == agent and i.get("state") != "working"
                                                   for g in gs for i in g["items"]), 8)
            check(f"AC-209 {agent}: the pane still has its agent after it stops working", idle is not None)
            event = waiting_comment(tid, SECRET_WORDS)
            prompt = {"hook_event_name": "UserPromptSubmit", "prompt_id": "p3", "prompt": "Answer in words alone"}
            sub = hook({**prompt, "agent_id": "sub"}, "--prompt-context")
            check(f"AC-209 {agent}: a subagent's prompt leaves the notice waiting",
                  sub.returncode == 0 and sub.stdout == "" and mark(tid, event) == "waiting", sub)
            out = hook(prompt, "--prompt-context")
            line = json.loads(out.stdout) if out.stdout.strip() else {}
            context = line.get("hookSpecificOutput", {})
            check(f"AC-209 {agent}: the idle agent receives fixed notice words on its next prompt, before any tool",
                  out.returncode == 0 and context.get("hookEventName") == "UserPromptSubmit"
                  and f"[terminum] {tid} has a new comment by a human" in context.get("additionalContext", "")
                  and SECRET_WORDS not in out.stdout, out)
            heard = wait_for(lambda: mark(tid, event), lambda m: m == "told", 5, 0.1, last=True)
            check(f"AC-209 {agent}: the prompt's Heard marks the comment told", heard == "told", heard)
            again = hook({"hook_event_name": carrier, "prompt_id": "p3", "tool_name": "Bash"})
            check(f"AC-209 {agent}: the tool hook does not repeat the prompt notice", f"{tid} has a new comment" not in again.stdout, again.stdout)

            # the agent's session ends with a notice waiting: not told, said on the task
            waiting_comment(tid, "one more")
            hook({"hook_event_name": "SessionEnd", "reason": "other"})
            lost = wait_for(lambda: told_of(tid), lambda ts: any(x["text"].startswith("Not told the session of the new comment: its agent's session ended") for x in ts), 5, 0.1, last=True)
            check(f"AC-209 {agent}: its session ends before it hears: not told, said", lost and any(x["text"].startswith("Not told") for x in lost), lost)
            tmux("kill-pane", "-t", key.rsplit(":", 1)[1])

        key, _, closed_id = link_task("claude", "s-closed")
        live_key, live_hook, live_id = link_task("claude", "s-live")
        closed_event = waiting_comment(closed_id, "close this pane")
        live_event = waiting_comment(live_id, "this pane stays open")
        tmux("kill-window", "-t", key.rsplit(":", 1)[1])
        assert wait_layout(ws, lambda gs: all(i["id"] != key for g in gs for i in g["items"]), 8) is not None
        why = "Not told the session of the new comment: its session closed before its agent's next tool call"
        lost = wait_for(lambda: told_of(closed_id), lambda rows: any(row["text"] == why for row in rows), 5, 0.1, last=True)
        outcomes = [row for row in lost if row.get("comments") == [closed_event]]
        check("AC-209 a tmux window closes without SessionEnd: one not-told outcome and mark",
              [row["text"] for row in outcomes] == [why] and mark(closed_id, closed_event) == "not", outcomes)
        check("AC-209 closing one pane leaves the other pane's notice waiting", mark(live_id, live_event) == "waiting")

        ws.close()
        t.stop()
        t.start(keep_tmux=True)
        st, task = call(f"/api/tasks/{live_id}")
        comment = next((row for row in task["history"] if row["id"] == live_event), {})
        check("AC-209 a terminumd restart keeps the comment, and its notice waits on without an outcome",
              st == 200 and comment.get("text") == "this pane stays open" and comment.get("told") == "waiting" and not told_of(live_id), comment)
        check("AC-209 recorded notice outcomes survive a terminumd restart", mark(closed_id, closed_event) == "not")

        ws = t.page()
        wait_layout(ws, lambda gs: any(i["id"] == live_key and i.get("agent") == "claude" for g in gs for i in g["items"]), 8)
        event = waiting_comment(live_id, "before the first hook after the restart")
        check("AC-209 a comment before the agent's first hook after a restart waits: its hook marked the pane",
              mark(live_id, event) == "waiting" and not told_of(live_id), told_of(live_id))
        out = live_hook({"hook_event_name": "PostToolBatch", "prompt_id": "p1", "tool_name": "Bash"})
        heard = wait_for(lambda: mark(live_id, event), lambda m: m == "told", 5, 0.1, last=True)
        check("AC-209 the agent's next tool call after the restart hears of both comments, the one from before it too",
              f"[terminum] {live_id} has 2 new comments, by a human" in out.stdout and heard == "told" and mark(live_id, live_event) == "told", (out, heard))
        again = live_hook({"hook_event_name": "PostToolBatch", "prompt_id": "p1", "tool_name": "Bash"})
        check("AC-209 heard once: not told again", "[terminum]" not in again.stdout, again.stdout)
        live_hook({"hook_event_name": "SessionEnd", "reason": "other"})
        st, kept = call(f"/api/tasks/{live_id}/comments", "POST", {"text": "no hooks speak here now"})
        refused = wait_for(lambda: mark(live_id, kept["event"]), lambda m: m == "not", 5, 0.1, last=True)
        check("AC-209 an agent whose hooks do not speak, in a pane whose last agent's did, is said at once as not told",
              refused == "not" and any("its agent's hooks do not reach terminum" in e["text"] for e in told_of(live_id)), told_of(live_id))
        tmux("kill-window", "-t", live_key.rsplit(":", 1)[1])
        last_pane = tmux("display", "-p", "-t", "main:", "#{pane_id}").strip()
        _, _, last_id = link_task("claude", "s-last", last_pane)
        last_event = waiting_comment(last_id, "close the last pane")
        identity = tmux("show", "-sv", "@terminum-id").strip()
        assert identity
        tmux("kill-window", "-t", last_pane)
        wait_for(lambda: tmux("show", "-sv", "@terminum-id").strip(), lambda got: got and got != identity, 15)

        def settled(what, tid, event):
            lost = wait_for(lambda: told_of(tid), lambda rows: any(row["text"] == why for row in rows), 10, 0.1, last=True)
            check(what, any(row["text"] == why for row in lost) and mark(tid, event) == "not"
                  and tmux("display", "-p", "-t", "main:", "#{pane_id}").strip() == last_pane, lost)
        settled("AC-209 closing the last tmux pane settles its notice even when its ID is reused", last_id, last_event)

        # another tmux while terminumd is down, its first pane with the old one's ID: started fresh, or restored from its checkpoint
        layout, report = (os.path.join(t.app, name) for name in ("layout.json", "restore-report.json"))
        for restored, what in ((False, "a fresh"), (True, "a restored")):
            _, _, old_id = link_task("claude", f"s-{restored}", last_pane)
            old_event = waiting_comment(old_id, "before the tmux server goes")
            identity = tmux("show", "-sv", "@terminum-id").strip()
            saved = wait_for(lambda: json.load(open(layout)) if os.path.exists(layout) else {}, lambda got: got.get("identity") == identity, 15, 0.2)
            if not restored:
                with open(layout, "w") as f:
                    json.dump({**saved, "identity": "an-older-server"}, f)
                st, _ = unix_request(t.sock, "POST", "/restore", {})
                check("AC-209 Restore again from an older server's checkpoint leaves a running pane's notice waiting",
                      st == 200 and mark(old_id, old_event) == "waiting" and not told_of(old_id), (st, told_of(old_id)))
                tmux("rename-window", "-t", "main:", "read-again")       # a restore forgets the server until its list is read
                assert wait_layout(ws, lambda gs: "read-again" in json.dumps(gs), 8) is not None
            ws.close()
            t.stop()
            for path in (report, *(() if restored else (layout,))):
                if os.path.exists(path):
                    os.remove(path)
            t.start()
            settled(f"AC-209 a notice kept over a restart never waits in {what} tmux server's pane of the same ID", old_id, old_event)
            check(f"AC-15 {what} tmux server: {'made again from its checkpoint' if restored else 'nothing restored'}", os.path.exists(report) == restored)
            ws = t.page()
            wait_layout(ws, lambda gs: bool(gs), 5)
    finally:
        t.cleanup()
    summary()


if __name__ == "__main__":
    main()
