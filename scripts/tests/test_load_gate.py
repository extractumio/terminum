# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""A full run on a quiet machine (spec AC-146): the load is played, the minutes counted, nothing waits."""
from contextlib import ExitStack
import importlib.util
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
SPEC = importlib.util.spec_from_file_location("load_gate", Path(__file__).resolve().parents[1] / "load_gate.py")
gate = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(gate)
import heavy_slots  # noqa: E402
from testrun import short_tmp  # noqa: E402


class Machine:
    """Loads one per look, at most 8 a quiet one's, a clock that only sleeps move."""
    def __init__(self, *loads):
        self.loads, self.now, self.said = list(loads), 0.0, []

    def gauge(self):
        return "load", "", self.loads.pop(0) if len(self.loads) > 1 else self.loads[0], 8

    def sleep(self, seconds):
        self.now += seconds

    def wait(self, **kw):
        kw.setdefault("gauge", self.gauge)
        return gate.wait(say=self.said.append, clock=lambda: self.now, sleep=self.sleep, **kw)


class Home(unittest.TestCase):
    """A repository of its own for the gates' and slots' files."""
    def setUp(self):
        home = tempfile.TemporaryDirectory(prefix="tm-gate-", dir=short_tmp())
        self.addCleanup(home.cleanup)
        self.home = home.name
        subprocess.run(["git", "init", "-q", self.home], check=True)


class Gauge(unittest.TestCase):
    """What a look judges: how long a second of CPU work takes on Linux, else the load average."""
    def setUp(self):
        for patch in (mock.patch.dict(os.environ), mock.patch.object(gate.sys, "platform", "linux"),
                      mock.patch.object(gate.os, "getloadavg", return_value=(140.2, 90, 60)),
                      mock.patch.object(gate.os, "cpu_count", return_value=32)):
            patch.start()
            self.addCleanup(patch.stop)
        os.environ.pop("TM_GATE_LOAD", None)

    def looks(self, *seconds):
        """What the gate answers and says when a second of work takes each of these in turn, the last ever after."""
        m = Machine(*seconds)
        with mock.patch.object(gate, "second_of_work", lambda: m.gauge()[2]):
            return m.wait(gauge=gate.gauge), m.said

    def test_a_hosts_load_that_takes_no_cpu_from_this_workspace_holds_nothing(self):  # AC-146
        self.assertEqual(self.looks(1.1), (None, ["gate: 1 s of CPU work takes 1.1 s, at most 1.3 s: starting"]))

    def test_work_that_gets_too_little_cpu_holds_the_gate_however_low_the_load(self):  # AC-146
        with mock.patch.object(gate.os, "getloadavg", return_value=(2, 2, 2)):
            why, said = self.looks(2.5)
        self.assertEqual(said[0], "gate: 1 s of CPU work takes 2.5 s over 1.3 s: waiting, a look each minute, 15 minutes at most")
        self.assertEqual(why, "1 s of CPU work takes 2.5 s over 1.3 s")

    def test_it_starts_3_minutes_after_the_cpus_are_given_back(self):  # AC-146
        why, said = self.looks(2, 2, 1)
        self.assertEqual((why, said[-1]), (None, "gate: 1 s of CPU work takes 1 s, at most 1.3 s for 3 minutes: starting"))
        self.assertEqual(len(said), 6)

    def second_of_work(self, *shares):
        """second_of_work() when each tenth of it gets one of these shares of a CPU, the last ever after; what it slept."""
        shares, wall, worked, slept = list(shares), [100.0], [5.0], []

        def cpu():   # each read of the CPU clock finds 1 ms more worked
            worked[0] += 0.001
            wall[0] += 0.001 / shares[0]
            return worked[0]

        def sleep(seconds):
            slept.append(seconds)
            wall[0] += seconds
            if len(shares) > 1:
                shares.pop(0)
        with mock.patch.multiple(gate.time, thread_time=cpu, perf_counter=lambda: wall[0], sleep=sleep):
            took = gate.second_of_work()
        self.assertGreaterEqual(worked[0], 5 + 1, "a whole second of work")
        return took, slept

    def test_a_second_of_work_counts_the_time_it_was_kept_from_a_cpu(self):  # AC-146
        for share, took in ((1, 1), (1 / 1.33, 1.3), (1 / 1.37, 1.4), (0.4, 2.5)):   # 1.3 s starts, 1.4 s does not
            with self.subTest(share=share):
                self.assertEqual(self.second_of_work(share), (took, [1] * 9))

    def test_a_pause_in_anothers_work_is_not_taken_for_quiet(self):  # AC-146
        took, _ = self.second_of_work(*[1] * 7, 0.25)   # quiet for 7 s, then 4 threads for each CPU
        self.assertGreater(took, gate.WORK_S)

    def test_a_mac_is_judged_by_its_load_and_cores(self):  # AC-146
        with mock.patch.object(gate.sys, "platform", "darwin"):
            self.assertEqual(self.looks(1)[0], "load 140.2 over 32")
            with mock.patch.object(gate.os, "getloadavg", return_value=(32, 90, 90)):
                self.assertEqual(self.looks(9), (None, ["gate: load 32, at most 32: starting"]))
            with mock.patch.object(gate.os, "getloadavg", return_value=(32.04, 90, 90)):
                self.assertIsNotNone(self.looks(1)[0], "a load is judged as read, not as said")

    def test_a_limit_set_by_hand_is_the_load_averages(self):  # AC-146
        os.environ["TM_GATE_LOAD"] = "8"
        self.assertEqual(self.looks(1)[0], "load 140.2 over 8")
        os.environ["TM_GATE_LOAD"] = "150.5"
        self.assertEqual(self.looks(9), (None, ["gate: load 140.2, at most 150.5: starting"]))
        os.environ["TM_GATE_LOAD"] = ""
        self.assertIn("gate: 1 s of CPU work takes 1 s", self.looks(1)[1][0])


class Gate(Home):
    def test_a_quiet_machine_starts_at_once(self):  # AC-146
        m = Machine(3.2)
        self.assertIsNone(m.wait())
        self.assertEqual((m.now, m.said), (0, ["gate: load 3.2, at most 8: starting"]))

    def test_a_busy_machine_is_looked_at_each_minute_and_started_3_minutes_after_it_quiets(self):  # AC-146
        m = Machine(40.2, 30, 5, 5, 5, 5.1)
        self.assertIsNone(m.wait())
        self.assertEqual(m.now, 5 * 60)   # quiet at the 2nd minute, held to the 5th
        self.assertEqual(m.said[0], "gate: load 40.2 over 8: waiting, a look each minute, 15 minutes at most")
        self.assertEqual(m.said[-1], "gate: load 5.1, at most 8 for 3 minutes: starting")
        self.assertEqual(len(m.said), 6)   # every look is said

    def test_a_look_over_the_limit_starts_the_3_minutes_again(self):  # AC-146
        m = Machine(20, 5, 5, 9, 5, 5, 5, 5)
        self.assertIsNone(m.wait())
        self.assertEqual(m.now, 7 * 60)

    def test_a_machine_busy_for_15_minutes_gives_up(self):  # AC-146
        m = Machine(31)
        self.assertEqual(m.wait(), "load 31 over 8")
        self.assertEqual(m.now, 15 * 60)

    def test_the_looks_own_time_moves_no_look_and_not_the_end(self):  # AC-146
        starts = []

        def slow(*seen):
            m, seen = Machine(0), list(seen)

            def gauge():
                starts.append(m.now)
                m.now += 25
                return "load", "", seen.pop(0) if len(seen) > 1 else seen[0], 8
            return m.wait(gauge=gauge)
        self.assertEqual(slow(31), "load 31 over 8")
        self.assertEqual(starts, [60 * n for n in range(16)], "a look each minute, the last at 15")
        starts.clear()
        self.assertIsNone(slow(31, 5))
        self.assertEqual(starts, [0, 60, 120, 180, 240], "3 minutes from the first quiet look")

    def test_quiet_late_still_gets_its_3_minutes(self):  # AC-146
        m = Machine(*[31] * 15, 5, 5, 5, 5)
        self.assertIsNone(m.wait())
        self.assertEqual(m.now, 18 * 60)

    def test_another_full_run_is_waited_for_however_low_the_load(self):  # AC-146
        turns = ["another full run holds the turn"] * 2 + [None]
        m = Machine(2)
        self.assertIsNone(m.wait(busy=lambda: turns.pop(0) if len(turns) > 1 else turns[0]))
        self.assertIn("another full run holds the turn: waiting", m.said[0])
        self.assertEqual(m.now, 5 * 60)

    def test_a_tasks_timed_checks_are_skipped_after_15_minutes_saying_so(self):  # AC-146
        m = Machine(31)
        with mock.patch.object(gate, "full_run_held", return_value=False):
            why = gate.for_task(self.home, gauge=m.gauge, say=m.said.append, clock=lambda: m.now, sleep=m.sleep)
        self.assertEqual(why, ("load 31 over 8 for 15 minutes", "the machine busy for 15 minutes"))
        self.assertEqual(m.said[-1], "gate: load 31 over 8 for 15 minutes: the timed checks are skipped")

    def test_a_tasks_timed_checks_run_once_it_is_quiet(self):  # AC-146
        m = Machine(31, 1)
        with mock.patch.object(gate, "full_run_held", return_value=False):
            self.assertIsNone(gate.for_task(self.home, gauge=m.gauge, say=m.said.append, clock=lambda: m.now, sleep=m.sleep))

    def test_a_tasks_timed_checks_are_skipped_at_once_while_a_full_run_holds_its_turn(self):  # AC-146
        m = Machine(1)
        with mock.patch.object(gate, "full_run_held", return_value=True):
            why = gate.for_task(self.home, gauge=m.gauge, say=m.said.append, clock=lambda: m.now, sleep=m.sleep)
        self.assertEqual(why, ("a full run holds the machine", "a full run held the machine"))
        self.assertEqual(m.said, ["gate: a full run holds the machine: the timed checks are skipped"])
        self.assertEqual(m.now, 0, "no wait")

    def test_a_full_run_that_took_its_turn_during_the_wait_skips_them_too(self):  # AC-146
        m = Machine(1)
        with mock.patch.object(gate, "full_run_held", side_effect=[False, True]):
            why = gate.for_task(self.home, gauge=m.gauge, say=m.said.append, clock=lambda: m.now, sleep=m.sleep)
        self.assertEqual(why, ("a full run holds the machine", "a full run held the machine"))

    def test_a_release_past_its_full_run_is_a_quiet_machine_to_the_gate(self):  # AC-146
        m = Machine(1)
        with tempfile.TemporaryDirectory() as home:
            subprocess.run(["git", "init", "-q", home], check=True)
            (Path(home) / ".git" / "terminum-release").write_text(f"{os.getpid()}\n")   # its mark, on the Mac runner's step
            self.assertIsNone(gate.for_task(home, gauge=m.gauge, say=m.said.append, clock=lambda: m.now, sleep=m.sleep))
            with gate.Turn(home) as full:
                self.assertIsNone(full.busy())   # its full run
                self.assertEqual(gate.for_task(home, gauge=m.gauge, say=m.said.append)[1], "a full run held the machine")

    def test_make_check_by_hand_ends_75_when_still_busy(self):  # AC-146
        with mock.patch.object(gate, "wait", return_value="load 31 over 8"), \
                mock.patch("sys.stderr") as err:
            self.assertEqual(gate.main([]), 75)
        self.assertIn("check: the machine is busy: load 31 over 8 for 15 minutes: nothing ran", "".join(c.args[0] for c in err.write.call_args_list))

    def test_two_runs_timed_steps_do_not_skip_for_each_others_builds(self):  # AC-146
        """A's gate waits on B's build; B's next cargo step starts no build while it waits, so A runs its timed steps."""
        builds, ends = [], [60]   # B's build, begun before A's gate, takes a minute
        b_held_back = gate.holds_back(self.home, "cargo", clock=lambda: m.now)

        def gauge():   # once it ends B starts another, a minute each, unless a gate waits
            if m.now >= ends[0] and not b_held_back():
                builds.append(m.now)
                ends[0] = m.now + 60
            return "load", "", 20 if m.now < ends[0] else 5, 8
        m = Machine(0)
        with mock.patch.object(gate, "full_run_held", return_value=False):
            self.assertIsNone(gate.for_task(self.home, gauge=gauge, say=m.said.append, clock=lambda: m.now, sleep=m.sleep))
        self.assertEqual(builds, [], "no build started while A's gate waited")
        self.assertEqual(m.now, 4 * 60, "B's running build ended, then 3 quiet minutes")
        self.assertIsNone(b_held_back(), "free once the gate ends")

    def test_the_gates_looks_name_the_slots_holders(self):  # AC-146
        m = Machine(31, 1)
        with mock.patch.object(gate, "full_run_held", return_value=False), gate.TreeTurn(self.home, "terminum-heavy.0.slot") as other:
            self.assertTrue(other.take())
            other.hold_as("two cargo")
            gate.for_task(self.home, gauge=m.gauge, say=m.said.append, clock=lambda: m.now, sleep=m.sleep)
        self.assertEqual(m.said[0], "gate: load 31 over 8: waiting, a look each minute, 15 minutes at most; slots held: heavy: two cargo")


class HeldBack(Home):
    """A tree's cargo step while a task's gate waits for a quiet machine (AC-146)."""
    def setUp(self):
        super().setUp()
        self.said = []
        self.waiting_gates = ExitStack()
        self.addCleanup(self.waiting_gates.close)

    def build(self, sleep, landing=False):
        with mock.patch.dict(os.environ, {"TM_HEAVY_SLOTS": "1"}), \
                heavy_slots.slot(self.home, "cargo", landing, say=self.said.append, sleep=sleep, yields=True):
            pass

    def test_no_gate_waiting_takes_a_slot_at_once(self):  # AC-146
        self.build(sleep=self.fail)
        self.assertEqual(self.said, [])

    def test_it_takes_no_slot_while_a_gate_waits_saying_so_once(self):  # AC-146
        self.waiting_gates.enter_context(gate.waiting(self.home))
        looks = []

        def sleep(_):
            looks.append(1)
            if len(looks) == 3:
                self.waiting_gates.close()   # the gate ends
        self.build(sleep)
        self.assertEqual(len(looks), 3, "took its slot once the gate ended")
        self.assertEqual(self.said, ["slot: cargo waits while a task's timed checks wait for a quiet machine"])

    def test_the_landings_never_waits_for_a_gate(self):  # AC-146
        self.waiting_gates.enter_context(gate.waiting(self.home))
        self.build(sleep=self.fail, landing=True)

    def test_it_waits_15_minutes_at_most(self):  # AC-146
        now = [0]
        held_back = gate.holds_back(self.home, "cargo", say=self.said.append, clock=lambda: now[0])
        with gate.waiting(self.home):
            self.assertEqual(held_back(), "a task's timed checks wait for a quiet machine")
            now[0] = 15 * 60
            self.assertIsNone(held_back())
            self.assertIsNone(held_back())
        self.assertEqual(self.said, ["slot: cargo waited for 15 minutes for quiet-machine gates: going on"], "said once")


class OneFullRun(Home):
    def test_a_second_full_run_waits_for_the_turn_until_the_first_ends(self):  # AC-146
        with gate.Turn(self.home) as first:
            self.assertIsNone(first.busy())
            with gate.Turn(self.home) as second:
                self.assertIn("another full run", second.busy())
        with gate.Turn(self.home) as third:
            self.assertIsNone(third.busy())


if __name__ == "__main__":
    unittest.main()
