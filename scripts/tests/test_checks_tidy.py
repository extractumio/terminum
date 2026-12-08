# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""AC-201: what the checks keep stays bounded: passes 7 days, the scripts' reports of the newest 3 runs."""
import os
from pathlib import Path
import sys
import tempfile
import time
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from testrun import short_tmp  # noqa: E402
import checks_tidy  # noqa: E402
import gate_record  # noqa: E402

ID, OTHER = "3f9a21c40b7d5e11", "0123456789abcdef"
DAY = 86400


class Tidy(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(prefix="tm-tidy-", dir=short_tmp())
        self.addCleanup(tmp.cleanup)
        self.folder = Path(tmp.name)
        self.now = time.time()

    def make(self, name, age_s, folder=False):
        path = self.folder / name
        if folder:
            path.mkdir(parents=True)
            (path / "test_x.py.log").write_text("x\n")
            os.utime(path / "test_x.py.log", (self.now - age_s,) * 2)
        else:
            path.write_text("2026-11-18 10:02\n")
        os.utime(path, (self.now - age_s,) * 2)
        return path

    def test_old_passes_go_young_ones_and_other_files_stay(self):
        old = [f"{ID}.ok", f"{ID}.e2e_core.ok", f"changed-{ID}.ok", f"full-{ID}.live.ok", f"changed-{ID}.warned"]
        young = [f"{OTHER}.ok", f"changed-{OTHER}.ok"]
        others = [f"{ID}.e2e_core.log", f".{ID}.e2e_core.log.since", "term95-land.pid", "notes.ok", "log-sink.source"]
        for names, age in ((old, 8 * DAY), (young, 6 * DAY), (others, 30 * DAY)):
            for name in names:
                self.make(name, age)
        self.assertEqual(checks_tidy.passes(self.folder, now=self.now), sorted(old))
        self.assertEqual(sorted(p.name for p in self.folder.iterdir()), sorted(young + others))

    def test_no_folder_removes_nothing(self):
        self.assertEqual(checks_tidy.passes(self.folder / "absent"), [])
        self.assertEqual(checks_tidy.passes(None), [])

    def test_a_full_runs_pass_written_tidies_its_folder(self):
        checks = self.folder / ".checks"
        checks.mkdir()
        self.make(f".checks/{OTHER}.e2e_core.ok", 8 * DAY)
        gate_record.keep(self.folder, ID, {}, "e2e_core")
        self.assertEqual([p.name for p in checks.iterdir()], [f"{ID}.e2e_core.ok"])

    def test_runs_keep_the_newest_three_and_any_written_in_the_last_hour(self):
        for n in range(5):
            self.make(f"tm-scripts-old{n}", (6 + n) * DAY, folder=True)
        for n in range(4):   # a run still writing may be any of these
            self.make(f"tm-scripts-new{n}", 600 * (n + 1), folder=True)
        self.make("tm-other", 30 * DAY, folder=True)
        self.assertEqual(checks_tidy.runs(self.folder, now=self.now), [f"tm-scripts-old{n}" for n in range(5)])
        self.assertEqual(sorted(p.name for p in self.folder.iterdir()),
                         ["tm-other"] + [f"tm-scripts-new{n}" for n in range(4)])

    def test_a_folder_whose_file_is_recent_counts_as_recent(self):
        for n in range(4):   # by its folder's date alone, busy would be the oldest and go
            self.make(f"tm-scripts-r{n}", DAY + n, folder=True)
        busy = self.make("tm-scripts-busy", 2 * DAY, folder=True)
        (busy / "test_y.py.log").write_text("still writing\n")
        os.utime(busy, (self.now - 2 * DAY,) * 2)
        self.assertEqual(checks_tidy.runs(self.folder, now=self.now), ["tm-scripts-r2", "tm-scripts-r3"])
        self.assertTrue(busy.exists())


if __name__ == "__main__":
    unittest.main()
