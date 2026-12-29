#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""The Boss's journal (terminum-boss.md AC-321) at the end of scripts/e2e_boss.py's run, its seat on: what the run did
stands there in order, over terminumd's restarts and the seat's; a call whose arguments the client itself would refuse
is a row too; nothing but a signed-in page reads it or adds a remark, no request changes or deletes a row; it is read
while the Boss is off.
"""
import json
import sqlite3

from e2e_ws import check, wait_for

LIVED = ["Turned on", "Seat started", "Seat restarted", "Third start failed, no other follows", "Restart pressed", "Turned off", "Seat ended"]
NO_WHY = "why is required: one line the owner will read."


def journal(call, anyone, seat, store, boss, task):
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

    made = rows("?show=acts")[::-1][:4]
    check("AC-321 each call that acted is a row in its order, done or refused; reading and a name that is no tool are none",
          [(r["what"], r["subject"], r["outcome"], r["result"]) for r in made[:3]] == [("add_comment", task, "refused", NO_WHY), ("add_comment", task, "done", f"Comment kept on {task}."),
                                                                                     ("stop_task", task, "refused", "Not run: this turn is not the owner's.")]
          and (made[3]["what"], made[3]["outcome"]) == ("send_to_session", "refused"), made)
    check("AC-321 a row holds its why and no other word of the arguments", [r["why"] for r in made] == [None, "the owner asked for it", "it is old", "y"] and "Keep v1" not in json.dumps(made), made)
    life = rows("?show=seat")
    said = [r["what"] for r in life]
    causes = {r["result"] for r in life if r["what"] == "Seat restarted"}
    check("AC-321 the seat's life is rows, each start with its cause, over terminumd's restarts", said[-2:] == ["Seat started", "Turned on"] and all(w in said for w in LIVED)
          and {"its agent exited", "its pane was closed", "restarted by the owner", "its last start was silent"} <= causes and said[:2] in (["Seat started", "Turned on"], ["Seat restarted", "Turned on"]), [said, causes])

    count = len(rows("?show=acts"))
    seat.run(("add_comment", {"id": task, "txt": "x", "why": "a wrong name"}), ("run_task", {"id": "NONE-1", "why": "it is due"}))
    wrong = rows("?show=acts")
    check("AC-321 a call with a wrong argument is a row, refused, as is one on no task", len(wrong) == count + 2 and [(r["what"], r["outcome"], r["why"]) for r in wrong[:2]] == [("run_task", "refused", "it is due"), ("add_comment", "refused", "a wrong name")], wrong[:2])

    # the owner's remark; nobody else's, no other change
    at = f"{boss}/journal/{made[1]['id']}"
    st, kept = call(f"{at}/remarks", "POST", {"text": "Ask me first."})
    stands = next(r for r in rows() if r["id"] == made[1]["id"])["remarks"]
    check("AC-321 the owner's remark is kept with its row", st == 200 and kept["text"] == "Ask me first." and [r["text"] for r in stands] == ["Ask me first."], [st, kept, stands])
    was = rows()
    refused = [anyone(f"{boss}/journal")[0], anyone(f"{at}/remarks", "POST", {"text": "x"})[0], call(f"{at}/remarks", "POST", {"text": " "})[0], call(f"{boss}/journal/999999/remarks", "POST", {"text": "x"})[0],
               *(call(path, method, {})[0] for path in (at, f"{boss}/journal") for method in ("DELETE", "PUT", "PATCH", "POST"))]
    check("AC-321 only the signed-in page reads it; no request changes or deletes a row", refused[:4] == [401, 401, 400, 400] and all(st in (404, 405) for st in refused[4:]) and rows() == was, refused)
    with sqlite3.connect(store, timeout=10) as db:
        for change in ("UPDATE boss_journal SET why = 'x'", "DELETE FROM boss_journal", "DELETE FROM boss_remarks"):
            try:
                db.execute(change)
                check(f"AC-321 the store refuses: {change}", False)
            except sqlite3.IntegrityError as e:
                check(f"AC-321 the store refuses: {change}", "journal" in str(e) or "remark" in str(e), e)

    call(boss, "PUT", {"on": False})
    off = wait_for(page, lambda p: p["row"]["state"] == "off", 30)
    check("AC-321 the Boss off, its journal is read and says so", off["name"] == "Billing" and off["row"]["says"] == "Boss is off" and [r["what"] for r in off["rows"][:2]] == ["Seat ended", "Turned off"], off["rows"][:2])
