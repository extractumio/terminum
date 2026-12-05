# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""scripts/agents.py's prune (spec AC-206): only the current agent id's builds stay in dist/agents."""
import os
from pathlib import Path
import shutil
import sys
import tempfile
import time
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import agents  # noqa: E402
from testrun import short_tmp  # noqa: E402


class Prune(unittest.TestCase):
    def setUp(self):
        self.dist = Path(tempfile.mkdtemp(prefix="tm-agents-", dir=short_tmp()))
        self.addCleanup(shutil.rmtree, self.dist, ignore_errors=True)
        self.now = time.time()

    def build(self, aid, age_s):
        """A cached build of `aid` last written `age_s` ago."""
        folder = self.dist / aid / "linux-x86_64"
        folder.mkdir(parents=True)
        (folder / "terminumd").write_bytes(b"\0" * 64)
        for path in (folder / "terminumd", folder, folder.parent):
            os.utime(path, (self.now - age_s, self.now - age_s))

    def test_ac206_older_ids_go_the_current_one_stays(self):
        self.build("aaaaaaaaaaaa", 30 * 86400)
        self.build("bbbbbbbbbbbb", 2 * 3600)
        self.build("cccccccccccc", 30 * 86400)   # the current one, however old
        gone = agents.prune("cccccccccccc", self.dist, self.now)
        self.assertEqual(gone, ["aaaaaaaaaaaa", "bbbbbbbbbbbb"])
        self.assertEqual(sorted(p.name for p in self.dist.iterdir()), ["cccccccccccc"])

    def test_ac206_a_build_written_in_the_last_hour_stays(self):
        self.build("aaaaaaaaaaaa", 60)   # another build of this checkout, still copying
        self.build("cccccccccccc", 0)
        self.assertEqual(agents.prune("cccccccccccc", self.dist, self.now), [])
        self.assertTrue((self.dist / "aaaaaaaaaaaa" / "linux-x86_64" / "terminumd").is_file())

    def test_ac206_no_folder_and_stray_files_are_left_alone(self):
        self.assertEqual(agents.prune("cccccccccccc", self.dist / "none", self.now), [])
        (self.dist / "notes.txt").write_text("not a build")
        os.utime(self.dist / "notes.txt", (self.now - 86400, self.now - 86400))
        self.assertEqual(agents.prune("cccccccccccc", self.dist, self.now), [])
        self.assertTrue((self.dist / "notes.txt").is_file())


if __name__ == "__main__":
    unittest.main()
