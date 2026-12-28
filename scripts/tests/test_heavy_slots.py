# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""Heavy-build slots shared by a repository's trees (spec AC-104), on a real repository in a temporary folder."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
import unittest
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import heavy_slots  # noqa: E402
from worktree import Turn  # noqa: E402

GIB = 1024 ** 3


class Slots(unittest.TestCase):
    def setUp(self):
        home = tempfile.TemporaryDirectory()
        self.addCleanup(home.cleanup)
        self.repo = Path(home.name) / "tree"
        subprocess.run(["git", "init", "-q", str(self.repo)], check=True)

    def test_how_many_by_cores_and_memory_or_the_variable(self):  # AC-104
        for cores, gib, builds, trees in ((32, 24, 3, 2), (16, 64, 8, 2), (32, 128, 16, 4), (4, 64, 8, 1), (32, 16, 2, 1), (4, 3, 1, 1)):
            with self.subTest(cores=cores, gib=gib), mock.patch.dict("os.environ", {}, clear=True), \
                    mock.patch("os.cpu_count", return_value=cores), mock.patch.object(heavy_slots, "memory", return_value=gib * GIB):
                self.assertEqual((heavy_slots.builds(), heavy_slots.count()), (builds, trees))
        for value, slots in (("3", 3), ("0", 1), ("many", 1)):
            with mock.patch.dict("os.environ", {"TM_HEAVY_SLOTS": value}), mock.patch("os.cpu_count", return_value=8):
                self.assertEqual(heavy_slots.count(), slots, value)

    def test_the_memory_is_the_smallest_limit_above_the_process_or_the_machines(self):  # AC-104
        machine = heavy_slots.memory(own="/nowhere")   # a Mac has no cgroups
        self.assertEqual(machine, os.sysconf("SC_PAGE_SIZE") * os.sysconf("SC_PHYS_PAGES"))
        groups = self.repo / "cgroup"
        inner = groups / "user.slice" / "terminum.service"
        inner.mkdir(parents=True)
        own = self.repo / "own"
        own.write_text("0::/user.slice/terminum.service\n")
        read = lambda: heavy_slots.memory(own=own, cgroups=groups)
        self.assertEqual(read(), machine, "no limit anywhere")
        (inner / "memory.max").write_text("max\n")
        (groups / "memory.max").write_text(f"{GIB // 2}\n")   # a container's own
        self.assertEqual(read(), GIB // 2)
        (inner.parent / "memory.max").write_text(f"{GIB // 4}\n")
        self.assertEqual(read(), GIB // 4)
        (inner.parent / "memory.max").write_text(f"{machine * 2}\n")
        (groups / "memory.max").unlink()
        self.assertEqual(read(), machine, "a limit over the machine's memory limits nothing")

    def test_the_landing_has_a_slot_of_its_own_beside_the_trees_at_work(self):  # AC-104
        with mock.patch.dict("os.environ", {"TM_HEAVY_SLOTS": "1"}), Turn(self.repo, "terminum-heavy.0.slot") as held:
            self.assertTrue(held.take())
            with heavy_slots.slot(self.repo, "cargo", landing=True, sleep=self.fail):
                with Turn(self.repo, "terminum-heavy.land.slot") as other:
                    self.assertFalse(other.take(), "its own, held while it builds")

    def test_a_cargo_step_waits_for_a_free_slot_says_who_holds_them_and_names_itself(self):  # AC-104
        said, inside = [], threading.Event()
        with mock.patch.dict("os.environ", {"TM_HEAVY_SLOTS": "1"}):
            other = Turn(self.repo, "terminum-heavy.0.slot")
            other.__enter__()
            self.assertTrue(other.take())
            other.hold_as("two cargo")

            def build():
                with heavy_slots.slot(self.repo, "cargo", say=said.append, sleep=lambda _: threading.Event().wait(0.05)):
                    inside.set()
                    self.holder = other.holder()
            runner = threading.Thread(target=build)
            runner.start()
            self.assertFalse(inside.wait(0.5), "waits while the only slot is held")
            other.__exit__()
            self.assertTrue(inside.wait(5), "goes on once it is free")
            runner.join(5)
        self.assertEqual(said, ["slot: cargo waits for one of 1 heavy-build slots: two cargo"], "said once")
        self.assertEqual(self.holder, "tree cargo")

    def test_a_slot_is_free_once_its_step_ends(self):  # AC-104
        with mock.patch.dict("os.environ", {"TM_HEAVY_SLOTS": "1"}):
            with heavy_slots.slot(self.repo, "debug-build"):
                pass
            with Turn(self.repo, "terminum-heavy.0.slot") as turn:
                self.assertTrue(turn.take())


if __name__ == "__main__":
    unittest.main()
