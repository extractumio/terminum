# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""Waiters of a shared check pool take freed slots in arrival order (spec AC-104), on real kernel locks."""
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
import time
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import check_slots  # noqa: E402
from testrun import short_tmp  # noqa: E402
from worktree import common_dir, Turn  # noqa: E402


class Line(unittest.TestCase):
    def setUp(self):
        home = tempfile.TemporaryDirectory(prefix="tms-", dir=short_tmp())
        self.addCleanup(home.cleanup)
        self.repo = Path(home.name) / "tree"
        subprocess.run(["git", "init", "-q", str(self.repo)], check=True)
        self.line = common_dir(self.repo) / "terminum-live.line"
        self.held = Turn(self.repo, "terminum-live.0.slot").__enter__()
        self.addCleanup(self.held.__exit__)
        self.assertTrue(self.held.take())
        self.held.hold_as("other panel")

    def tickets(self):
        return [p for p in self.line.iterdir() if not p.name.startswith(".")] if self.line.exists() else []

    def slot(self, step, **kw):
        return check_slots.slot(self.repo, step, "live", 1, "a live-check slot (1 slot)", **kw)

    def test_three_waiters_on_one_slot_are_served_in_arrival_order(self):  # AC-104
        served, threads = [], []
        # the first to arrive looks least often: without a line the later ones would win each freed slot
        for step, look in (("first", 0.3), ("second", 0.1), ("third", 0.01)):
            def wait(step=step, look=look):
                with self.slot(step, say=lambda _: None, sleep=lambda _: time.sleep(look)):
                    served.append(step)
                    time.sleep(0.05)
            threads.append(threading.Thread(target=wait, daemon=True))
            threads[-1].start()
            deadline = time.monotonic() + 5
            while len(self.tickets()) < len(threads) and time.monotonic() < deadline:
                time.sleep(0.01)
            self.assertEqual(len(self.tickets()), len(threads), f"{step} is in line")
        self.held.__exit__()
        for thread in threads:
            thread.join(10)
        self.assertEqual(served, ["first", "second", "third"])
        self.assertEqual(self.tickets(), [], "each left the line when it took its slot")

    def test_a_ticket_whose_waiter_is_gone_holds_no_place(self):  # AC-104
        self.held.__exit__()
        self.line.mkdir()
        gone = self.line / f"{0:020d}.gone"
        gone.touch()   # no lock on it: its waiter ended
        with self.slot("critical", sleep=self.fail):
            self.assertFalse(gone.exists())

    def test_the_wait_is_said_again_when_the_holders_change_and_every_few_minutes(self):  # AC-104
        said, now, looks = [], [0.0], []

        def look(_):
            looks.append(now[0])
            now[0] += 30
            if len(looks) == 2:
                self.held.hold_as("verify-3 critical")
            if now[0] >= 30 + 30 + check_slots.RETELL_S + 30:
                self.held.__exit__()

        with self.slot("critical", say=said.append, sleep=look, clock=lambda: now[0]):
            pass
        self.assertEqual(said, [
            "slot: critical waits for a live-check slot (1 slot): other panel",
            "slot: critical waits 1 min so far for a live-check slot (1 slot): verify-3 critical",
            "slot: critical waits 6 min so far for a live-check slot (1 slot): verify-3 critical",
        ])

    def test_a_waiter_says_how_many_wait_before_it_and_leaves_the_line_however_it_ends(self):  # AC-104
        with check_slots.Line(self.repo, "terminum-live.line") as first:
            first.join()
            said = []

            def give_up(_):
                raise KeyboardInterrupt

            with self.assertRaises(KeyboardInterrupt):
                with self.slot("page", say=said.append, sleep=give_up):
                    self.fail("the slot is held")
            self.assertEqual(said, ["slot: page waits for a live-check slot (1 slot): other panel; 1 waiting before it"])
            self.assertEqual(len(self.tickets()), 1, "only the first waiter's ticket stays")
        self.assertEqual(self.tickets(), [])

    def test_a_waiter_held_back_by_a_gate_keeps_no_place(self):  # AC-104, AC-146
        gate, looked = threading.Event(), []

        def cargo():   # a tree's cargo step, first to wait, held back while a task's gate waits
            def held_back():
                looked.append(1)
                return None if gate.is_set() else "a task's timed checks wait for a quiet machine"
            with self.slot("cargo", say=lambda _: None, sleep=lambda _: time.sleep(0.01), defer=held_back):
                pass
        waiting = threading.Thread(target=cargo, daemon=True)
        waiting.start()
        deadline = time.monotonic() + 5
        while len(looked) < 3 and time.monotonic() < deadline:
            time.sleep(0.01)
        self.held.__exit__()
        with self.slot("install", sleep=self.fail):
            self.assertEqual(self.tickets(), [], "the held-back step holds no ticket")
        gate.set()
        waiting.join(10)
        self.assertFalse(waiting.is_alive(), "it took the slot once the gate ended")


if __name__ == "__main__":
    unittest.main()
