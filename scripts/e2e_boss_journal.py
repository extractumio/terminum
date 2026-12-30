#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""The Boss's journal (terminum-boss.md AC-321) at the end of scripts/e2e_boss.py's run, its seat on: what the run did
stands there in order, over terminumd's restarts and the seat's; the owner purges it on the page alone; a call whose arguments the client itself would refuse
is a row too; nothing but a signed-in page reads it or adds a remark, no request changes or deletes a row; it is read
while the Boss is off.
"""
import json
import socket
import sqlite3

from e2e_ws import check

LIMIT = "its agent ended with exit 1: You have hit your weekly limit"
LIVED = [                                               # the seat's life in e2e_boss.py, event by event: what, why
    ("Turned on", "by the owner"), ("Seat started", "turned on"),
    ("Seat restarted", "its agent exited"), ("Seat restarted", "its pane was closed"), ("Seat restarted", "its agent exited"), ("Seat restarted", "its terminal server restarted"),
    ("Restart pressed", "by the owner"), ("Seat restarted", "restarted by the owner"),
    ("Seat restarted", "its agent exited"), ("Start failed", LIMIT), ("Seat restarted", "its agent exited"), ("Start failed", LIMIT), ("Seat restarted", "its agent exited"), ("Third start failed, no other follows", LIMIT),
    ("Restart pressed", "by the owner"), ("Seat restarted", "restarted by the owner"), ("Start failed", "no session start was reported within a minute: ? for shortcuts"), ("Seat restarted", "its last start was silent"),
    ("Turned off", "by the owner"), ("Seat ended", "its agent ended"), ("Turned on", "by the owner"), ("Seat started", "turned on"),
]
NO_WHY, OFF = "why is required: one line the owner will read.", "The Boss is off."


def over_socket(sock, path, body):
    """The status of a POST of `body` to `path` on terminumd's command socket, which every agent's hooks can open."""
    words = json.dumps(body).encode()
    with socket.socket(socket.AF_UNIX) as s:
        s.settimeout(10)
        s.connect(sock)
        s.sendall(f"POST {path} HTTP/1.1\r\nHost: terminumd\r\nContent-Type: application/json\r\nContent-Length: {len(words)}\r\nConnection: close\r\n\r\n".encode() + words)
        return int(s.makefile("rb").readline().split()[1])


def journal(call, anyone, seat, store, sock, boss, task):
    """`call(path, method, body)` asks as the signed-in page, `anyone` as nobody; `store` is the tasks' store's path."""
    page = lambda query="": call(f"{boss}/journal{query}")[1]  # noqa: E731

    def rows(query=""):
        got, before = [], ""
        while True:
            part = page(f"{query}{'&' if query else '?'}before={before}" if before else query)
            got += part["rows"]
            if not part["more"]:
                return got
            before = part["rows"][-1]["id"]

    made = rows("?show=acts")[::-1]
    said = [(r["what"], r["task"] or r["session"], r["why"], r["outcome"], r["result"]) for r in made]
    check("AC-321 each call that acted is a row in its order, done or refused, with its why, also once the Boss is off; reading and a name that is no tool are none", said == [
        ("add_comment", task, None, "refused", NO_WHY), ("add_comment", task, "the owner asked for it", "done", f"Comment kept on {task}."),
        ("stop_task", task, "it is old", "refused", "Not run: this turn is not the owner's. Put it on a card: ask_owner {act}."), ("send_to_session", "Billing · Boss", "y", "refused", "That is the project's Boss: only the owner types into it, and nobody closes it."),
        ("add_comment", task, "it went on", "refused", OFF), ("stop_task", task, "it went on", "refused", OFF)], said)
    check("AC-321 no row holds another word of the arguments", "Keep v1" not in json.dumps(made), made)
    life = [(r["what"], r["why"]) for r in rows("?show=seat")[::-1]]
    check("AC-321 the seat's life is rows, each event once, in order, with its cause, over terminumd's restarts", life == LIVED and all(r["outcome"] == "done" for r in rows("?show=seat")), life)

    seat.run(("add_comment", {"id": task, "txt": "words", "why": "a wrong name"}), ("run_task", {"id": "NONE-1", "why": "it is due"}), ("add_comment", "words"))
    wrong = [(r["what"], r["why"], r["outcome"]) for r in rows("?show=acts")[::-1][len(made):]]
    check("AC-321 a call with a wrong argument, on no task or with no arguments' object is a row, refused", wrong == [("add_comment", "a wrong name", "refused"), ("run_task", "it is due", "refused"), ("add_comment", None, "refused")]
          and "words" not in json.dumps(rows("?show=acts")), rows("?show=acts")[:3])

    # the owner's remark; nobody else's, no other change
    at = f"{boss}/journal/{made[1]['id']}"
    st, kept = call(f"{at}/remarks", "POST", {"text": "Ask me first."})
    stands = next(r for r in rows() if r["id"] == made[1]["id"])["remarks"]
    check("AC-321 the owner's remark is kept with its row", st == 200 and kept["text"] == "Ask me first." and [r["text"] for r in stands] == ["Ask me first."], [st, kept, stands])
    stand = lambda: [r for r in rows() if r["kind"] != "wake"]  # noqa: E731  (the remark's own wake goes its way meanwhile, AC-323)
    was = stand()
    refused = [anyone(f"{boss}/journal")[0], anyone(f"{at}/remarks", "POST", {"text": "x"})[0], call(f"{at}/remarks", "POST", {"text": " "})[0], call(f"{boss}/journal/999999/remarks", "POST", {"text": "x"})[0],
               *(call(path, method, {})[0] for path in (at, f"{boss}/journal") for method in ("DELETE", "PUT", "PATCH", "POST"))]
    check("AC-321 only the signed-in page reads it; no request changes or deletes a row", refused[:4] == [401, 401, 400, 400] and all(st in (404, 405) for st in refused[4:]) and stand() == was, [refused, [r for r in stand() if r not in was]])
    with sqlite3.connect(store, timeout=10) as db:
        for change in ("UPDATE boss_journal SET why = 'x'", "DELETE FROM boss_journal", "UPDATE boss_remarks SET text = 'x'", "INSERT OR REPLACE INTO boss_remarks SELECT id, row, 'x', at FROM boss_remarks", "DELETE FROM boss_remarks"):
            try:
                db.execute(change)
                check(f"AC-321 the store refuses: {change}", False)
            except sqlite3.IntegrityError as e:
                check(f"AC-321 the store refuses: {change}", "journal" in str(e) or "remark" in str(e), e)

    # the owner's purge: the page alone, the very rows it asked about, itself a row; what waits for its end stays
    way = f"{boss}/journal/purge"
    st, weighed = call(way)
    sure = {"last": weighed["last"], "which": weighed["which"]}
    before = [r["id"] for r in rows()]
    shut = [anyone(way)[0], anyone(way, "POST", sure)[0], over_socket(sock, way, sure), call(way, "POST", {**sure, "which": "0"})[0], call(way, "DELETE", {})[0]]
    check("AC-321 no purge with no sign-in, on terminumd's socket, or of other rows than the owner was asked about", st == 200 and weighed["rows"] > 20 and shut == [401, 401, 404, 400, 405] and [r["id"] for r in rows()][-len(before):] == before, [weighed, shut])
    st, went = call(way, "POST", sure)
    left = rows()
    top = next((r for r in left if r["what"] == "Journal purged"), {})
    check("AC-321 the signed-in page's purge takes the rows it named and leaves a row of itself", st == 200 and went == weighed and len(set(before) - {r["id"] for r in left}) == weighed["rows"] and top.get("why") == "by the owner"
          and top["result"].startswith(f"Rows purged: {weighed['rows']}, ") and {"Turned on", "Turned off"} <= {r["what"] for r in left} and not any(r["what"] == "add_comment" for r in left), [st, went, left[:5]])
    with sqlite3.connect(store, timeout=10) as db:
        try:
            db.execute("DELETE FROM boss_journal")
            check("AC-321 the purge over, the store refuses again", False)
        except sqlite3.IntegrityError as e:
            check("AC-321 the purge over, the store refuses again", "journal" in str(e), e)

    call(boss, "PUT", {"on": False})
    off = page()
    check("AC-321 the Boss off, its journal is read and says so", off["name"] == "Billing" and off["row"]["says"].startswith("Boss is off") and "Turned off" in [r["what"] for r in off["rows"][:2]], [off["row"], off["rows"][:2]])
