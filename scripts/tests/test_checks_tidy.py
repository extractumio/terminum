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

ID = "3f9a21c40b7d5e11"
DAY = 86400


class Tidy(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(prefix="tm-tidy-", dir=short_tmp())
        self.addCleanup(tmp.cleanup)
        self.folder = Path(tmp.name)
        self.now = time.time()

    def make(self, name, age_days, folder=False):
        path = self.folder / name
        if folder:
            path.mkdir()
            (path / "test_x.py.log").write_text("x\n")
        else:
            path.write_text("2026-11-18 10:02\n")
        stamp = self.now - age_days * DAY
        os.utime(path, (stamp, stamp))
        return path

    def test_old_passes_go_young_ones_and_other_files_stay(self):
        old = [f"{ID}.ok", f"{ID}.e2e_core.ok", f"changed-{ID}.ok", f"full-{ID}.live.ok", f"changed-{ID}.warned"]
        for name in old:
            self.make(name, 8)
        young = ["0123456789abcdef.ok", "changed-0123456789abcdef.ok"]
        for name in young:
            self.make(name, 6)
        others = [f"{ID}.e2e_core.log", f".{ID}.e2e_core.log.since", "term95-land.pid", "notes.ok", "log-sink.source"]
        for name in others:
            self.make(name, 30)
        self.assertEqual(checks_tidy.passes(self.folder, now=self.now), sorted(old))
        self.assertEqual(sorted(p.name for p in self.folder.iterdir()), sorted(young + others))

    def test_missing_folder_removes_nothing(self):
        self.assertEqual(checks_tidy.passes(self.folder / "absent"), [])

    def test_runs_keep_the_newest_three_and_any_recent_one(self):
        for n, age in enumerate((10, 9, 8, 7, 6)):
            self.make(f"tm-scripts-old{n}", age, folder=True)
        self.make("tm-scripts-busy", 1800 / DAY, folder=True)   # 30 minutes ago: a run may still write it
        self.make("tm-scripts-new1", 0.001, folder=True)
        self.make("tm-scripts-new2", 0.002, folder=True)
        self.make("tm-other", 30, folder=True)
        gone = checks_tidy.runs(self.folder, now=self.now)
        self.assertEqual(gone, [f"tm-scripts-old{n}" for n in range(5)])
        self.assertEqual(sorted(p.name for p in self.folder.iterdir()),
                         ["tm-other", "tm-scripts-busy", "tm-scripts-new1", "tm-scripts-new2"])

    def test_a_recent_run_beyond_the_three_stays(self):
        for n in range(5):
            path = self.make(f"tm-scripts-r{n}", 0, folder=True)
            os.utime(path, (self.now - 60 * (n + 1),) * 2)
        self.assertEqual(checks_tidy.runs(self.folder, now=self.now), [])
        self.assertEqual(len(list(self.folder.glob("tm-scripts-*"))), 5)


if __name__ == "__main__":
    unittest.main()
